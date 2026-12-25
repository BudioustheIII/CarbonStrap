#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Validation {
    Ok,
    IllegalCharacter,
    ReservedFileName,
}

const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
    "LPT6", "LPT7", "LPT8", "LPT9",
];

fn has_invalid_char(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\x1f'))
}

fn is_reserved_file(name: &str) -> bool {
    // everything up to the last dot
    let stem = name.rfind('.').map_or(name, |i| &name[..i]);
    RESERVED_NAMES.contains(&stem.to_uppercase().as_str())
}

pub fn is_file_name_valid(name: &str) -> Validation {
    if has_invalid_char(name) {
        Validation::IllegalCharacter
    } else if is_reserved_file(name) {
        Validation::ReservedFileName
    } else {
        Validation::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(is_file_name_valid("My theme"), Validation::Ok);
        assert_eq!(is_file_name_valid("a/b"), Validation::IllegalCharacter);
        assert_eq!(is_file_name_valid("con.txt"), Validation::ReservedFileName);
        assert_eq!(is_file_name_valid("tab\t"), Validation::IllegalCharacter);
    }
}
