//! 設定の中身を、C++ 版の `SHConfig::ToString` と同じ形式の文字列にする。
//!
//! USB 版（RP2040）の ShowSettings 要求への応答に使う。sh-config は受け取った文字列をそのまま
//! 開発者コンソールに出すだけなので、形式は C++ 版に合わせておく（改行は `\r\n`）。
//! C++ 版と一致することは `tests/cpp_oracle.rs` で確かめている。
//!
//! C++ 版との違い: C++ 版は「ボタン（スティック）の設定ブロックがあるか」を覚えていて、無ければ ` Empty`
//! と 1 行で出していた。Rust 版の [`Config`] はその区別を持たないので、全部空なら ` Empty` と出す。
//! sh-config は空の組み合わせにブロックを書かないので、sh-config が書いた設定では結果は同じになる。
//!
//! 使い方: `write!(out, "{}", ConfigDump(&config))`
//!
//! Rust メモ: `ConfigDump(&config)` のように 1 つの値を包むだけの構造体（タプル構造体）を作り、
//! それに `Display` を実装すると、同じ型に別の表示方法を足せる（newtype パターン）。

use core::fmt;

use crate::config::{ButtonConfig, Config, KeyboardValue, PositiveAndNegative, StickConfig};

pub struct ConfigDump<'a>(pub &'a Config);

/// C++ 版の `KeyboardValue::WriteLabelToStream` と同じ表記（例: `[Ctrl/Shift]4`、修飾なしなら `4`）
struct KeyLabel(KeyboardValue);

impl fmt::Display for KeyLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let KeyboardValue { modifier, key_code } = self.0;
        if modifier != 0 {
            f.write_str("[")?;
            let mut first = true;
            for (bit, name) in [(0x01, "Ctrl"), (0x02, "Shift"), (0x04, "Alt"), (0x08, "Gui")] {
                if modifier & bit != 0 {
                    if !first {
                        f.write_str("/")?;
                    }
                    f.write_str(name)?;
                    first = false;
                }
            }
            f.write_str("]")?;
        }
        write!(f, "{}", key_code)
    }
}

impl fmt::Display for ConfigDump<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let config = self.0;
        f.write_str("Combination Buttons:")?;
        if config.combination_buttons().is_empty() {
            f.write_str(" None\r\n\r\n")?;
        } else {
            f.write_str("\r\n")?;
            for number in config.combination_buttons() {
                write!(f, "  {}\r\n", number)?;
            }
            f.write_str("\r\n")?;
        }

        let combination_count = 1usize << config.combination_buttons().len();
        for index in 0..combination_count {
            let Some(combination) = config.combination(index) else { break };
            write!(f, "Combination {:03b}:\r\n", index)?;

            let standard = config.standard_buttons();
            let buttons = &combination.buttons[..standard.len()];
            f.write_str("  Buttons:")?;
            if buttons.iter().all(|b| *b == ButtonConfig::Empty) {
                f.write_str(" Empty\r\n")?;
            } else {
                f.write_str("\r\n")?;
                for (number, button) in standard.iter().zip(buttons) {
                    write!(f, "    {} : ", number)?;
                    write_button(f, button)?;
                }
            }

            let sticks = &combination.sticks[..config.stick_count()];
            f.write_str("  Sticks:")?;
            if sticks.iter().all(|s| *s == StickConfig::Empty) {
                f.write_str(" Empty\r\n")?;
            } else {
                f.write_str("\r\n")?;
                for (i, stick) in sticks.iter().enumerate() {
                    write!(f, "    {} : ", i)?;
                    write_stick(f, stick)?;
                }
            }
        }
        Ok(())
    }
}

fn write_axis_keys(f: &mut fmt::Formatter<'_>, axis: &str, keys: &PositiveAndNegative) -> fmt::Result {
    write!(f, "      {}+ : {}\r\n", axis, KeyLabel(keys.positive))?;
    write!(f, "      {}- : {}\r\n", axis, KeyLabel(keys.negative))
}

const AXES: [&str; 3] = ["x", "y", "z"];

fn write_button(f: &mut fmt::Formatter<'_>, button: &ButtonConfig) -> fmt::Result {
    match button {
        ButtonConfig::Empty => f.write_str("Empty\r\n"),
        ButtonConfig::Standard(key) => write!(f, "Standard {}\r\n", KeyLabel(*key)),
        ButtonConfig::Gesture(gesture) => {
            f.write_str("Gesture \r\n")?;
            for (axis, keys) in AXES.iter().zip(&gesture.rotate) {
                write_axis_keys(f, axis, keys)?;
            }
            Ok(())
        }
        ButtonConfig::Rotation(rotation) => {
            // C++ 版の出力に閉じ括弧が無いのもそのまま再現している
            write!(f, "Rotation [lock:{}\r\n", if rotation.locks_axis { "enable" } else { "disable" })?;
            for ((axis, split), keys) in AXES.iter().zip(rotation.split_size).zip(&rotation.rotate) {
                write!(f, "      {} : split-{}\r\n", axis, split)?;
                write_axis_keys(f, axis, keys)?;
            }
            Ok(())
        }
    }
}

fn write_stick(f: &mut fmt::Formatter<'_>, stick: &StickConfig) -> fmt::Result {
    match stick {
        StickConfig::Empty => f.write_str("Empty\r\n"),
        StickConfig::FourButton(keys) => {
            f.write_str("4Button\r\n")?;
            for (label, key) in ["Up   ", "Right", "Down ", "Left "].iter().zip(keys) {
                write!(f, "      {} : {}\r\n", label, KeyLabel(*key))?;
            }
            Ok(())
        }
        StickConfig::EightButton(keys) => {
            f.write_str("8Button\r\n")?;
            let labels =
                ["Up        ", "Up-Right  ", "Right     ", "Down-Right", "Down      ", "Down-Left ", "Left      ", "Up-Left   "];
            for (label, key) in labels.iter().zip(keys) {
                write!(f, "      {} : {}\r\n", label, KeyLabel(*key))?;
            }
            Ok(())
        }
        StickConfig::Rotate { split_size, key } => {
            write!(f, "Rotate [split={}]\r\n", split_size)?;
            write!(f, "      + : {}\r\n", KeyLabel(key.positive))?;
            write!(f, "      - : {}\r\n", KeyLabel(key.negative))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_label_matches_cpp() {
        assert_eq!(KeyLabel(KeyboardValue::new(0, 4)).to_string(), "4");
        assert_eq!(KeyLabel(KeyboardValue::new(0x03, 4)).to_string(), "[Ctrl/Shift]4");
        assert_eq!(KeyLabel(KeyboardValue::new(0x0c, 0)).to_string(), "[Alt/Gui]0");
    }
}
