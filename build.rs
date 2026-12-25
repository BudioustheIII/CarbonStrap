//! Turns the translation files, theme colours and build information into generated code.

use std::{
    collections::HashMap,
    env,
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets");

    generate_strings(&root.join("assets/strings"), &out);
    generate_colours(&root.join("assets/theme_colors.txt"), &out);
    build_metadata();
    windows_resources();
}

fn read_resx(path: &Path) -> Vec<(String, String)> {
    let text = fs::read_to_string(path).unwrap();
    let text = text.trim_start_matches('\u{feff}');
    let doc = roxmltree::Document::parse(text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));

    doc.root_element()
        .children()
        .filter(|n| n.has_tag_name("data"))
        .map(|n| {
            let name = n.attribute("name").expect("resource without a name").to_owned();
            let value = n
                .children()
                .find(|c| c.has_tag_name("value"))
                .map(|v| v.descendants().filter_map(|t| if t.is_text() { t.text() } else { None }).collect::<String>())
                .unwrap_or_default();
            (name, value)
        })
        .collect()
}

/// Every key becomes a constant, so a misspelt key fails to compile.
///
/// Each language is a deflated list of `present: u8, length: u32, utf8` in key order.
fn generate_strings(dir: &Path, out: &Path) {
    let neutral = read_resx(&dir.join("Strings.resx"));
    let index: HashMap<&str, usize> = neutral.iter().enumerate().map(|(i, (k, _))| (k.as_str(), i)).collect();
    assert_eq!(index.len(), neutral.len(), "duplicate resource names");

    let mut code = String::new();
    writeln!(code, "pub const KEY_NAMES: [&str; {}] = [", neutral.len()).unwrap();
    for (name, _) in &neutral {
        writeln!(code, "    {name:?},").unwrap();
    }
    code.push_str("];\n#[allow(non_upper_case_globals, dead_code)]\npub mod keys {\n    use super::Key;\n");
    for (i, (name, _)) in neutral.iter().enumerate() {
        writeln!(code, "    pub const {}: Key = Key({i});", name.replace(['.', '-', ' '], "_")).unwrap();
    }
    code.push_str("}\n");

    let mut files: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();

    writeln!(code, "pub static LANGUAGES: &[(&str, &[u8])] = &[").unwrap();
    for path in files {
        let file = path.file_name().unwrap().to_str().unwrap().to_owned();
        let Some(culture) = file.strip_prefix("Strings.").and_then(|f| f.strip_suffix("resx")) else { continue };
        let culture = culture.trim_end_matches('.');

        let mut values: Vec<Option<String>> = vec![None; neutral.len()];
        for (name, value) in read_resx(&path) {
            if let Some(&i) = index.get(name.as_str()) {
                values[i] = Some(value);
            }
        }

        let mut raw = Vec::new();
        for value in &values {
            match value {
                Some(v) => {
                    raw.push(1);
                    raw.extend((v.len() as u32).to_le_bytes());
                    raw.extend(v.as_bytes());
                }
                None => raw.push(0),
            }
        }

        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(&raw).unwrap();
        let blob = format!("strings_{}.bin", if culture.is_empty() { "neutral" } else { culture });
        fs::write(out.join(&blob), encoder.finish().unwrap()).unwrap();

        writeln!(code, "    ({culture:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{blob}\"))),").unwrap();
    }
    code.push_str("];\n");

    fs::write(out.join("strings.rs"), code).unwrap();
}

fn generate_colours(path: &Path, out: &Path) {
    let text = fs::read_to_string(path).unwrap();
    let rows: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect())
        .collect();

    // these depend on the system accent colour and are filled in at runtime
    let accents = ["SystemAccentColor", "SystemAccentColorPrimary", "SystemAccentColorSecondary", "SystemAccentColorTertiary"];

    let mut code = String::from("#[allow(dead_code)]\n#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]\n#[repr(u16)]\npub enum Res {\n");
    for row in &rows {
        writeln!(code, "    {},", row[0]).unwrap();
    }
    for accent in accents {
        writeln!(code, "    {accent},").unwrap();
    }
    code.push_str("}\n");

    let count = rows.len() + accents.len();
    writeln!(code, "pub const RES_COUNT: usize = {count};").unwrap();
    writeln!(code, "pub static RES_NAMES: [&str; {count}] = [").unwrap();
    for name in rows.iter().map(|r| r[0]).chain(accents) {
        writeln!(code, "    {name:?},").unwrap();
    }
    code.push_str("];\n");
    for (table, column) in [("DARK", 1), ("LIGHT", 2)] {
        writeln!(code, "static {table}: [u32; {count}] = [").unwrap();
        for row in &rows {
            writeln!(code, "    0x{},", row[column]).unwrap();
        }
        for _ in accents {
            code.push_str("    0xFFFFFFFF,\n");
        }
        code.push_str("];\n");
    }

    fs::write(out.join("colours.rs"), code).unwrap();
}

fn build_metadata() {
    for name in ["CommitHash", "CommitRef"] {
        println!("cargo:rerun-if-env-changed={name}");
        println!("cargo:rustc-env=BUILD_{}={}", name.to_uppercase(), env::var(name).unwrap_or_default());
    }

    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    println!("cargo:rustc-env=BUILD_TIMESTAMP={timestamp}");

    let name = |variable| env::var(variable).unwrap_or_default();
    // release builds are given to others, who should not see whose computer it was
    let machine = if name("PROFILE") == "release" {
        "a local release build".to_owned()
    } else {
        format!("{}\\{}", name("COMPUTERNAME"), name("USERNAME"))
    };
    println!("cargo:rustc-env=BUILD_MACHINE={machine}");
}

fn windows_resources() {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/App.ico");
    res.set_manifest_file("assets/app.manifest");
    res.set("ProductName", "CarbonStrap");
    res.set("FileDescription", "CarbonStrap");
    res.set("CompanyName", "CarbonStrap");
    res.set("InternalName", "CarbonStrap.exe");
    res.set("OriginalFilename", "CarbonStrap.exe");
    res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
    res.set("FileVersion", "2.11.4");
    res.set_version_info(winresource::VersionInfo::FILEVERSION, (2 << 48) | (11 << 32) | (4 << 16));
    res.compile().expect("could not compile the Windows resources");
}
