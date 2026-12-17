//! キー入力 1 つ分の値（修飾キー + HID キーコード）。
//!
//! C++ 版 (`SHConfig.h` の `KeyboardValue`) の移植。設定バイナリも HID のキーボードレポートも
//! この 2 バイトをそのまま使う。

use core::fmt;

/// 修飾キー 4 bit + HID キーコード 1 つ。
///
/// 修飾キーのビットは HID キーボードレポートの先頭バイトの下位 4 bit（左 Ctrl / Shift / Alt / GUI）と同じ並び。
///
/// Rust メモ: `#[derive(...)]` はよく使う trait の実装をコンパイラに自動生成させる指定。
/// - `Clone, Copy` … 代入や引数渡しで値ごとコピーされる型になる（C++ の小さな struct と同じ感覚）
/// - `PartialEq, Eq` … `==` で比較できる
/// - `Default` … `KeyboardValue::default()` で全部 0 の値を作れる
/// - `Debug` … `{:?}` で中身を表示できる（テストの失敗表示に使われる）
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct KeyboardValue {
    modifier: u8,
    key_code: u8,
}

impl KeyboardValue {
    pub const CTRL: u8 = 0x01;
    pub const SHIFT: u8 = 0x02;
    pub const ALT: u8 = 0x04;
    pub const GUI: u8 = 0x08;

    /// 何も押していない状態（キーを離すときに送る値）。
    pub const NONE: KeyboardValue = KeyboardValue { modifier: 0, key_code: 0 };

    pub const fn new(modifier: u8, key_code: u8) -> Self {
        Self { modifier, key_code }
    }

    pub const fn modifier(&self) -> u8 {
        self.modifier
    }

    pub const fn key_code(&self) -> u8 {
        self.key_code
    }

    /// 修飾キーかキーコードのどちらかが入っていれば true。C++ 版の `operator bool` に当たる。
    pub const fn is_some(&self) -> bool {
        self.modifier != 0 || self.key_code != 0
    }

    /// HID キーボードレポート（レポート ID 1 の後ろに続く 8 バイト）。
    ///
    /// `[修飾, 予約 0, キー1, キー2, ..., キー6]` のうちキーは 1 つだけ使う（C++ 版と同じ）。
    pub const fn hid_report(&self) -> [u8; 8] {
        [self.modifier, 0, self.key_code, 0, 0, 0, 0, 0]
    }
}

/// C++ 版の `WriteLabelToStream` と同じ表記（例: `[Ctrl/Shift]4`、修飾なしなら `4`）。
///
/// Rust メモ: `fmt::Display` を実装すると `write!(f, "{}", value)` や `format!` で文字列にできる。
/// C++ の `operator<<` のオーバーロードに近い。
impl fmt::Display for KeyboardValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifier != 0 {
            f.write_str("[")?;
            let mut first = true;
            for (bit, name) in [(Self::CTRL, "Ctrl"), (Self::SHIFT, "Shift"), (Self::ALT, "Alt"), (Self::GUI, "Gui")] {
                if self.modifier & bit != 0 {
                    if !first {
                        f.write_str("/")?;
                    }
                    f.write_str(name)?;
                    first = false;
                }
            }
            f.write_str("]")?;
        }
        write!(f, "{}", self.key_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_matches_cpp() {
        assert_eq!(KeyboardValue::new(0, 4).to_string(), "4");
        assert_eq!(KeyboardValue::new(0x03, 4).to_string(), "[Ctrl/Shift]4");
        assert_eq!(KeyboardValue::new(0x0c, 0).to_string(), "[Alt/Gui]0");
    }

    #[test]
    fn is_some() {
        assert!(!KeyboardValue::NONE.is_some());
        assert!(KeyboardValue::new(0x01, 0).is_some());
        assert!(KeyboardValue::new(0, 0x04).is_some());
    }

    #[test]
    fn report() {
        assert_eq!(KeyboardValue::new(0x02, 0x04).hid_report(), [0x02, 0, 0x04, 0, 0, 0, 0, 0]);
    }
}
