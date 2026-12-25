//! Registers the app as the handler of Roblox links and place files.

use std::path::Path;

use super::registry::{Key, Root, delete_tree};
use crate::{error::Result, logger, paths};

const ROBLOX_PLACE_KEY: &str = "Roblox.Place";

fn register_protocol(key: &str, name: &str, handler: &Path, handler_param: &str) -> Result<()> {
    let handler = handler.display();
    let command = format!("\"{handler}\" {handler_param}");

    let path = format!("Software\\Classes\\{key}");
    let uri_key = Key::create(Root::CurrentUser, &path)?;
    let icon_key = Key::create(Root::CurrentUser, &format!("{path}\\DefaultIcon"))?;
    let command_key = Key::create(Root::CurrentUser, &format!("{path}\\shell\\open\\command"))?;

    if !uri_key.exists("") {
        uri_key.set_string_safe("", &format!("URL: {name} Protocol"))?;
        uri_key.set_string_safe("URL Protocol", "")?;
    }

    if command_key.get_string("").as_deref() != Some(&command) {
        icon_key.set_string_safe("", &handler.to_string())?;
        command_key.set_string_safe("", &command)?;
    }

    Ok(())
}

/// Makes the app handle Roblox Player links
pub fn register_player() -> Result<()> {
    register_player_with(&paths::application(), "-player \"%1\"")
}

pub fn register_player_with(handler: &Path, handler_param: &str) -> Result<()> {
    register_protocol("roblox", "Roblox", handler, handler_param)?;
    register_protocol("roblox-player", "Roblox", handler, handler_param)
}

/// Makes the app handle Roblox Studio links and place files
pub fn register_studio() -> Result<()> {
    register_studio_protocol(&paths::application(), "-studio \"%1\"")?;
    register_studio_file_class(&paths::application(), "-studio \"%1\"")?;
    register_studio_file_type(".rbxl")?;
    register_studio_file_type(".rbxlx")
}

pub fn register_studio_protocol(handler: &Path, handler_param: &str) -> Result<()> {
    register_protocol("roblox-studio", "Roblox", handler, handler_param)?;
    register_protocol("roblox-studio-auth", "Roblox", handler, handler_param)
}

pub fn register_studio_file_class(handler: &Path, handler_param: &str) -> Result<()> {
    let handler = handler.display();
    let path = format!("Software\\Classes\\{ROBLOX_PLACE_KEY}");

    let values = [
        (path.clone(), "Roblox Place".to_owned()),
        (format!("{path}\\shell\\Open\\command"), format!("\"{handler}\" {handler_param}")),
        (format!("{path}\\shell\\Open"), "Open".to_owned()),
        (format!("{path}\\DefaultIcon"), format!("{handler},0")),
    ];

    for (key, value) in values {
        let key = Key::create(Root::CurrentUser, &key)?;
        if key.get_string("").as_deref() != Some(&value) {
            key.set_string_safe("", &value)?;
        }
    }

    Ok(())
}

fn register_studio_file_type(extension: &str) -> Result<()> {
    let key = Key::create(Root::CurrentUser, &format!("Software\\Classes\\{extension}"))?;
    Key::create(Root::CurrentUser, &format!("Software\\Classes\\{extension}\\{ROBLOX_PLACE_KEY}\\ShellNew"))?;

    if key.get_string("").as_deref() != Some(ROBLOX_PLACE_KEY) {
        key.set_string_safe("", ROBLOX_PLACE_KEY)?;
    }

    Ok(())
}

pub fn unregister(key: &str) {
    if let Err(e) = delete_tree(&format!("Software\\Classes\\{key}")) {
        logger::write_line("Protocol::Unregister", format!("Failed to unregister {key}: {e}"));
    }
}
