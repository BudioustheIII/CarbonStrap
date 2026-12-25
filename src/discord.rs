//! Shows what is being played as Discord Rich Presence.

use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::io::AsRawHandle,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Value, json};
use windows::Win32::{Foundation::HANDLE, System::Pipes::PeekNamedPipe};

use crate::{
    activity::{ActivityEvent, ActivityWatcher, Message},
    api::ThumbnailRequest,
    app::SETTINGS,
    enums::ServerType,
    error::{Error, Kind, Result},
    frontend,
    i18n::{keys as S, tr},
    logger,
    roblox_api::{UniverseDetails, UserDetails},
    util::{sync::Event, thumbnails},
};

const CLIENT_ID: &str = "1005469189907173486";

const RESET: &str = "<reset>";

#[derive(Clone, Default, Debug, PartialEq)]
struct Presence {
    details: String,
    state: String,
    /// Unix time in milliseconds
    start: Option<u64>,
    end: Option<u64>,
    large_image: String,
    large_text: String,
    small_image: String,
    small_text: String,
    buttons: Vec<(&'static str, String)>,
}

/// Discord doesn't accept texts that are too long
fn shorten(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

impl Presence {
    fn to_json(&self) -> Value {
        fn put(object: &mut Value, key: &str, text: &str, limit: usize) {
            if !text.is_empty() {
                object[key] = shorten(text, limit).into();
            }
        }

        let mut activity = json!({});
        put(&mut activity, "details", &self.details, 128);
        put(&mut activity, "state", &self.state, 128);

        let mut timestamps = json!({});
        if let Some(start) = self.start {
            timestamps["start"] = start.into();
        }
        if let Some(end) = self.end {
            timestamps["end"] = end.into();
        }
        activity["timestamps"] = timestamps;

        let mut assets = json!({});
        put(&mut assets, "large_image", &self.large_image, 256);
        put(&mut assets, "large_text", &self.large_text, 128);
        put(&mut assets, "small_image", &self.small_image, 256);
        put(&mut assets, "small_text", &self.small_text, 128);
        activity["assets"] = assets;

        activity["buttons"] = self.buttons.iter().map(|(label, url)| json!({"label": label, "url": shorten(url, 512)})).collect();
        activity
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ImageRequest {
    asset_id: Option<u64>,
    hover_text: Option<String>,
    clear: bool,
    reset: bool,
}

/// What an experience can change about the presence
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PresenceRequest {
    details: Option<String>,
    state: Option<String>,
    time_start: Option<u64>,
    time_end: Option<u64>,
    small_image: Option<ImageRequest>,
    large_image: Option<ImageRequest>,
}

#[derive(Default)]
struct State {
    current: Option<Presence>,
    original: Option<Presence>,
    queue: VecDeque<Message>,
    thumbnail_cache: Vec<(u64, String)>,
    small_image_being_fetched: Option<u64>,
    large_image_being_fetched: Option<u64>,
    fetch_cancel: Option<Arc<Event>>,
    visible: bool,
}

pub struct DiscordRichPresence {
    client: RpcClient,
    activity_watcher: Arc<ActivityWatcher>,
    state: Mutex<State>,
}

impl DiscordRichPresence {
    pub fn new(activity_watcher: Arc<ActivityWatcher>) -> Arc<Self> {
        let presence = Arc::new(Self {
            client: RpcClient::start(),
            activity_watcher: activity_watcher.clone(),
            state: Mutex::new(State { visible: true, ..Default::default() }),
        });

        let target = presence.clone();
        activity_watcher.subscribe(move |event| match event {
            ActivityEvent::GameJoin | ActivityEvent::GameLeave => {
                let target = target.clone();
                thread::spawn(move || target.set_current_game());
            }
            ActivityEvent::RpcMessage(message) => target.process_rpc_message(message, true),
            _ => {}
        });

        presence
    }

    fn process_rpc_message(self: &Arc<Self>, message: &Message, implicit_update: bool) {
        let command = message.command.as_deref().unwrap_or_default();

        if command != "SetRichPresence" && command != "SetLaunchData" {
            return;
        }

        {
            let mut state = self.state.lock().unwrap();

            if state.current.is_none() || state.original.is_none() {
                logger::write_line("DiscordRichPresence::ProcessRPCMessage", "Presence is not set, enqueuing message");
                state.queue.push_back(message.clone());
                return;
            }

            if command == "SetLaunchData" {
                let buttons = self.buttons();
                if let Some(current) = &mut state.current {
                    current.buttons = buttons;
                }
            } else {
                self.process_set_rich_presence(&mut state, message, implicit_update);
            }
        }

        if implicit_update {
            self.update_presence();
        }
    }

    fn process_set_rich_presence(self: &Arc<Self>, state: &mut State, message: &Message, implicit_update: bool) {
        const LOG_IDENT: &str = "DiscordRichPresence::ProcessSetRichPresence";

        if let Some(cancel) = state.fetch_cancel.take() {
            cancel.set();
        }

        let request = match serde_json::from_value::<Option<PresenceRequest>>(message.data.clone()) {
            Ok(Some(request)) => request,
            Ok(None) => return logger::write_line(LOG_IDENT, "Failed to parse message! (JSON deserialization returned null)"),
            Err(_) => return logger::write_line(LOG_IDENT, "Failed to parse message! (JSON deserialization threw an exception)"),
        };

        // only set small image if account display is disabled, doesnt make sense to override it if it is true
        let show_account = SETTINGS.with(|s| s.show_account_on_rich_presence);

        if apply_request(state, request, show_account) {
            let cancel = Arc::new(Event::manual());
            state.fetch_cancel = Some(cancel.clone());

            let (small, large) = (state.small_image_being_fetched, state.large_image_being_fetched);
            let target = self.clone();
            thread::spawn(move || {
                if let Err(e) = target.update_presence_icons(small, large, implicit_update, &cancel)
                    && !e.is_cancellation()
                {
                    logger::write_exception("DiscordRichPresence::UpdatePresenceIconsAsync", &e);
                }
            });
        }
    }

    fn update_presence_icons(&self, small: Option<u64>, large: Option<u64>, implicit_update: bool, cancel: &Arc<Event>) -> Result<()> {
        let ids: Vec<u64> = small.into_iter().chain(large).collect();
        let requests = ids
            .iter()
            .map(|id| ThumbnailRequest {
                target_id: *id,
                kind: "Asset".to_owned(),
                size: "512x512".to_owned(),
                is_circular: false,
                ..Default::default()
            })
            .collect();

        let urls = thumbnails::get_urls(requests, cancel)?;

        {
            let mut state = self.state.lock().unwrap();

            // another message may have replaced the images in the meantime
            if cancel.is_set() {
                return Err(Error::cancelled());
            }

            for (id, url) in ids.iter().zip(&urls) {
                if let Some(url) = url {
                    add_to_cache(&mut state.thumbnail_cache, *id, url.clone());
                }
            }

            let mut urls = urls.into_iter().map(Option::unwrap_or_default);
            if let Some(current) = &mut state.current {
                if small.is_some() {
                    current.small_image = urls.next().unwrap_or_default();
                }
                if large.is_some() {
                    current.large_image = urls.next().unwrap_or_default();
                }
            }

            state.small_image_being_fetched = None;
            state.large_image_being_fetched = None;
        }

        if implicit_update {
            self.update_presence();
        }
        Ok(())
    }

    pub fn set_visibility(&self, visible: bool) {
        logger::write_line(
            "DiscordRichPresence::SetVisibility",
            format!("Setting presence visibility ({})", if visible { "True" } else { "False" }),
        );

        self.state.lock().unwrap().visible = visible;

        if visible {
            self.update_presence();
        } else {
            self.client.set(None);
        }
    }

    fn set_current_game(self: &Arc<Self>) {
        const LOG_IDENT: &str = "DiscordRichPresence::SetCurrentGame";

        if !self.activity_watcher.in_game() {
            logger::write_line(LOG_IDENT, "Not in game, clearing presence");

            {
                let mut state = self.state.lock().unwrap();
                state.current = None;
                state.original = None;
                state.queue.clear();
            }

            self.update_presence();
            return;
        }

        let activity = self.activity_watcher.data();
        let data = activity.get();

        logger::write_line(LOG_IDENT, format!("Setting presence for Place ID {}", data.place_id));

        // preserve time spent playing if we're teleporting between places in the same universe
        let time_started = data.root.as_ref().map_or(data.time_joined, |r| r.with(|r| r.time_joined));

        let details = data.universe_details.clone().map_or_else(
            || {
                UniverseDetails::fetch(&[data.universe_id])?;
                UniverseDetails::load_from_cache(data.universe_id)
                    .ok_or_else(|| Error::new(Kind::InvalidHttpResponse, "Roblox API for Game Details returned no data"))
            },
            Ok,
        );

        let details = match details {
            Ok(details) => details,
            Err(e) => {
                logger::write_exception(LOG_IDENT, &e);
                frontend::show_message_box(
                    &format!("{}\n\n{}", tr(S::ActivityWatcher_RichPresenceLoadFailed), e.message),
                    frontend::Image::Warning,
                    frontend::Buttons::Ok,
                );
                return;
            }
        };
        activity.update(|a| a.universe_details = Some(details.clone()));

        let mut small_image = "roblox".to_owned();
        let mut small_text = "Roblox".to_owned();

        if SETTINGS.with(|s| s.show_account_on_rich_presence) {
            match UserDetails::fetch(data.user_id) {
                Ok(user) => {
                    small_image = user.thumbnail.image_url.clone().unwrap_or_default();
                    // i.e. "axell (@Axelan_se)"
                    small_text = format!("Playing on {} (@{})", user.data.display_name, user.data.name);
                }
                Err(e) => return logger::write_exception(LOG_IDENT, &e),
            }
        }

        if !self.activity_watcher.in_game() || !self.activity_watcher.data().is_same(&activity) {
            logger::write_line(LOG_IDENT, "Aborting presence set because game activity has changed");
            return;
        }

        let game = &details.data;
        let state_text = match activity.with(|a| a.server_type) {
            ServerType::Private => "In a private server".to_owned(),
            ServerType::Reserved => "In a reserved server".to_owned(),
            ServerType::Public => format!("by {}{}", game.creator.name, if game.creator.has_verified_badge { " ☑️" } else { "" }),
        };

        let presence = Presence {
            details: pad_name(&game.name),
            state: state_text,
            start: Some(time_started.unix_millis().max(0) as u64),
            end: None,
            large_image: details.thumbnail.image_url.clone().unwrap_or_default(),
            large_text: game.name.clone(),
            small_image,
            small_text,
            buttons: self.buttons(),
        };

        let queued = {
            let mut state = self.state.lock().unwrap();
            // the original is used for configuration from BloxstrapRPC
            state.original = Some(presence.clone());
            state.current = Some(presence);
            state.queue.pop_front()
        };

        if let Some(message) = queued {
            logger::write_line(LOG_IDENT, "Processing queued messages");
            self.process_rpc_message(&message, false);
        }

        self.update_presence();
    }

    fn buttons(&self) -> Vec<(&'static str, String)> {
        let data = self.activity_watcher.data().get();
        let mut buttons = Vec::new();

        let can_join = match data.server_type {
            ServerType::Public => true,
            ServerType::Reserved => !data.rpc_launch_data.is_empty(),
            ServerType::Private => false,
        };

        if can_join && !SETTINGS.with(|s| s.hide_rpc_buttons) {
            buttons.push(("Join server", data.invite_deeplink(true)));
        }

        buttons.push(("See game page", format!("https://www.roblox.com/games/{}", data.place_id)));
        buttons
    }

    fn update_presence(&self) {
        const LOG_IDENT: &str = "DiscordRichPresence::UpdatePresence";

        let state = self.state.lock().unwrap();

        match &state.current {
            None => {
                logger::write_line(LOG_IDENT, "Presence is empty, clearing");
                self.client.set(None);
            }
            Some(current) => {
                logger::write_line(LOG_IDENT, "Updating presence");
                if state.visible {
                    self.client.set(Some(current.to_json()));
                }
            }
        }
    }

    pub fn dispose(&self) {
        logger::write_line("DiscordRichPresence::Dispose", "Cleaning up Discord RPC and Presence");
        self.client.stop();
    }
}

/// Names of a single character aren't accepted, so invisible ones are added
fn pad_name(name: &str) -> String {
    if name.encode_utf16().count() < 2 { format!("{name}\u{2800}\u{2800}\u{2800}") } else { name.to_owned() }
}

fn add_to_cache(cache: &mut Vec<(u64, String)>, id: u64, url: String) {
    const SIZE: usize = 20;
    if cache.len() >= SIZE {
        cache.pop();
    }
    cache.push((id, url));
}

/// Changes the current presence. True if images need to be fetched.
fn apply_request(state: &mut State, request: PresenceRequest, show_account: bool) -> bool {
    const LOG_IDENT: &str = "DiscordRichPresence::ProcessSetRichPresence";

    let State { current: Some(current), original: Some(original), thumbnail_cache, .. } = state else { return false };

    let text = |name: &str, new: Option<String>, target: &mut String, original: &str| match new {
        None => {}
        Some(new) if new.encode_utf16().count() > 128 => {
            logger::write_line(LOG_IDENT, format!("{name} cannot be longer than 128 characters"));
        }
        Some(new) if new == RESET => *target = original.to_owned(),
        Some(new) => *target = new,
    };

    text("Details", request.details, &mut current.details, &original.details);
    text("State", request.state, &mut current.state, &original.state);

    let time = |new: Option<u64>, target: &mut Option<u64>| match new {
        None => {}
        Some(0) => *target = None,
        Some(seconds) => *target = Some(seconds.saturating_mul(1000)),
    };

    time(request.time_start, &mut current.start);
    time(request.time_end, &mut current.end);

    type Target<'a> = (&'a mut String, &'a mut String);
    let image = |request: Option<ImageRequest>, (key, hover): Target, original: (&str, &str), fetching: &mut Option<u64>| {
        let Some(request) = request else { return };

        if request.clear {
            key.clear();
            *fetching = None;
        } else if request.reset {
            *key = original.0.to_owned();
            *hover = original.1.to_owned();
            *fetching = None;
        } else {
            if let Some(id) = request.asset_id {
                match thumbnail_cache.iter().find(|(cached, _)| *cached == id) {
                    None => *fetching = Some(id),
                    Some((_, url)) => {
                        *key = url.clone();
                        *fetching = None;
                    }
                }
            }
            if let Some(text) = request.hover_text {
                *hover = text;
            }
        }
    };

    image(
        request.small_image.filter(|_| !show_account),
        (&mut current.small_image, &mut current.small_text),
        (&original.small_image, &original.small_text),
        &mut state.small_image_being_fetched,
    );
    image(
        request.large_image,
        (&mut current.large_image, &mut current.large_text),
        (&original.large_image, &original.large_text),
        &mut state.large_image_being_fetched,
    );

    state.small_image_being_fetched.is_some() || state.large_image_being_fetched.is_some()
}

enum Command {
    Set(Option<Value>),
    Stop(mpsc::Sender<()>),
}

/// Talks to the Discord app over its named pipe
struct RpcClient {
    sender: mpsc::Sender<Command>,
}

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

struct Connection {
    pipe: File,
    received: Vec<u8>,
    nonce: u32,
}

fn encode_frame(op: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 8);
    frame.extend(op.to_le_bytes());
    frame.extend((payload.len() as u32).to_le_bytes());
    frame.extend(payload);
    frame
}

/// Takes the first complete frame from what has been received
fn take_frame(received: &mut Vec<u8>) -> Option<(u32, Vec<u8>)> {
    let op = u32::from_le_bytes(received.get(..4)?.try_into().ok()?);
    let length = u32::from_le_bytes(received.get(4..8)?.try_into().ok()?) as usize;
    if received.len() < 8 + length {
        return None;
    }
    let payload = received[8..8 + length].to_vec();
    received.drain(..8 + length);
    Some((op, payload))
}

impl Connection {
    fn open() -> Option<Self> {
        let pipe = (0..10).find_map(|i| OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok())?;
        let mut connection = Self { pipe, received: Vec::new(), nonce: 0 };
        connection.send(OP_HANDSHAKE, &json!({"v": 1, "client_id": CLIENT_ID})).ok()?;
        Some(connection)
    }

    fn send(&mut self, op: u32, payload: &Value) -> std::io::Result<()> {
        self.pipe.write_all(&encode_frame(op, payload.to_string().as_bytes()))
    }

    fn set_activity(&mut self, activity: &Option<Value>) -> std::io::Result<()> {
        self.nonce += 1;
        self.send(
            OP_FRAME,
            &json!({
                "cmd": "SET_ACTIVITY",
                "args": {"pid": std::process::id(), "activity": activity},
                "nonce": self.nonce.to_string(),
            }),
        )
    }

    /// Handles what Discord has sent. True once it is ready for commands.
    fn receive(&mut self) -> std::io::Result<bool> {
        const LOG_IDENT: &str = "DiscordRichPresence";

        let mut available = 0;
        unsafe { PeekNamedPipe(HANDLE(self.pipe.as_raw_handle()), None, 0, None, Some(&mut available), None)? };
        if available > 0 {
            let start = self.received.len();
            self.received.resize(start + available as usize, 0);
            self.pipe.read_exact(&mut self.received[start..])?;
        }

        let mut ready = false;

        while let Some((op, payload)) = take_frame(&mut self.received) {
            let message: Value = serde_json::from_slice(&payload).unwrap_or_default();
            match op {
                OP_FRAME => match (message["evt"].as_str(), message["cmd"].as_str()) {
                    (Some("READY"), _) => {
                        let user = &message["data"]["user"];
                        logger::write_line(
                            LOG_IDENT,
                            format!(
                                "Received ready from user {} ({})",
                                user["username"].as_str().unwrap_or_default(),
                                user["id"].as_str().unwrap_or_default()
                            ),
                        );
                        ready = true;
                    }
                    (Some("ERROR"), _) => logger::write_line(
                        LOG_IDENT,
                        format!("An RPC error occurred - {}", message["data"]["message"].as_str().unwrap_or_default()),
                    ),
                    (_, Some("SET_ACTIVITY")) => logger::write_line(LOG_IDENT, "Presence updated"),
                    _ => {}
                },
                OP_PING => self.send(OP_PONG, &message)?,
                OP_CLOSE => {
                    return Err(std::io::Error::other(format!(
                        "{} ({})",
                        message["message"].as_str().unwrap_or_default(),
                        message["code"].as_i64().unwrap_or_default()
                    )));
                }
                _ => {}
            }
        }

        Ok(ready)
    }
}

impl RpcClient {
    fn start() -> Self {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || Self::run(&receiver));
        Self { sender }
    }

    fn run(receiver: &mpsc::Receiver<Command>) {
        const LOG_IDENT: &str = "DiscordRichPresence";
        const POLL: Duration = Duration::from_millis(100);
        const LONGEST_RETRY: Duration = Duration::from_secs(60);

        let mut connection: Option<Connection> = None;
        let mut is_ready = false;
        let mut wanted: Option<Value> = None;
        let mut has_unsent = false;
        let mut retry = Duration::from_millis(500);
        let mut next_attempt = Instant::now();

        loop {
            let wait = if connection.is_some() { POLL } else { next_attempt.saturating_duration_since(Instant::now()) };

            match receiver.recv_timeout(wait) {
                Ok(Command::Set(activity)) => {
                    // only the newest one matters
                    has_unsent |= activity != wanted;
                    wanted = activity;
                }
                Ok(Command::Stop(done)) => {
                    if let Some(connection) = connection.as_mut().filter(|_| is_ready) {
                        let _ = connection.set_activity(&None);
                    }
                    drop(connection);
                    let _ = done.send(());
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }

            let Some(open) = &mut connection else {
                if Instant::now() < next_attempt {
                    continue;
                }
                connection = Connection::open();
                if connection.is_some() {
                    logger::write_line(LOG_IDENT, "Established connection with Discord RPC");
                } else {
                    next_attempt = Instant::now() + retry;
                    retry = (retry * 2).min(LONGEST_RETRY);
                }
                continue;
            };

            let result = open.receive().and_then(|ready| {
                if ready {
                    is_ready = true;
                    has_unsent = wanted.is_some();
                    retry = Duration::from_millis(500);
                }
                if is_ready && has_unsent {
                    open.set_activity(&wanted)?;
                    has_unsent = false;
                }
                Ok(())
            });

            if let Err(e) = result {
                logger::write_line(LOG_IDENT, format!("Lost connection to Discord RPC - {e}"));
                connection = None;
                is_ready = false;
                next_attempt = Instant::now() + retry;
                retry = (retry * 2).min(LONGEST_RETRY);
            }
        }
    }

    fn set(&self, activity: Option<Value>) {
        let _ = self.sender.send(Command::Set(activity));
    }

    fn stop(&self) {
        let (sender, receiver) = mpsc::channel();
        if self.sender.send(Command::Stop(sender)).is_ok() {
            let _ = receiver.recv_timeout(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let presence = Presence { details: "Game".into(), state: "by X".into(), start: Some(1), large_image: "big".into(), ..Default::default() };
        State { current: Some(presence.clone()), original: Some(presence), visible: true, ..Default::default() }
    }

    fn apply(state: &mut State, json: &str, show_account: bool) -> bool {
        apply_request(state, serde_json::from_str(json).unwrap(), show_account)
    }

    #[test]
    fn requests_change_the_presence() {
        let mut s = state();
        assert!(!apply(&mut s, r#"{"details":"New","state":"S","timeStart":0,"timeEnd":5}"#, false));
        let c = s.current.clone().unwrap();
        assert_eq!((c.details.as_str(), c.state.as_str(), c.start, c.end), ("New", "S", None, Some(5000)));
        apply(&mut s, &format!(r#"{{"details":"<reset>","state":"{}"}}"#, "x".repeat(129)), false);
        assert_eq!((s.current.as_ref().unwrap().details.as_str(), s.current.as_ref().unwrap().state.as_str()), ("Game", "S"));
    }

    #[test]
    fn requests_change_images() {
        let mut s = state();
        assert!(apply(&mut s, r#"{"largeImage":{"assetId":7,"hoverText":"h"}}"#, false));
        assert_eq!(s.large_image_being_fetched, Some(7));
        s.thumbnail_cache.push((7, "url".into()));
        assert!(!apply(&mut s, r#"{"largeImage":{"assetId":7}}"#, false));
        assert_eq!(s.current.as_ref().unwrap().large_image, "url");
        assert!(!apply(&mut s, r#"{"largeImage":{"reset":true}}"#, false));
        assert_eq!(s.current.as_ref().unwrap().large_image, "big");
        assert!(!apply(&mut s, r#"{"largeImage":{"clear":true},"smallImage":{"assetId":1}}"#, true));
        assert_eq!(s.current.as_ref().unwrap().large_image, "");
    }

    #[test]
    fn wire_format() {
        let mut data = encode_frame(1, b"{}");
        data.extend(encode_frame(3, b"x"));
        data.extend([1, 0]);
        assert_eq!(take_frame(&mut data), Some((1, b"{}".to_vec())));
        assert_eq!(take_frame(&mut data), Some((3, b"x".to_vec())));
        assert_eq!(take_frame(&mut data), None);
        let json = state().current.unwrap().to_json();
        assert_eq!(json["assets"], json!({"large_image": "big"}));
        assert_eq!(shorten("aé", 2), "a");
        assert_eq!(pad_name("x").chars().count(), 4);
    }
}
