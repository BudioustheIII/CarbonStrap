use std::{sync::Arc, time::Duration};

use super::sync::Event;
use crate::{
    api::{ThumbnailBatchResponse, ThumbnailRequest, ThumbnailResponse},
    error::{Error, Kind, Result},
    http, logger,
};

/// Image locations in the order of the requests. Images that couldn't be made are missing.
pub fn get_urls(mut requests: Vec<ThumbnailRequest>, cancel: &Arc<Event>) -> Result<Vec<Option<String>>> {
    const LOG_IDENT: &str = "Thumbnails::GetThumbnailUrlsAsync";
    const RETRIES: u32 = 5;
    const RETRY_TIME_INCREMENT: u64 = 500;

    for (i, request) in requests.iter_mut().enumerate() {
        request.request_id = Some(i.to_string());
    }

    let mut responses: Vec<ThumbnailResponse> = Vec::new();

    for i in 1..=RETRIES {
        if cancel.is_set() {
            return Err(Error::cancelled());
        }

        responses = http::post_json_with_retries::<ThumbnailBatchResponse>("https://thumbnails.roblox.com/v1/batch", &requests, 3)?.data;

        if responses.iter().all(|r| r.state != "Pending") {
            break;
        }

        if i == RETRIES {
            logger::write_line(LOG_IDENT, "Ran out of retries");
        } else if cancel.wait_timeout(Duration::from_millis(RETRY_TIME_INCREMENT * i as u64)) {
            return Err(Error::cancelled());
        }
    }

    let mut urls = vec![None; requests.len()];

    for item in responses {
        match item.state.as_str() {
            "Completed" => {}
            "Pending" => logger::write_line(LOG_IDENT, format!("{} is still pending", item.target_id)),
            "Error" => logger::write_line(
                LOG_IDENT,
                format!("{} got error code {} ({})", item.target_id, item.error_code, item.error_message.unwrap_or_default()),
            ),
            other => logger::write_line(LOG_IDENT, format!("{} got \"{other}\"", item.target_id)),
        }

        let slot = item.request_id.parse::<usize>().ok().and_then(|i| urls.get_mut(i));
        *slot.ok_or_else(|| Error::new(Kind::InvalidHttpResponse, "Thumbnail response has an unknown request id"))? = item.image_url;
    }

    Ok(urls)
}
