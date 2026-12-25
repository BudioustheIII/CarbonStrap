//! The package list of a Roblox version.
//!
//! Format taken from Roblox Studio Mod Manager, MIT License, Copyright (c) 2015-present MaximumADHD

use std::{fmt, path::PathBuf};

use crate::{
    error::{Error, Kind, Result},
    paths,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub signature: String,
    pub packed_size: i32,
    pub size: i32,
}

impl Package {
    pub fn download_path(&self) -> PathBuf {
        paths::downloads().join(&self.signature)
    }
}

impl fmt::Display for Package {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.signature, self.name)
    }
}

pub fn parse(data: &str) -> Result<Vec<Package>> {
    let mut lines = data.lines();

    let version = lines.next().unwrap_or_default();
    if version != "v0" {
        return Err(Error::new(Kind::NotSupported, format!("Unexpected package manifest version: {version} (expected v0!)")));
    }

    let mut packages = Vec::new();

    while let (Some(name), Some(signature), Some(packed_size), Some(size)) = (lines.next(), lines.next(), lines.next(), lines.next()) {
        if name.is_empty() || signature.is_empty() || packed_size.is_empty() || size.is_empty() {
            break;
        }

        // ignore launcher
        if name == "RobloxPlayerLauncher.exe" {
            break;
        }

        packages.push(Package {
            name: name.to_owned(),
            signature: signature.to_owned(),
            packed_size: packed_size.trim().parse()?,
            size: size.trim().parse()?,
        });
    }

    Ok(packages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_until_the_launcher() {
        let packages = parse("v0\r\na.zip\r\nabc\r\n10\r\n20\r\nb.zip\r\ndef\r\n1\r\n2\r\nRobloxPlayerLauncher.exe\r\nx\r\n1\r\n1\r\n").unwrap();
        assert_eq!(packages.len(), 2);
        assert_eq!(packages[0].to_string(), "[abc] a.zip");
        assert_eq!((packages[1].packed_size, packages[1].size), (1, 2));
        assert_eq!(parse("v1\n").unwrap_err().kind, Kind::NotSupported);
        assert!(parse("v0\na\nb\nc\nd\n").is_err());
        assert!(parse("v0\n").unwrap().is_empty());
    }
}
