//! Details of experiences and users, fetched once and then kept.

use std::sync::{Arc, Mutex};

use crate::{
    api::{ApiArrayResponse, GameDetailResponse, GetUserResponse, ThumbnailResponse},
    error::{Error, Kind, Result},
    http,
};

#[derive(Debug)]
pub struct UniverseDetails {
    pub data: GameDetailResponse,
    /// A 128x128 icon
    pub thumbnail: ThumbnailResponse,
}

static UNIVERSES: Mutex<Vec<Arc<UniverseDetails>>> = Mutex::new(Vec::new());

impl UniverseDetails {
    pub fn load_from_cache(id: i64) -> Option<Arc<Self>> {
        UNIVERSES.lock().unwrap().iter().find(|u| u.data.id == id).cloned()
    }

    /// Puts experiences into the cache
    pub fn fetch(ids: &[i64]) -> Result<()> {
        let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");

        let games = http::get_json::<ApiArrayResponse<GameDetailResponse>>(&format!("https://games.roblox.com/v1/games?universeIds={list}"))?.data;
        if games.is_empty() {
            return Ok(());
        }

        let thumbnails = http::get_json::<ApiArrayResponse<ThumbnailResponse>>(&format!(
            "https://thumbnails.roblox.com/v1/games/icons?universeIds={list}&returnPolicy=PlaceHolder&size=128x128&format=Png&isCircular=false"
        ))?
        .data;
        if thumbnails.is_empty() {
            return Err(Error::new(Kind::InvalidHttpResponse, "Roblox API for Game Thumbnails returned invalid data"));
        }

        for id in ids {
            let data = games.iter().find(|g| g.id == *id);
            let thumbnail = thumbnails.iter().find(|t| t.target_id == *id);
            let (Some(data), Some(thumbnail)) = (data, thumbnail) else {
                return Err(Error::new(Kind::InvalidOperation, "Sequence contains no elements"));
            };
            UNIVERSES.lock().unwrap().push(Arc::new(Self { data: data.clone(), thumbnail: thumbnail.clone() }));
        }

        Ok(())
    }
}

pub struct UserDetails {
    pub data: GetUserResponse,
    pub thumbnail: ThumbnailResponse,
}

static USERS: Mutex<Vec<Arc<UserDetails>>> = Mutex::new(Vec::new());

impl UserDetails {
    pub fn fetch(id: i64) -> Result<Arc<Self>> {
        if let Some(user) = USERS.lock().unwrap().iter().find(|u| u.data.id == id) {
            return Ok(user.clone());
        }

        let data = http::get_json::<GetUserResponse>(&format!("https://users.roblox.com/v1/users/{id}"))?;

        // we can remove '-headshot' from the url if we want a full avatar picture
        let thumbnail = http::get_json::<ApiArrayResponse<ThumbnailResponse>>(&format!(
            "https://thumbnails.roblox.com/v1/users/avatar-headshot?userIds={id}&size=180x180&format=Png&isCircular=false"
        ))?
        .data
        .into_iter()
        .next()
        .ok_or_else(|| Error::new(Kind::InvalidHttpResponse, "Roblox API for Thumbnails returned invalid data"))?;

        let user = Arc::new(Self { data, thumbnail });
        USERS.lock().unwrap().push(user.clone());
        Ok(user)
    }
}
