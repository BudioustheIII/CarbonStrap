//! Zip files that the user exports.

use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use windows::Win32::System::SystemInformation::GetLocalTime;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{
    error::{Error, Result},
    logger,
    util::process,
};

/// Writes files with their names in the archive. Files that cannot be read are left out if `skip_unreadable` is set.
pub fn write(files: &[(PathBuf, String)], target: &Path, skip_unreadable: bool) -> Result<()> {
    const LOG_IDENT: &str = "Archive::Write";

    let now = unsafe { GetLocalTime() };
    let part = |n: u16| n as u8;
    let time = zip::DateTime::from_date_and_time(
        now.wYear,
        part(now.wMonth),
        part(now.wDay),
        part(now.wHour),
        part(now.wMinute),
        part(now.wSecond),
    );
    let options = SimpleFileOptions::default().last_modified_time(time.unwrap_or_default());

    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, name) in files {
        let content = match fs::read(path) {
            Ok(content) => content,
            Err(e) if skip_unreadable => {
                logger::write_line(LOG_IDENT, format!("Failed to open '{}'", path.display()));
                logger::write_exception(LOG_IDENT, &Error::from(e));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        archive.start_file(name.replace('\\', "/"), options)?;
        archive.write_all(&content)?;
    }
    Ok(fs::write(target, archive.finish()?.into_inner())?)
}

/// Opens the folder of a file with the file selected
pub fn show_in_explorer(file: &Path) {
    if let Err(e) = process::spawn(Path::new("explorer.exe"), &format!("/select,\"{}\"", file.display()), None) {
        logger::write_exception("Archive::ShowInExplorer", &e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let folder = std::env::temp_dir().join(format!("carbonstrap-zip-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, target) = (folder.join("a.txt"), folder.join("out.zip"));
        fs::write(&file, "content").unwrap();
        let files = [(file, "Config\\a.txt".to_owned()), (folder.join("missing"), "b".to_owned())];
        assert!(write(&files, &target, false).is_err());
        write(&files, &target, true).unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&target).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("Config/a.txt").unwrap(), &mut text).unwrap();
        assert_eq!(text, "content");
        fs::remove_dir_all(folder).unwrap();
    }
}
