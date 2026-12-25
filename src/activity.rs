//! Follows the log of Roblox to find out what is being played.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader},
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use regex::Regex;
use serde::Deserialize;

use crate::{
    api::IpInfoResponse,
    app::SETTINGS,
    app_data::AppData,
    enums::ServerType,
    error::{Error, Kind, Result},
    http, i18n, logger, paths,
    roblox_api::UniverseDetails,
    util::{self, process, time::DateTime},
};

const GAME_MESSAGE_ENTRY: &str = "[FLog::CreatorOutput] [BloxstrapRPC]";
const GAME_JOINING_ENTRY: &str = "[FLog::Output] ! Joining game";

// these entries are technically volatile!
// they only get printed depending on their configured FLog level, which could change at any time
// while levels being changed is fairly rare, please limit the number of varying number of FLog types you have to use, if possible

const GAME_TELEPORTING_ENTRY: &str = "[FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl";
const GAME_JOINING_UNIVERSE_ENTRY: &str = "[FLog::GameJoinLoadTime] Report game_join_loadtime:";
const GAME_JOINING_UDMUX_ENTRY: &str = "[FLog::Network] UDMUX Address = ";
const GAME_JOINED_ENTRY: &str = "[FLog::Network] Replicator created: ";
const GAME_DISCONNECTED_ENTRY: &str = "[FLog::Network] Time to disconnect replication data:";
const GAME_LEAVING_ENTRY: &str = "[FLog::SingleSurfaceApp] leaveUGCGameInternal";

macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

pattern!(JOINING_PATTERN, r"! Joining game '([0-9a-f\-]{36})' place ([0-9]+) at ([0-9\.]+)");
pattern!(JOIN_REFERRAL_PATTERN, r"referral_page:([^,]+)");
pattern!(TELEPORT_JOIN_TYPE_PATTERN, r#"JoinTypeId"%3a(\d+)%2c"#);
pattern!(JOINING_UNIVERSE_PATTERN, r"universeid:([0-9]+).*userid:([0-9]+)");
pattern!(JOINING_UDMUX_PATTERN, r"UDMUX Address = ([0-9\.]+), Port = [0-9]+ \| RCC Server Address = ([0-9\.]+), Port = [0-9]+");
pattern!(MESSAGE_PATTERN, r"\[BloxstrapRPC\] (.*)");

/// The join types of servers that only teleports lead to
const JOIN_TYPE_NEW_GAME_PRIVATE_GAME: i32 = 4;
const JOIN_TYPE_SPECIFIC_PRIVATE_GAME: i32 = 6;

static SERVER_LOCATIONS: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Mutex::default);

/// A visit to a server
#[derive(Clone, Default, Debug)]
pub struct ActivityData {
    pub universe_id: i64,
    pub place_id: i64,
    pub job_id: String,
    /// This will be empty unless the server joined is a private server
    pub access_code: String,
    pub user_id: i64,
    pub machine_address: String,
    pub is_teleport: bool,
    pub server_type: ServerType,
    pub time_joined: DateTime,
    pub time_left: Option<DateTime>,
    /// If the activity stems from an in-universe teleport, then this is the initial game join
    pub root: Option<Activity>,

    // everything below here is optional strictly for bloxstraprpc, discord rich presence, or game history

    /// This is intended only for other people to use, i.e. context menu invite link, rich presence joining
    pub rpc_launch_data: String,
    pub universe_details: Option<Arc<UniverseDetails>>,
}

/// A visit that is shared between the watcher, the rich presence and the windows
#[derive(Clone, Default)]
pub struct Activity(Arc<Mutex<ActivityData>>, Arc<Mutex<()>>);

impl std::fmt::Debug for Activity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.get().description())
    }
}

impl ActivityData {
    pub fn is_machine_address_valid(&self) -> bool {
        !self.machine_address.is_empty() && !self.machine_address.starts_with("10.")
    }

    pub fn description(&self) -> String {
        format!("{}/{}", self.place_id, self.job_id)
    }

    pub fn game_history_description(&self) -> String {
        let mut description = format!(
            "{} • {} {} {}",
            self.universe_details.as_ref().map_or("", |u| &u.data.creator.name),
            self.time_joined.format_short_time(),
            if i18n::culture().starts_with("ja") { '~' } else { '-' },
            self.time_left.map(|t| t.format_short_time()).unwrap_or_default()
        );

        if self.server_type != ServerType::Public {
            description += &format!(" • {}", self.server_type.name());
        }

        description
    }

    pub fn invite_deeplink(&self, launch_data: bool) -> String {
        let mut link = format!("roblox://experiences/start?placeId={}", self.place_id);

        if self.server_type == ServerType::Private {
            link += &format!("&accessCode={}", self.access_code);
        } else {
            link += &format!("&gameInstanceId={}", self.job_id);
        }

        if launch_data && !self.rpc_launch_data.is_empty() {
            link += &format!("&launchData={}", util::url_encode(&self.rpc_launch_data));
        }

        link
    }
}

impl Activity {
    pub fn get(&self) -> ActivityData {
        self.0.lock().unwrap().clone()
    }

    pub fn with<R>(&self, read: impl FnOnce(&ActivityData) -> R) -> R {
        read(&self.0.lock().unwrap())
    }

    pub fn update(&self, change: impl FnOnce(&mut ActivityData)) {
        change(&mut self.0.lock().unwrap());
    }

    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn query_server_location(&self) -> Result<Option<String>> {
        const LOG_IDENT: &str = "ActivityData::QueryServerLocation";

        let data = self.get();
        let address = data.machine_address.clone();

        if !data.is_machine_address_valid() {
            return Err(Error::new(Kind::InvalidOperation, format!("Machine address is invalid ({address})")));
        }

        // the same server isn't queried twice at once
        let _guard = self.1.lock().unwrap();

        if let Some(location) = SERVER_LOCATIONS.lock().unwrap().get(&address) {
            return Ok(location.clone());
        }

        let location = http::get_json::<IpInfoResponse>(&format!("https://ipinfo.io/{address}/json")).and_then(|info| {
            if info.city.is_empty() {
                Err(Error::new(Kind::InvalidHttpResponse, "Reported city was blank"))
            } else {
                Ok(format_location(&info))
            }
        });

        let location = match location {
            Ok(location) => Some(location),
            Err(e) => {
                logger::write_line(LOG_IDENT, format!("Failed to get server location for {address}"));
                logger::write_exception(LOG_IDENT, &e);
                None
            }
        };

        SERVER_LOCATIONS.lock().unwrap().insert(address, location.clone());
        Ok(location)
    }

    fn query_server_location_in_background(&self) {
        // the parser is tested with real entries, which must not cause requests
        if cfg!(test) {
            return;
        }
        let activity = self.clone();
        thread::spawn(move || {
            if let Err(e) = activity.query_server_location() {
                logger::write_exception("ActivityData::QueryServerLocation", &e);
            }
        });
    }

    pub fn rejoin_server(&self) -> Result<()> {
        process::spawn(&AppData::Player.executable_path(), &self.with(|d| d.invite_deeplink(false)), None)?;
        Ok(())
    }
}

fn format_location(info: &IpInfoResponse) -> String {
    if info.city == info.region {
        format!("{}, {}", info.region, info.country)
    } else {
        format!("{}, {}, {}", info.city, info.region, info.country)
    }
}

/// A message that an experience has sent through the log
#[derive(Clone, Debug, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub data: serde_json::Value,
}

pub enum ActivityEvent {
    LogOpen,
    GameJoin,
    GameLeave,
    AppClose,
    RpcMessage(Message),
}

type Handler = Box<dyn Fn(&ActivityEvent) + Send + Sync>;

/// Only the thread that reads the log needs this
#[derive(Default)]
struct Reader {
    entries_read: u32,
    teleport_marker: bool,
    reserved_teleport_marker: bool,
    last_rpc_request: Option<Instant>,
}

pub struct ActivityWatcher {
    handlers: RwLock<Vec<Handler>>,
    log_location: Mutex<PathBuf>,
    in_game: AtomicBool,
    data: Mutex<Activity>,
    /// Ordered by newest to oldest
    history: Mutex<Vec<Activity>>,
    is_disposed: AtomicBool,
}

impl ActivityWatcher {
    pub fn new(log_file: Option<String>) -> Self {
        Self {
            handlers: RwLock::default(),
            log_location: Mutex::new(log_file.unwrap_or_default().into()),
            in_game: AtomicBool::new(false),
            data: Mutex::default(),
            history: Mutex::default(),
            is_disposed: AtomicBool::new(false),
        }
    }

    /// Handlers are called from the thread that reads the log
    pub fn subscribe(&self, handler: impl Fn(&ActivityEvent) + Send + Sync + 'static) {
        self.handlers.write().unwrap().push(Box::new(handler));
    }

    fn notify(&self, event: ActivityEvent) {
        for handler in self.handlers.read().unwrap().iter() {
            handler(&event);
        }
    }

    pub fn log_location(&self) -> PathBuf {
        self.log_location.lock().unwrap().clone()
    }

    pub fn in_game(&self) -> bool {
        self.in_game.load(Ordering::SeqCst)
    }

    pub fn data(&self) -> Activity {
        self.data.lock().unwrap().clone()
    }

    pub fn history(&self) -> Vec<Activity> {
        self.history.lock().unwrap().clone()
    }

    pub fn dispose(&self) {
        self.is_disposed.store(true, Ordering::SeqCst);
    }

    pub fn start(self: &Arc<Self>) {
        let watcher = self.clone();
        thread::spawn(move || {
            if let Err(e) = watcher.follow_log() {
                crate::app::finalize_exception_handling(&e);
            }
        });
    }

    fn follow_log(&self) -> Result<()> {
        const LOG_IDENT: &str = "ActivityWatcher::Start";

        // okay, here's the process:
        //
        // - tail the latest log file from %localappdata%\roblox\logs
        // - check for specific lines to determine player's game activity as shown below:
        //
        // - get the place id, job id and machine address from '! Joining game '{{JOBID}}' place {{PLACEID}} at {{MACHINEADDRESS}}' entry
        // - confirm place join with 'Replicator created' entry
        // - check for leaves/disconnects with 'Time to disconnect replication data: {{TIME}}' entry
        //
        // we'll tail the log file continuously, monitoring for any log entries that we need to determine the current game activity

        if self.log_location().as_os_str().is_empty() {
            let directory = paths::local_app_data().join("Roblox\\logs");
            if !directory.is_dir() {
                return Ok(());
            }

            logger::write_line(LOG_IDENT, "Opening Roblox log file...");

            // we need to make sure we're fetching the absolute latest log file
            // if roblox doesn't start quickly enough, we can wind up fetching the previous log file
            // good rule of thumb is to find a log file that was created in the last 15 seconds or so
            loop {
                let newest = fs::read_dir(&directory)?
                    .flatten()
                    .filter(|e| util::contains_ignore_case(&e.file_name().to_string_lossy(), "Player"))
                    .filter_map(|e| Some((e.metadata().ok()?.created().ok()?, e.path())))
                    .max()
                    .ok_or_else(|| Error::new(Kind::InvalidOperation, "Sequence contains no elements"))?;

                if SystemTime::now().duration_since(newest.0).unwrap_or_default() < Duration::from_secs(15) {
                    *self.log_location.lock().unwrap() = newest.1;
                    break;
                }

                logger::write_line(
                    LOG_IDENT,
                    format!("Could not find recent enough log file, waiting... (newest is {})", util::file_name(&newest.1)),
                );
                thread::sleep(Duration::from_secs(1));
            }
        }

        self.notify(ActivityEvent::LogOpen);

        let location = self.log_location();
        let file: File = OpenOptions::new().read(true).open(&location)?;
        logger::write_line(LOG_IDENT, format!("Opened {}", location.display()));

        let mut lines = BufReader::new(file);
        let mut reader = Reader::default();
        let mut line = Vec::new();

        while !self.is_disposed.load(Ordering::SeqCst) {
            lines.read_until(b'\n', &mut line)?;

            // the rest of the line may not have been written yet
            if line.last() != Some(&b'\n') {
                thread::sleep(Duration::from_secs(1));
                continue;
            }

            self.read_log_entry(&mut reader, String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']));
            line.clear();
        }

        Ok(())
    }

    fn read_log_entry(&self, reader: &mut Reader, entry: &str) {
        const LOG_IDENT: &str = "ActivityWatcher::ReadLogEntry";

        reader.entries_read += 1;

        // debug stats to ensure that the log reader is working correctly
        // if more than 1000 log entries have been read, only log per 100 to save on spam
        if reader.entries_read.is_multiple_of(100) || (reader.entries_read <= 1000 && reader.entries_read.is_multiple_of(50)) {
            logger::write_line(LOG_IDENT, format!("Read {} log entries", reader.entries_read));
        }

        // get the log message from the read line
        let Some((_, message)) = entry.split_once(' ') else {
            // likely a log message that spanned multiple lines
            return;
        };

        let data = self.data();
        let is_joining_or_joined = data.with(|d| d.place_id != 0);
        let show_server_details = SETTINGS.with(|s| s.show_server_details);

        let bad_format = |description: &str| {
            logger::write_line(LOG_IDENT, format!("Failed to assert format for {description} entry"));
            logger::write_line(LOG_IDENT, message);
        };

        if message.starts_with(GAME_LEAVING_ENTRY) {
            logger::write_line(LOG_IDENT, "User is back into the desktop app");

            self.notify(ActivityEvent::AppClose);

            if is_joining_or_joined && !self.in_game() {
                logger::write_line(LOG_IDENT, "User appears to be leaving from a cancelled/errored join");
                *self.data.lock().unwrap() = Activity::default();
            }
        } else if !self.in_game() && !is_joining_or_joined {
            // We are not in a game, nor are in the process of joining one

            if !message.starts_with(GAME_JOINING_ENTRY) {
                return;
            }

            let captures = JOINING_PATTERN.captures(message);
            let Some((captures, place_id)) = captures.and_then(|c| c[2].parse().ok().map(|p| (c, p))) else {
                return bad_format("game join");
            };

            data.update(|d| {
                d.place_id = place_id;
                d.job_id = captures[1].to_owned();
                d.machine_address = captures[3].to_owned();
                d.is_teleport = std::mem::take(&mut reader.teleport_marker);
                if std::mem::take(&mut reader.reserved_teleport_marker) {
                    d.server_type = ServerType::Reserved;
                }
            });

            if show_server_details && data.with(ActivityData::is_machine_address_valid) {
                data.query_server_location_in_background();
            }

            logger::write_line(LOG_IDENT, format!("Joining Game ({data:?})"));
        } else if !self.in_game() {
            // We are not confirmed to be in a game, but we are in the process of joining one

            if message.starts_with(GAME_JOINING_UNIVERSE_ENTRY) {
                let ids = JOINING_UNIVERSE_PATTERN.captures(message).and_then(|c| Some((c[1].parse().ok()?, c[2].parse().ok()?)));
                let Some((universe_id, user_id)) = ids else {
                    return bad_format("game join universe");
                };

                let is_private = JOIN_REFERRAL_PATTERN.captures(message).is_some_and(|c| {
                    util::contains_ignore_case(&c[1], "RequestPrivateGame") || util::contains_ignore_case(&c[1], "GameDetailPageJSHybridEvent")
                });

                let last = self.history.lock().unwrap().first().cloned();
                let root = last.filter(|l| l.with(|l| l.universe_id == universe_id)).map(|l| l.with(|d| d.root.clone()).unwrap_or(l));

                data.update(|d| {
                    d.universe_id = universe_id;
                    d.user_id = user_id;
                    if is_private {
                        d.server_type = ServerType::Private;
                    }
                    if d.is_teleport && root.is_some() {
                        d.root = root;
                    }
                });
            } else if message.starts_with(GAME_JOINING_UDMUX_ENTRY) {
                let captures = JOINING_UDMUX_PATTERN.captures(message);
                let Some(captures) = captures.filter(|c| data.with(|d| d.machine_address == c[2])) else {
                    return bad_format("game join UDMUX");
                };

                data.update(|d| d.machine_address = captures[1].to_owned());

                if show_server_details {
                    data.query_server_location_in_background();
                }

                logger::write_line(LOG_IDENT, format!("Server is UDMUX protected ({data:?})"));
            } else if message.starts_with(GAME_JOINED_ENTRY) {
                logger::write_line(LOG_IDENT, format!("Joined Game ({data:?})"));

                data.update(|d| d.time_joined = DateTime::now_utc());
                self.in_game.store(true, Ordering::SeqCst);

                self.notify(ActivityEvent::GameJoin);
            }
        } else if is_joining_or_joined {
            // We are confirmed to be in a game

            if message.starts_with(GAME_DISCONNECTED_ENTRY) {
                logger::write_line(LOG_IDENT, format!("Disconnected from Game ({data:?})"));

                data.update(|d| d.time_left = Some(DateTime::now_utc()));
                self.history.lock().unwrap().insert(0, data);

                self.in_game.store(false, Ordering::SeqCst);
                *self.data.lock().unwrap() = Activity::default();

                self.notify(ActivityEvent::GameLeave);
            } else if message.starts_with(GAME_TELEPORTING_ENTRY) {
                logger::write_line(LOG_IDENT, format!("Initiating teleport to server ({data:?})"));
                reader.teleport_marker = true;

                if let Some(join_type) = TELEPORT_JOIN_TYPE_PATTERN.captures(message).and_then(|c| c[1].parse::<i32>().ok()) {
                    logger::write_line(LOG_IDENT, format!("Teleport JoinTypeId: {join_type}"));

                    if join_type == JOIN_TYPE_NEW_GAME_PRIVATE_GAME || join_type == JOIN_TYPE_SPECIFIC_PRIVATE_GAME {
                        reader.reserved_teleport_marker = true;
                        logger::write_line(LOG_IDENT, "Detected reserved server teleport");
                    }
                }
            } else if message.starts_with(GAME_MESSAGE_ENTRY) {
                match MESSAGE_PATTERN.captures(message) {
                    Some(captures) => self.read_rpc_message(reader, &data, &captures[1]),
                    None => bad_format("RPC message"),
                }
            }
        }
    }

    fn read_rpc_message(&self, reader: &mut Reader, activity: &Activity, text: &str) {
        const LOG_IDENT: &str = "ActivityWatcher::ReadLogEntry";

        logger::write_line(LOG_IDENT, format!("Received message: '{text}'"));

        if reader.last_rpc_request.is_some_and(|t| t.elapsed() <= Duration::from_secs(1)) {
            logger::write_line(LOG_IDENT, "Dropping message as ratelimit has been hit");
            return;
        }

        let failed = |reason: &str| logger::write_line(LOG_IDENT, format!("Failed to parse message! ({reason})"));

        let message = match serde_json::from_str::<Option<Message>>(text) {
            Ok(Some(message)) => message,
            Ok(None) => return failed("JSON deserialization returned null"),
            Err(_) => return failed("JSON deserialization threw an exception"),
        };

        match message.command.as_deref() {
            None | Some("") => return failed("Command is empty"),
            Some("SetLaunchData") => {
                let data = match &message.data {
                    serde_json::Value::String(data) => data,
                    serde_json::Value::Null => return failed("JSON deserialization returned null"),
                    _ => return failed("JSON deserialization threw an exception"),
                };

                if data.encode_utf16().count() > 200 {
                    logger::write_line(LOG_IDENT, "Data cannot be longer than 200 characters");
                    return;
                }

                activity.update(|d| d.rpc_launch_data = data.clone());
            }
            _ => {}
        }

        self.notify(ActivityEvent::RpcMessage(message));

        reader.last_rpc_request = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOB: &str = "aabbccdd-0011-2233-4455-66778899aabb";

    struct Session {
        watcher: ActivityWatcher,
        reader: Reader,
        events: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Session {
        fn new() -> Self {
            let watcher = ActivityWatcher::new(None);
            let events = Arc::new(Mutex::new(Vec::new()));
            let log = events.clone();
            watcher.subscribe(move |e| {
                log.lock().unwrap().push(match e {
                    ActivityEvent::LogOpen => "open",
                    ActivityEvent::GameJoin => "join",
                    ActivityEvent::GameLeave => "leave",
                    ActivityEvent::AppClose => "close",
                    ActivityEvent::RpcMessage(_) => "message",
                })
            });
            Self { watcher, reader: Reader::default(), events }
        }

        fn line(&mut self, message: &str) {
            self.watcher.read_log_entry(&mut self.reader, &format!("2026-01-01T00:00:00.000Z,1.0,abc,6 {message}"));
        }

        fn join(&mut self, universe: i64, referral: &str) {
            self.line(&format!("[FLog::Output] ! Joining game '{JOB}' place 123 at 10.1.2.3"));
            self.line(&format!("[FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:123, referral_page:{referral}, universeid:{universe}, userid:77,"));
            self.line("[FLog::Network] UDMUX Address = 128.116.1.1, Port = 50000 | RCC Server Address = 10.1.2.3, Port = 50001");
            self.line("[FLog::Network] Replicator created: 1");
        }
    }

    #[test]
    fn a_session() {
        let mut s = Session::new();
        s.join(9, "x");
        let first = s.watcher.data();
        let d = first.get();
        assert!(s.watcher.in_game());
        assert_eq!((d.place_id, d.universe_id, d.user_id, d.machine_address.as_str()), (123, 9, 77, "128.116.1.1"));
        assert_eq!(d.invite_deeplink(true), format!("roblox://experiences/start?placeId=123&gameInstanceId={JOB}"));

        s.line(r#"[FLog::CreatorOutput] [BloxstrapRPC] {"command":"SetLaunchData","data":"a b"}"#);
        assert!(s.watcher.data().get().invite_deeplink(true).ends_with("&launchData=a+b"));
        assert!(!s.watcher.data().get().invite_deeplink(false).contains("launchData"));
        // too soon after the last one
        s.line(r#"[FLog::CreatorOutput] [BloxstrapRPC] {"command":"SetLaunchData","data":"later"}"#);
        assert_eq!(s.watcher.data().get().rpc_launch_data, "a b");

        // teleport to a reserved server of the same experience
        s.line(r#"[FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl x JoinTypeId"%3a4%2c"#);
        s.line("[FLog::Network] Time to disconnect replication data: 0.1");
        assert!(!s.watcher.in_game());
        s.join(9, "x");
        let second = s.watcher.data().get();
        assert_eq!(second.server_type, ServerType::Reserved);
        assert!(second.root.unwrap().is_same(&first));

        // and one more, which has the same root
        s.line("[FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl x");
        s.line("[FLog::Network] Time to disconnect replication data: 0.1");
        s.join(9, "RequestPrivateGame");
        let third = s.watcher.data().get();
        assert_eq!(third.server_type, ServerType::Private);
        assert!(third.root.unwrap().is_same(&first));

        s.line("[FLog::Network] Time to disconnect replication data: 0.1");
        s.line("[FLog::SingleSurfaceApp] leaveUGCGameInternal");
        assert_eq!(s.watcher.history().len(), 3);
        assert_eq!(*s.events.lock().unwrap(), ["join", "message", "leave", "join", "leave", "join", "leave", "close"]);
    }

    #[test]
    fn cancelled_join_and_noise() {
        let mut s = Session::new();
        s.line(&format!("[FLog::Output] ! Joining game '{JOB}' place 5 at 1.2.3.4"));
        assert_eq!(s.watcher.data().get().place_id, 5);
        s.line("[FLog::SingleSurfaceApp] leaveUGCGameInternal");
        assert_eq!(s.watcher.data().get().place_id, 0);
        s.line("[FLog::Output] ! Joining game 'nonsense'");
        s.watcher.read_log_entry(&mut s.reader, "continuation");
        assert_eq!(s.watcher.data().get().place_id, 0);
        let info = |city: &str| IpInfoResponse { city: city.into(), region: "Singapore".into(), country: "SG".into() };
        assert_eq!((format_location(&info("Singapore")), format_location(&info("X"))), ("Singapore, SG".into(), "X, Singapore, SG".into()));
    }
}
