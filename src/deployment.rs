//! Where Roblox is downloaded from and which version is current.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, RwLock, mpsc},
    time::Duration,
};

use crate::{
    api::ClientVersion,
    error::{Error, Kind, Result},
    http, logger,
    util::sync::Event,
};

pub const DEFAULT_CHANNEL: &str = "production";

const VERSION_STUDIO_HASH: &str = "version-012732894899482c";

const BAD_CHANNEL_CODES: [u16; 3] = [401, 403, 404];

/// The locations that are tried, in case one of them doesn't work. The number is how many seconds each gets as a head start.
const BASE_URLS: [(&str, u64); 5] = [
    ("https://setup.rbxcdn.com", 0),
    ("https://setup-aws.rbxcdn.com", 2),
    ("https://setup-ak.rbxcdn.com", 2),
    ("https://roblox-setup.cachefly.net", 2),
    ("https://s3.amazonaws.com/setup.roblox.com", 4),
];

struct State {
    channel: String,
    binary_type: &'static str,
    base_url: Option<&'static str>,
}

static STATE: LazyLock<RwLock<State>> =
    LazyLock::new(|| RwLock::new(State { channel: DEFAULT_CHANNEL.to_owned(), binary_type: "WindowsPlayer", base_url: None }));

static CLIENT_VERSION_CACHE: LazyLock<Mutex<HashMap<String, ClientVersion>>> = LazyLock::new(Mutex::default);

pub fn channel() -> String {
    STATE.read().unwrap().channel.clone()
}

pub fn set_channel(channel: &str) {
    STATE.write().unwrap().channel = channel.to_owned();
}

pub fn set_binary_type(binary_type: &'static str) {
    STATE.write().unwrap().binary_type = binary_type;
}

pub fn is_default_channel() -> bool {
    channel().eq_ignore_ascii_case(DEFAULT_CHANNEL)
}

pub fn base_url() -> Option<&'static str> {
    STATE.read().unwrap().base_url
}

fn test_connection(url: &'static str, delay: u64, cancel: &Event) -> Result<&'static str> {
    let log_ident = format!("Deployment::TestConnection<{url}>");

    if cancel.wait_timeout(Duration::from_secs(delay)) {
        return Err(Error::cancelled());
    }

    logger::write_line(&log_ident, "Connecting...");

    let result = (|| {
        // versionStudio is the version of the last MFC Studio that was deployed, which never changes
        let content = http::get_string(&format!("{url}/versionStudio"))?;
        if content != VERSION_STUDIO_HASH {
            return Err(Error::new(
                Kind::InvalidHttpResponse,
                format!("versionStudio response does not match (expected \"{VERSION_STUDIO_HASH}\", got \"{content}\")"),
            ));
        }
        Ok(url)
    })();

    match &result {
        Err(e) if e.is_cancellation() => logger::write_line(&log_ident, "Connectivity test cancelled."),
        Err(e) => logger::write_exception(&log_ident, e),
        Ok(_) => {}
    }

    result
}

/// Picks the best location, which also tells whether there is a connection at all
pub fn initialize_connectivity() -> Result<()> {
    const LOG_IDENT: &str = "Deployment::InitializeConnectivity";

    logger::write_line(LOG_IDENT, "Testing connectivity...");

    if base_url().is_some() {
        return Ok(());
    }

    let cancel = Arc::new(Event::manual());
    let (sender, receiver) = mpsc::channel();

    for (url, delay) in BASE_URLS {
        let (sender, cancel) = (sender.clone(), cancel.clone());
        std::thread::spawn(move || {
            let _ = sender.send(test_connection(url, delay, &cancel));
        });
    }
    drop(sender);

    let mut first_error = None;
    let found = receiver.iter().find_map(|result| match result {
        Ok(url) => Some(url),
        Err(e) => {
            if !e.is_cancellation() {
                first_error.get_or_insert(e);
            }
            None
        }
    });
    cancel.set();

    match found {
        Some(url) => {
            STATE.write().unwrap().base_url = Some(url);
            logger::write_line(LOG_IDENT, format!("Got {url} as the optimal base URL"));
            Ok(())
        }
        None => Err(first_error.unwrap_or_else(|| Error::new(Kind::Timeout, "All connection attempts timed out."))),
    }
}

pub fn get_location(resource: &str) -> String {
    format!("{}/channel/common{resource}", base_url().unwrap_or_default())
}

/// The current version on the current channel
pub fn get_info() -> Result<ClientVersion> {
    let binary_type = STATE.read().unwrap().binary_type;
    get_info_for(&channel(), binary_type)
}

/// The current version on a channel
pub fn get_info_for(channel: &str, binary_type: &str) -> Result<ClientVersion> {
    const LOG_IDENT: &str = "Deployment::GetInfo";

    let is_default = channel.eq_ignore_ascii_case(DEFAULT_CHANNEL);

    logger::write_line(LOG_IDENT, format!("Getting deploy info for channel {channel}"));

    let cache_key = format!("{channel}-{binary_type}");
    if let Some(version) = CLIENT_VERSION_CACHE.lock().unwrap().get(&cache_key) {
        logger::write_line(LOG_IDENT, "Deploy information is cached");
        return Ok(version.clone());
    }

    let mut path = format!("/v2/client-version/{binary_type}");
    if !is_default {
        path.push_str(&format!("/channel/{channel}"));
    }

    // these mean that the channel doesn't exist or isn't for us, unlike a server problem
    let invalid_channel = |e: &Error| match e.kind {
        Kind::Http(Some(code)) if !is_default && BAD_CHANNEL_CODES.contains(&code) => Some(Error::new(
            Kind::InvalidChannel(Some(code)),
            "Exception of type 'Bloxstrap.Exceptions.InvalidChannelException' was thrown.",
        )),
        _ => None,
    };

    let version = match http::get_json::<ClientVersion>(&format!("https://clientsettingscdn.roblox.com{path}")) {
        Ok(version) => version,
        Err(e) => {
            if let Some(e) = invalid_channel(&e) {
                return Err(e);
            }

            logger::write_line(LOG_IDENT, "Failed to contact clientsettingscdn! Falling back to clientsettings...");
            logger::write_exception(LOG_IDENT, &e);

            http::get_json(&format!("https://clientsettings.roblox.com{path}")).map_err(|e| invalid_channel(&e).unwrap_or(e))?
        }
    };

    CLIENT_VERSION_CACHE.lock().unwrap().insert(cache_key, version.clone());
    Ok(version)
}
