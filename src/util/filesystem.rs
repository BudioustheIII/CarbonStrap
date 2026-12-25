use std::{
    fs,
    path::{Path, PathBuf},
};

use windows::{
    Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDriveStringsW},
    core::HSTRING,
};

use crate::{error::Result, logger};

/// Free bytes on the drive that holds the path, or -1 if that isn't a local drive
pub fn free_disk_space(path: &Path) -> i64 {
    let path = path.to_string_lossy().to_uppercase();
    let mut buffer = [0u16; 512];
    let length = unsafe { GetLogicalDriveStringsW(Some(&mut buffer)) } as usize;

    for drive in String::from_utf16_lossy(&buffer[..length.min(buffer.len())]).split('\0').filter(|d| !d.is_empty()) {
        if path.starts_with(&drive.to_uppercase()) {
            let mut free = 0u64;
            unsafe {
                if GetDiskFreeSpaceExW(&HSTRING::from(drive), Some(&mut free), None, None).is_ok() {
                    return free as i64;
                }
            }
        }
    }

    -1
}

/// Makes sure that a file isn't read-only, so it can be replaced or deleted
pub fn assert_read_only(path: &Path) {
    let Ok(metadata) = fs::metadata(path) else { return };
    let mut permissions = metadata.permissions();

    if !permissions.readonly() {
        return;
    }

    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);

    if let Err(e) = fs::set_permissions(path, permissions) {
        logger::write_exception("Filesystem::AssertReadOnly", &e.into());
    }

    logger::write_line("Filesystem::AssertReadOnly", format!("The following file was set as read-only: {}", path.display()));
}

/// Every file below a directory
pub fn files_recursive(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut directories = Vec::new();

    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() { directories.push(path) } else { files.push(path) }
    }
    for directory in directories {
        files.extend(files_recursive(&directory)?);
    }

    Ok(files)
}

/// Deletes a file, being fine with it not existing
pub fn delete_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && path.parent().is_none_or(Path::exists) => Ok(()),
        other => Ok(other?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_files_can_be_deleted_afterwards() {
        let dir = std::env::temp_dir().join(format!("corestrap-fs-{}", std::process::id()));
        fs::create_dir_all(dir.join("a")).unwrap();
        let file = dir.join("a/b.txt");
        fs::write(&file, "x").unwrap();
        let mut p = fs::metadata(&file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&file, p).unwrap();

        assert_eq!(files_recursive(&dir).unwrap(), vec![file.clone()]);
        delete_file(&file).unwrap();
        delete_file(&file).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(free_disk_space(&std::env::temp_dir()) > 0);
        assert_eq!(free_disk_space(Path::new(r"\\server\share")), -1);
    }
}
