use serde::{Deserialize, Serialize};
#[derive(Debug, Copy, Clone, Deserialize, Serialize, PartialEq, Eq, Ord, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Pico,
    Esp,
    Arduino,
    Platformio,
    Dfu,
}
use Provider::*;

pub const PROVIDERS: [(Provider, &str, &str); 5] = [
    (
        Pico,
        "Pico / Pico 2",
        "Connect in BOOTSEL mode, then refresh.",
    ),
    (
        Esp,
        "ESP32 family",
        "Choose an ESP firmware ELF and a USB serial port.",
    ),
    (
        Arduino,
        "Arduino",
        "Choose a sketch, serial port and installed board profile.",
    ),
    (
        Platformio,
        "PlatformIO",
        "Select an environment from platformio.ini and a serial port.",
    ),
    (
        Dfu,
        "USB DFU",
        "Enter DFU mode and specify the alternate setting for your .dfu image.",
    ),
];
pub fn environments(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|s| s.trim().strip_prefix("[env:")?.split_once(']').map(|p| p.0))
        .filter(|name| valid_id(name))
        .map(String::from)
        .collect()
}
pub fn safe_component(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && !name.contains(':')
        && !name.chars().any(char::is_control)
}
impl Provider {
    pub fn default_tool(self) -> &'static str {
        match self {
            Pico => "picotool",
            Esp => "espflash",
            Arduino => "arduino-cli",
            Platformio => "platformio",
            Dfu => "dfu-util",
        }
    }
    pub fn accepts(self, name: &str) -> bool {
        let Some((_, ext)) = name.rsplit_once('.') else {
            return false;
        };
        matches!(
            (self, ext.to_ascii_lowercase().as_str()),
            (Pico, "elf" | "uf2") | (Esp, "elf") | (Arduino, "ino") | (Dfu, "dfu")
        )
    }
}
pub fn valid_id(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PicoSettings {
    pub update: bool,
    pub verify: bool,
    pub execute: bool,
    pub elf: bool,
}
