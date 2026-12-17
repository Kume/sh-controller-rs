//! スナップショットに書くキーの名前。HID Usage ID（キーボードページ）から引く。

/// 修飾キーとキーの名前（例: `Ctrl+Shift+Z`）。表に無いキーは `0x89` のように 16 進で書く
pub fn key_label(modifier: u8, key: u8) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (bit, name) in [(0x01, "Ctrl"), (0x02, "Shift"), (0x04, "Alt"), (0x08, "GUI")] {
        if modifier & bit != 0 {
            parts.push(name.into());
        }
    }
    if modifier & 0xf0 != 0 {
        parts.push(format!("mod{:#04x}", modifier & 0xf0));
    }
    if key != 0 {
        parts.push(key_name(key));
    }
    if parts.is_empty() { "(none)".into() } else { parts.join("+") }
}

fn key_name(key: u8) -> String {
    match key {
        0x04..=0x1d => ((b'A' + key - 0x04) as char).to_string(),
        0x1e..=0x26 => ((b'1' + key - 0x1e) as char).to_string(),
        0x27 => "0".into(),
        0x3a..=0x45 => format!("F{}", key - 0x3a + 1),
        _ => match NAMES.iter().find(|(code, _)| *code == key) {
            Some((_, name)) => (*name).into(),
            None => format!("{key:#04x}"),
        },
    }
}

const NAMES: &[(u8, &str)] = &[
    (0x28, "Enter"),
    (0x29, "Escape"),
    (0x2a, "Backspace"),
    (0x2b, "Tab"),
    (0x2c, "Space"),
    (0x2d, "Minus"),
    (0x2e, "Equal"),
    (0x2f, "BracketLeft"),
    (0x30, "BracketRight"),
    (0x31, "Backslash"),
    (0x32, "NonUsHash"),
    (0x33, "Semicolon"),
    (0x34, "Quote"),
    (0x35, "Grave"),
    (0x36, "Comma"),
    (0x37, "Period"),
    (0x38, "Slash"),
    (0x39, "CapsLock"),
    (0x46, "PrintScreen"),
    (0x47, "ScrollLock"),
    (0x48, "Pause"),
    (0x49, "Insert"),
    (0x4a, "Home"),
    (0x4b, "PageUp"),
    (0x4c, "Delete"),
    (0x4d, "End"),
    (0x4e, "PageDown"),
    (0x4f, "ArrowRight"),
    (0x50, "ArrowLeft"),
    (0x51, "ArrowDown"),
    (0x52, "ArrowUp"),
    (0x87, "IntlRo"),
    (0x88, "KanaMode"),
    (0x89, "IntlYen"),
    (0x8a, "Convert"),
    (0x8b, "NonConvert"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(key_label(0x01, 0x1d), "Ctrl+Z");
        assert_eq!(key_label(0x02, 0x30), "Shift+BracketRight");
        assert_eq!(key_label(0, 0x27), "0");
        assert_eq!(key_label(0, 0x45), "F12");
        assert_eq!(key_label(0x08, 0), "GUI");
        assert_eq!(key_label(0, 0xe0), "0xe0");
    }
}
