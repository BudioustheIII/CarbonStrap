//! Roblox builds that are chosen by their version name, like `version-0123456789abcdef`.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use md5::{Digest, Md5};

use crate::{
    app_data::AppData,
    bootstrapper::{APP_SETTINGS, extract_zip},
    deployment,
    error::{Error, Kind, Result},
    fmt, http,
    i18n::{keys as S, tr},
    logger,
    manifest::{self, Package},
    paths,
    util::{filesystem, hash, sync::Event, time::DateTime, version::Version},
};

const PREFIX: &str = "version-";
const HASH_LENGTH: usize = 16;

/// The proper form of a version name, or what is wrong with it.
///
/// Names end up in addresses and paths, so nothing else may get through.
pub fn parse_name(text: &str) -> Result<String, String> {
    let text = text.trim().to_lowercase();
    let hash = text.strip_prefix(PREFIX).unwrap_or(&text);

    if Version::parse(&text.replace(", ", ".")).is_some() {
        return Err(tr(S::Menu_Deployment_Invalid_Number));
    }
    // without the prefix it has to be complete, as it could be anything
    if hash.len() == text.len() && !(hash.len() == HASH_LENGTH && hash.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(tr(S::Menu_Deployment_Invalid_Prefix));
    }
    if let Some(wrong) = hash.chars().find(|c| !c.is_ascii_hexdigit()) {
        return Err(fmt!(S::Menu_Deployment_Invalid_Character, wrong));
    }
    if hash.len() != HASH_LENGTH {
        return Err(fmt!(S::Menu_Deployment_Invalid_Length, hash.len()));
    }
    Ok(format!("{PREFIX}{hash}"))
}

/// The proper form of a channel name, or what is wrong with it
pub fn parse_channel(text: &str) -> Result<String, String> {
    let name = text.trim().to_lowercase();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(tr(S::Menu_Deployment_Channel_Invalid));
    }
    // older names of the default channel
    Ok(if name == "live" || name == "zlive" { deployment::DEFAULT_CHANNEL.to_owned() } else { name })
}

/// Does the error mean that there is no such version, unlike a connection problem?
pub fn is_missing(error: &Error) -> bool {
    matches!(error.kind, Kind::VersionNotFound | Kind::Http(Some(403 | 404)))
}

#[derive(Clone, Debug)]
pub struct Build {
    pub name: String,
    pub product: AppData,
    pub packages: Vec<Package>,
    pub uploaded: Option<DateTime>,
}

impl Build {
    pub fn packed_size(&self) -> i64 {
        self.packages.iter().map(|p| i64::from(p.packed_size)).sum()
    }

    pub fn size(&self) -> i64 {
        self.packages.iter().map(|p| i64::from(p.size)).sum()
    }
}

/// Is it Roblox or Roblox Studio?
fn product_of(packages: &[Package]) -> Option<AppData> {
    let has = |name| packages.iter().any(|p| p.name == name);
    if has("RobloxApp.zip") {
        Some(AppData::Player)
    } else if has("RobloxStudio.zip") {
        Some(AppData::Studio)
    } else {
        None
    }
}

/// Looks a version up on the servers of Roblox. If `product` is given, it has to be a version of that.
pub fn find(name: &str, product: Option<AppData>) -> Result<Build> {
    let name = parse_name(name).map_err(|message| Error::new(Kind::Format, message))?;
    deployment::initialize_connectivity()?;

    let missing = || Error::new(Kind::VersionNotFound, fmt!(S::Menu_Deployment_NotFound, name));
    let response = http::get(&deployment::get_location(&format!("/{name}-rbxPkgManifest.txt")))
        .map_err(|e| if is_missing(&e) { missing() } else { e })?;
    let uploaded = response.headers().get("last-modified").and_then(|v| v.to_str().ok()).and_then(DateTime::parse_rfc822);
    let packages = manifest::parse(&response.text()?)?;

    let actual = product_of(&packages).ok_or_else(missing)?;
    if let Some(product) = product.filter(|p| *p != actual) {
        return Err(Error::new(
            Kind::VersionNotFound,
            fmt!(S::Menu_Deployment_WrongProduct, actual.product_name(), product.product_name()),
        ));
    }
    Ok(Build { name, product: actual, packages, uploaded })
}

/// How far a download is, and the way to stop it
pub struct Download {
    pub done: AtomicI64,
    pub total: i64,
    pub cancel: Event,
    finished: Event,
}

impl Download {
    /// From 0 to 1
    pub fn progress(&self) -> f32 {
        (self.done.load(Ordering::Relaxed) as f64 / self.total.max(1) as f64).clamp(0.0, 1.0) as f32
    }
}

static CURRENT: Mutex<Option<Arc<Download>>> = Mutex::new(None);

pub fn is_downloading() -> bool {
    CURRENT.lock().unwrap().is_some()
}

/// Stops the current download and gives it a moment to remove its files
pub fn stop() {
    let current = CURRENT.lock().unwrap().clone();
    if let Some(download) = current {
        download.cancel.set();
        download.finished.wait_timeout(Duration::from_secs(10));
    }
}

/// Has to be called before `run`, which it is for
pub fn start(build: &Build) -> Arc<Download> {
    let download = Arc::new(Download {
        done: AtomicI64::new(0),
        total: build.packed_size(),
        cancel: Event::manual(),
        finished: Event::manual(),
    });
    *CURRENT.lock().unwrap() = Some(download.clone());
    download
}

/// Downloads a build to a new folder within `parent`, ready to be started. Nothing is left behind if it doesn't work out.
pub fn run(build: &Build, parent: &Path, download: &Download) -> Result<PathBuf> {
    let result = download_to(build, parent, download);
    *CURRENT.lock().unwrap() = None;
    download.finished.set();
    result
}

fn download_to(build: &Build, parent: &Path, download: &Download) -> Result<PathBuf> {
    const LOG_IDENT: &str = "Builds::Download";

    let target = parent.join(&build.name);
    // someone else's files must never be mixed up with these, or be removed with them
    if target.exists() {
        return Err(Error::new(Kind::InvalidOperation, fmt!(S::Menu_Deployment_FolderExists, target.display())));
    }
    let free = filesystem::free_disk_space(parent);
    // the space on network drives isn't known
    if free >= 0 && free < build.size() + build.packages.iter().map(|p| i64::from(p.packed_size)).max().unwrap_or(0) {
        return Err(Error::new(Kind::Io, tr(S::Bootstrapper_NotEnoughSpace)));
    }

    logger::write_line(LOG_IDENT, format!("Downloading {} to {}", build.name, target.display()));
    fs::create_dir(&target)?;

    let result = (|| {
        for package in &build.packages {
            add_package(build, package, &target, download)?;
        }
        fs::write(target.join("AppSettings.xml"), APP_SETTINGS)?;
        Ok(())
    })();

    if let Err(e) = result {
        logger::write_exception(LOG_IDENT, &e);
        if let Err(e) = fs::remove_dir_all(&target) {
            logger::write_exception(LOG_IDENT, &e.into());
        }
        return Err(e);
    }
    logger::write_line(LOG_IDENT, "Finished");
    Ok(target)
}

fn add_package(build: &Build, package: &Package, target: &Path, download: &Download) -> Result<()> {
    const LOG_IDENT: &str = "Builds::AddPackage";
    const TRIES: u32 = 5;

    let Some(directory) = build.product.package_directory(&package.name) else {
        logger::write_line(LOG_IDENT, format!("WARNING: {} was not found in the package map!", package.name));
        download.done.fetch_add(package.packed_size.into(), Ordering::Relaxed);
        return Ok(());
    };
    let folder = target.join(directory.trim_end_matches('\\'));
    let check_cancelled = || if download.cancel.is_set() { Err(Error::cancelled()) } else { Ok(()) };

    // the installed version may have the same one
    let known = package.download_path();
    if known.starts_with(paths::downloads()) && known.is_file() && hash::from_file(&known)? == package.signature {
        download.done.fetch_add(package.packed_size.into(), Ordering::Relaxed);
        extract_zip(&known, &folder, None, &download.cancel)?;
        return check_cancelled();
    }

    let file = target.join("download.part");
    let url = deployment::get_location(&format!("/{}-{}", build.name, package.name));
    let mut attempt = 1;
    loop {
        check_cancelled()?;
        let before = download.done.load(Ordering::Relaxed);
        match fetch(&url, &file, package, download) {
            Ok(()) => break,
            Err(e) if download.cancel.is_set() || attempt == TRIES => return Err(e),
            Err(e) => {
                logger::write_line(LOG_IDENT, format!("Failed to download {} ({attempt}/{TRIES})", package.name));
                logger::write_exception(LOG_IDENT, &e);
                download.done.store(before, Ordering::Relaxed);
                attempt += 1;
            }
        }
    }
    extract_zip(&file, &folder, None, &download.cancel)?;
    fs::remove_file(&file)?;
    check_cancelled()
}

fn fetch(url: &str, file: &Path, package: &Package, download: &Download) -> Result<()> {
    let mut response = http::ensure_success(http::get_streaming(url)?)?;
    let mut file = File::create(file)?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if download.cancel.is_set() {
            return Err(Error::cancelled());
        }
        let count = response.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        hasher.update(&buffer[..count]);
        download.done.fetch_add(count as i64, Ordering::Relaxed);
    }
    let hash = hash::stringify(&hasher.finalize());
    if hash != package.signature {
        return Err(Error::new(
            Kind::ChecksumFailed,
            format!("Failed to verify download of {url}\n\nExpected hash: {}\nGot hash: {hash}", package.signature),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let good = "version-52ce6b53b208434f";
        for text in [good, "  version-52ce6b53b208434f\r\n", "VERSION-52CE6B53B208434F", "52ce6b53b208434f"] {
            assert_eq!(parse_name(text).as_deref(), Ok(good), "{text}");
        }
        let problem = |text: &str| parse_name(text).unwrap_err();
        assert_eq!(problem("0.751.0.7511605"), tr(S::Menu_Deployment_Invalid_Number));
        assert_eq!(problem("0, 751, 0, 7511605"), tr(S::Menu_Deployment_Invalid_Number));
        for text in ["", "abc", "version", "52ce6b53b208434", "version_52ce6b53b208434f", "../52ce6b53b208434f"] {
            assert_eq!(problem(text), tr(S::Menu_Deployment_Invalid_Prefix), "{text}");
        }
        assert_eq!(problem("version-hidden"), fmt!(S::Menu_Deployment_Invalid_Character, 'h'));
        assert_eq!(problem("version-..\\..\\windows"), fmt!(S::Menu_Deployment_Invalid_Character, '.'));
        assert_eq!(problem("version-52ce6b53b208434é"), fmt!(S::Menu_Deployment_Invalid_Character, 'é'));
        assert_eq!(problem("version-"), fmt!(S::Menu_Deployment_Invalid_Length, 0));
        assert_eq!(problem("version-52ce6b53b208434f0"), fmt!(S::Menu_Deployment_Invalid_Length, 17));
    }

    #[test]
    fn channels() {
        assert_eq!(parse_channel(" zFlag-Test_1 ").as_deref(), Ok("zflag-test_1"));
        assert_eq!(parse_channel("LIVE").as_deref(), Ok("production"));
        for text in ["", " ", "a/b", "a b", "a?b", "é"] {
            assert!(parse_channel(text).is_err(), "{text}");
        }
    }

    #[test]
    fn products() {
        let packages = |names: &[&str]| -> Vec<Package> {
            names.iter().map(|n| Package { name: (*n).to_owned(), signature: String::new(), packed_size: 1, size: 2 }).collect()
        };
        assert_eq!(product_of(&packages(&["ssl.zip", "RobloxApp.zip"])), Some(AppData::Player));
        assert_eq!(product_of(&packages(&["RobloxStudio.zip"])), Some(AppData::Studio));
        assert_eq!(product_of(&packages(&["ssl.zip"])), None);
    }

    #[test]
    fn existing_folders_are_left_alone() {
        let parent = std::env::temp_dir().join(format!("carbonstrap-builds-test-{}", std::process::id()));
        let build = Build { name: "version-0000000000000000".into(), product: AppData::Player, packages: Vec::new(), uploaded: None };
        fs::create_dir_all(parent.join(&build.name)).unwrap();
        fs::write(parent.join(&build.name).join("mine.txt"), "x").unwrap();
        let download = start(&build);
        assert!(is_downloading());
        assert_eq!(run(&build, &parent, &download).unwrap_err().kind, Kind::InvalidOperation);
        assert!(!is_downloading() && parent.join(&build.name).join("mine.txt").is_file());
        fs::remove_dir_all(parent).unwrap();
    }

    /// Needs the internet and downloads a few hundred megabytes to CARBONSTRAP_BUILDS
    #[test]
    #[ignore]
    fn real_builds() {
        let folder = PathBuf::from(std::env::var("CARBONSTRAP_BUILDS").unwrap());
        let latest = deployment::get_info_for(deployment::DEFAULT_CHANNEL, AppData::Player.binary_type()).unwrap();
        let build = find(&latest.version_guid, Some(AppData::Player)).unwrap();
        assert!(build.uploaded.is_some());
        assert_eq!(find(&latest.version_guid, Some(AppData::Studio)).unwrap_err().kind, Kind::VersionNotFound);
        assert_eq!(find("version-0000000000000000", None).unwrap_err().kind, Kind::VersionNotFound);
        let studio = deployment::get_info_for(deployment::DEFAULT_CHANNEL, AppData::Studio.binary_type()).unwrap();
        assert_eq!(find(&studio.version_guid, None).unwrap().product, AppData::Studio);
        let error = deployment::get_info_for("nosuchchannelx", AppData::Player.binary_type()).unwrap_err();
        assert!(matches!(error.kind, Kind::InvalidChannel(_)));

        // stopping removes everything
        let download = start(&build);
        let (other, parent, handle) = (build.clone(), folder.clone(), download.clone());
        let thread = std::thread::spawn(move || run(&other, &parent, &handle));
        while download.done.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        stop();
        assert!(thread.join().unwrap().unwrap_err().is_cancellation());
        assert!(!folder.join(&build.name).exists());

        let download = start(&build);
        let target = run(&build, &folder, &download).unwrap();
        assert_eq!(download.progress(), 1.0);
        assert!(target.join("RobloxPlayerBeta.exe").is_file() && target.join("content\\fonts").is_dir());
        assert!(target.join("AppSettings.xml").is_file() && !target.join("download.part").exists());
    }
}
