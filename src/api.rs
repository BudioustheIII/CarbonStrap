//! Responses of the web services that are used.

use serde::{Deserialize, Deserializer, Serialize};

fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, Deserialize)]
pub struct GithubRelease {
    pub tag_name: String,
    pub assets: Option<Vec<GithubReleaseAsset>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GithubReleaseAsset {
    pub browser_download_url: String,
    pub name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct IpInfoResponse {
    #[serde(deserialize_with = "null_default")]
    pub city: String,
    #[serde(deserialize_with = "null_default")]
    pub country: String,
    #[serde(deserialize_with = "null_default")]
    pub region: String,
}

#[derive(Debug, Deserialize)]
pub struct ApiArrayResponse<T> {
    pub data: Vec<T>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ClientVersion {
    pub version: String,
    #[serde(rename = "clientVersionUpload")]
    pub version_guid: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameCreator {
    pub id: i64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub has_verified_badge: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameDetailResponse {
    pub id: i64,
    pub root_place_id: i64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub creator: GameCreator,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GetUserResponse {
    pub id: i64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub display_name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailRequest {
    pub request_id: Option<String>,
    pub target_id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub size: String,
    pub format: String,
    pub is_circular: bool,
}

impl Default for ThumbnailRequest {
    fn default() -> Self {
        Self {
            request_id: None,
            target_id: 0,
            kind: "Avatar".to_owned(),
            size: "30x30".to_owned(),
            format: "Png".to_owned(),
            is_circular: true,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThumbnailResponse {
    #[serde(deserialize_with = "null_default")]
    pub request_id: String,
    #[serde(deserialize_with = "null_default")]
    pub error_code: i64,
    pub error_message: Option<String>,
    pub target_id: i64,
    /// Error, Completed, InReview, Pending, Blocked or TemporarilyUnavailable
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub image_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ThumbnailBatchResponse {
    pub data: Vec<ThumbnailResponse>,
}

