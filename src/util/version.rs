//! Version numbers of two to four parts, compared part by part.

use std::{cmp::Ordering, fmt, path::Path};

use windows::{
    Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
    core::HSTRING,
};

use crate::{
    error::{Error, Kind, Result},
    logger,
};

/// Parts that weren't given are -1, which makes `1.2` lower than `1.2.0`
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version {
    pub major: i32,
    pub minor: i32,
    pub build: i32,
    pub revision: i32,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = [-1; 4];
        let mut count = 0;
        for part in text.split('.') {
            let value: i32 = part.trim().parse().ok().filter(|v| *v >= 0)?;
            *parts.get_mut(count)? = value;
            count += 1;
        }
        (count >= 2).then_some(Self { major: parts[0], minor: parts[1], build: parts[2], revision: parts[3] })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)?;
        for part in [self.build, self.revision] {
            if part >= 0 {
                write!(f, ".{part}")?;
            }
        }
        Ok(())
    }
}

/// Accepts a leading `v` and ignores commit information after a `+`
pub fn from_string(text: &str) -> Result<Version> {
    let trimmed = text.strip_prefix('v').unwrap_or(text);
    let trimmed = trimmed.split('+').next().unwrap_or_default();
    Version::parse(trimmed).ok_or_else(|| Error::new(Kind::Format, format!("'{text}' is not a valid version")))
}

pub fn compare(a: &str, b: &str) -> Result<Ordering> {
    match (from_string(a), from_string(b)) {
        (Ok(a), Ok(b)) => Ok(a.cmp(&b)),
        (Err(e), _) | (_, Err(e)) => {
            logger::write_line("Utilities::CompareVersions", "An exception occurred when comparing versions");
            logger::write_line("Utilities::CompareVersions", format!("versionStr1={a} versionStr2={b}"));
            Err(e)
        }
    }
}

pub fn parse_safe(text: &str) -> Option<Version> {
    let version = Version::parse(text);
    if version.is_none() {
        logger::write_line("Utilities::ParseVersionSafe", format!("Failed to convert {text} to a valid Version type."));
    }
    version
}

/// The ProductVersion string in the resources of an executable
pub fn product_version(path: &Path) -> Option<String> {
    unsafe {
        let file = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr() as _).ok()?;

        let query = |block: &str| -> Option<(*const u16, usize)> {
            let mut value = std::ptr::null_mut();
            let mut length = 0u32;
            VerQueryValueW(data.as_ptr() as _, &HSTRING::from(block), &mut value, &mut length).as_bool().then_some(())?;
            (!value.is_null() && length > 0).then_some((value as *const u16, length as usize))
        };

        let mut tables = Vec::new();
        if let Some((translation, length)) = query(r"\VarFileInfo\Translation")
            && length >= 4
        {
            tables.push(format!("{:04x}{:04x}", *translation, *translation.add(1)));
        }
        tables.extend(["040904b0", "040904e4", "04090000", "000004b0"].map(str::to_owned));

        for table in tables {
            if let Some((value, length)) = query(&format!(r"\StringFileInfo\{table}\ProductVersion")) {
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(value, length));
                return Some(text.trim_end_matches('\0').to_owned());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparing() {
        assert_eq!(compare("v2.12.0", "2.12.0+abc").unwrap(), Ordering::Equal);
        assert_eq!(compare("2.9.0", "2.12.0").unwrap(), Ordering::Less);
        assert_eq!(compare("2.12.0.1", "2.12.0").unwrap(), Ordering::Greater);
        assert_eq!(compare("2.12", "2.12.0").unwrap(), Ordering::Less);
        assert!(compare("abc", "2.12.0").is_err());
        assert_eq!(Version::parse("0.650.0.6500000").unwrap().to_string(), "0.650.0.6500000");
        assert_eq!(Version::parse("1"), None);
    }

    #[test]
    fn reads_product_version() {
        let kernel = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32/kernel32.dll");
        assert!(product_version(&kernel).unwrap().starts_with("10."));
    }
}
