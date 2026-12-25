use std::{fs::File, io::Read, path::Path};

use md5::{Digest, Md5};

use crate::error::Result;

pub fn stringify(hash: &[u8]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_bytes(data: &[u8]) -> String {
    stringify(&Md5::digest(data))
}

pub fn from_string(text: &str) -> String {
    from_bytes(text.as_bytes())
}

pub fn from_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(stringify(&hasher.finalize()));
        }
        hasher.update(&buffer[..n]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_hash() {
        assert_eq!(super::from_string("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }
}
