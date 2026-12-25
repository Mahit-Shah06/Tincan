pub const LARGEST_STICKER: u64 = 1024 * 1024;
const BEFORE: &str = "Sticker ";
const ENDINGS: [&str; 2] = [".png", ".gif"];

pub fn sticker_name(number: u64, ending: &str) -> String {
    format!("{BEFORE}{number:016x}.{ending}")
}

pub fn is_sticker(name: &str) -> bool {
    let number = name.strip_prefix(BEFORE).and_then(|name| ENDINGS.iter().find_map(|ending| name.strip_suffix(ending)));
    number.is_some_and(|number| number.len() == 16 && number.bytes().all(|byte| byte.is_ascii_hexdigit()))
}
