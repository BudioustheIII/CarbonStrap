//! Web requests. All of them block, so they belong on background threads.

use std::{
    fs::{self, File},
    io,
    path::Path,
    sync::{LazyLock, OnceLock, mpsc},
    time::Duration,
};

use reqwest::blocking::{Client, Response};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    error::{Error, Kind, Result},
    logger,
};

const TIMEOUT: Duration = Duration::from_secs(30);

static USER_AGENT: OnceLock<String> = OnceLock::new();

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent(USER_AGENT.get().map_or(crate::app::PROJECT_NAME, String::as_str))
        .timeout(TIMEOUT)
        .connect_timeout(TIMEOUT)
        .build()
        .expect("the HTTP client could not be created")
});

pub fn set_user_agent(user_agent: String) {
    let _ = USER_AGENT.set(user_agent);
}

fn log_request(method: &str, url: &str) {
    logger::write_line("HttpClientLoggingHandler::ProcessRequest", format!("{method} {url}"));
}

fn log_response(response: &Response) {
    logger::write_line(
        "HttpClientLoggingHandler::ProcessResponse",
        format!("{} {} {}", response.status().as_u16(), response.status().canonical_reason().unwrap_or_default(), response.url()),
    );
}

/// The response whatever its status is
pub fn get_any_status(url: &str) -> Result<Response> {
    log_request("GET", url);
    let response = CLIENT.get(url).send()?;
    log_response(&response);
    Ok(response)
}

pub fn ensure_success(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(Error::new(
        Kind::Http(Some(status.as_u16())),
        format!(
            "Response status code does not indicate success: {} ({}).",
            status.as_u16(),
            status.canonical_reason().unwrap_or_default()
        ),
    ))
}

pub fn get(url: &str) -> Result<Response> {
    ensure_success(get_any_status(url)?)
}

pub fn get_string(url: &str) -> Result<String> {
    Ok(get(url)?.text()?)
}

pub fn get_bytes(url: &str) -> Result<Vec<u8>> {
    Ok(get(url)?.bytes()?.to_vec())
}

pub fn get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    Ok(serde_json::from_str(&get_string(url)?)?)
}

/// For downloads, where only the wait for the start of the response is limited. The status isn't checked.
pub fn get_streaming(url: &str) -> Result<Response> {
    const NO_LIMIT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

    log_request("GET", url);

    let (sender, receiver) = mpsc::channel();
    let request = CLIENT.get(url).timeout(NO_LIMIT);
    std::thread::spawn(move || {
        let _ = sender.send(request.send());
    });

    let response = receiver.recv_timeout(TIMEOUT).map_err(|_| {
        Error::new(Kind::Timeout, "The request was canceled due to the configured HttpClient.Timeout of 30 seconds elapsing.")
    })??;
    log_response(&response);
    Ok(response)
}

/// Saves a file. It only appears under its name once it is complete.
pub fn download(url: &str, path: &Path) -> Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".part");

    let mut response = ensure_success(get_streaming(url)?)?;
    let mut file = File::create(&partial)?;
    io::copy(&mut response, &mut file)?;
    drop(file);

    fs::rename(partial, path)?;
    Ok(())
}

pub fn post_text(url: &str, body: String) -> Result<Response> {
    log_request("POST", url);
    let response = CLIENT.post(url).header("Content-Type", "text/plain; charset=utf-8").body(body).send()?;
    log_response(&response);
    Ok(response)
}

pub fn post_json_with_retries<T: DeserializeOwned>(url: &str, body: &impl Serialize, retries: u32) -> Result<T> {
    let body = serde_json::to_string(body)?;
    let mut attempt = 1;
    loop {
        match post_text(url, body.clone()) {
            Ok(response) => return Ok(serde_json::from_str(&ensure_success(response)?.text()?)?),
            Err(e) if e.kind == Kind::Timeout => return Err(e),
            Err(e) => {
                logger::write_exception("HttpClientEx::PostWithRetriesAsync", &e);
                if attempt == retries {
                    return Err(e);
                }
                attempt += 1;
            }
        }
    }
}
