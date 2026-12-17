//! 設定バイナリ（format version 1）の解釈。
//!
//! sh-config（Web アプリ）が作って書き込むバイナリを読む。形式は sh-config の
//! `devdocs/ConfigDataStructure.md` と `src/models/SHConfigEncoder.ts`、
//! C++ 版ファームウェアの `src/lib/SHConfig.cpp` に合わせている。**形式は変えない**（既存の sh-config との互換のため）。
//!
//! C++ 版は「ボタンの種類 + 別配列への番号」で設定を持っていたが、Rust 版はデータを持つ enum
//! （[`ButtonAction`] / [`StickAction`]）にまとめている。表せる内容は同じ。
//!
//! C++ 版との違い（どれも sh-config が正しく作ったデータでは結果が変わらない）:
//! - 知らないブロック種別やデータの途中切れは、C++ 版では無視されて読み進められていたが、エラーにする
//! - ジェスチャーのボタンで「どの軸が有効か」を C++ 版はヘッダーの下位 4 bit（= 種別そのもの）から読んでいた。
//!   仕様書とエンコーダーどおり上位 4 bit (bit4〜6) から読む。ジェスチャーは C++ 版でも未実装の機能

use core::fmt;

use heapless::Vec;

use crate::keyboard::KeyboardValue;

/// 対応している設定の形式のバージョン。
pub const FORMAT_VERSION: u16 = 1;
/// 設定バイナリの最大サイズ（sh-config から受け付ける上限。C++ 版と同じ）。
pub const MAX_CONFIG_SIZE: usize = 512;
/// キーパッドのボタン数の最大（Joy-Con の 11）。
pub const MAX_BUTTONS: usize = 11;
/// キーパッドのスティック数の最大。
pub const MAX_STICKS: usize = 1;
/// 組み合わせボタンの最大数。
pub const MAX_COMBINATION_BUTTONS: usize = 3;
/// 組み合わせの最大数（2^3）。
pub const MAX_COMBINATIONS: usize = 1 << MAX_COMBINATION_BUTTONS;

/// キーパッド（機種）の ID。sh-config の `keypads.ts` の `id` と同じ値。**値は変えない。**
///
/// Rust メモ: `#[repr(u16)]` を付けると、各値が指定した整数として表現される（C++ の `enum class : uint16_t` と同じ）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u16)]
pub enum KeypadId {
    ShControllerNrf52 = 0x0001,
    /// v2 右手用（nRF52 / RP2040 共通）
    ShControllerNrf52XiaoR = 0x0003,
    /// v2 左手用（nRF52 / RP2040 共通）
    ShControllerNrf52XiaoL = 0x0004,
    /// v2 ジャイロ付き 右手用
    ShControllerNrf52XiaoSenseR = 0x0005,
    /// v2 ジャイロ付き 左手用
    ShControllerNrf52XiaoSenseL = 0x0006,
    JoyConL = 0x0081,
    JoyConR = 0x0082,
}

impl KeypadId {
    pub const fn from_u16(value: u16) -> Option<Self> {
        Some(match value {
            0x0001 => Self::ShControllerNrf52,
            0x0003 => Self::ShControllerNrf52XiaoR,
            0x0004 => Self::ShControllerNrf52XiaoL,
            0x0005 => Self::ShControllerNrf52XiaoSenseR,
            0x0006 => Self::ShControllerNrf52XiaoSenseL,
            0x0081 => Self::JoyConL,
            0x0082 => Self::JoyConR,
            _ => return None,
        })
    }

    pub const fn button_count(self) -> u8 {
        match self {
            Self::JoyConL | Self::JoyConR => 11,
            _ => 10,
        }
    }

    pub const fn stick_count(self) -> u8 {
        1
    }
}

/// 設定を読めなかった理由。
///
/// [`ConfigError::code`] の値は C++ 版の `SHConfig::Error` と同じ番号で、
/// HID の SaveSettingsReply のエラーコードとして sh-config に返す。5 以降は Rust 版で足したもの。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConfigError {
    UnknownVersion,
    UnknownKeypadId,
    InvalidButtonBlock,
    InvalidStickBlock,
    /// データが途中で終わっている
    Truncated,
}

impl ConfigError {
    pub const fn code(self) -> u8 {
        match self {
            Self::UnknownVersion => 2,
            Self::UnknownKeypadId => 3,
            Self::InvalidButtonBlock => 4,
            Self::InvalidStickBlock => 5,
            Self::Truncated => 6,
        }
    }
}

/// 正方向・負方向それぞれのキー（回転の時計回り / 反時計回りなど）。
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct PositiveAndNegative {
    pub positive: KeyboardValue,
    pub negative: KeyboardValue,
}

/// x / y / z の 3 軸ぶんの値。
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Axes<T> {
    pub x: T,
    pub y: T,
    pub z: T,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GestureButtonConfig {
    pub rotate: Axes<PositiveAndNegative>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RotateButtonConfig {
    pub locks_axis: bool,
    /// 1 回転を何分割するか（0 ならその軸は使わない）
    pub split_size: Axes<u8>,
    pub rotate: Axes<PositiveAndNegative>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RotateStickConfig {
    /// 1 回転を何分割するか。バイナリでは 1/4 の値で入っている（C++ 版と同じく 4 倍して持つ）
    pub split_size: u8,
    /// positive = 時計回り、negative = 反時計回り
    pub key: PositiveAndNegative,
}

/// ボタン 1 つに割り当てた動作。
///
/// Rust メモ: Rust の enum は値ごとに違う型のデータを持てる（C++ の `enum` + `union` をまとめたもの。
/// TypeScript の判別可能な union 型 `{type: 'key', key} | {type: 'rotate', ...}` に近い）。
/// `match` で取り出すとき、全部の種類を書かないとコンパイルエラーになる。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonAction {
    #[default]
    Empty,
    Key(KeyboardValue),
    Gesture(GestureButtonConfig),
    Rotate(RotateButtonConfig),
}

/// スティック 1 本に割り当てた動作。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StickAction {
    #[default]
    Empty,
    Rotate(RotateStickConfig),
    /// 上・右・下・左
    FourButton([KeyboardValue; 4]),
    /// 上・右上・右・右下・下・左下・左・左上
    EightButton([KeyboardValue; 8]),
}

/// 組み合わせボタンの押し方 1 通りぶんの設定。
///
/// Rust メモ: `Option<T>` は「値があるかもしれない」型（`Some(値)` か `None`）。C++ 版の null ポインタに当たる。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CombinationConfig {
    /// 通常ボタン（組み合わせボタン以外）の並び順で入っている
    buttons: Option<[ButtonAction; MAX_BUTTONS]>,
    sticks: Option<[StickAction; MAX_STICKS]>,
}

/// 設定全体。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Config {
    keypad_id: KeypadId,
    stick_count: u8,
    combination_buttons: Vec<u8, MAX_COMBINATION_BUTTONS>,
    standard_buttons: Vec<u8, MAX_BUTTONS>,
    combinations: Vec<CombinationConfig, MAX_COMBINATIONS>,
    needs_sensor_input: bool,
}

/// バイト列を先頭から順に読む。足りなければ `Truncated` を返す。
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, ConfigError> {
        // Rust メモ: `.get(i)` は範囲外なら None を返す。`.ok_or(e)` で None をエラーに変え、
        // 末尾の `?` で「エラーならこの関数からそのエラーを返す」。C++ の例外を値で表すイメージ。
        let value = *self.data.get(self.pos).ok_or(ConfigError::Truncated)?;
        self.pos += 1;
        Ok(value)
    }

    fn u16_le(&mut self) -> Result<u16, ConfigError> {
        let low = self.u8()?;
        let high = self.u8()?;
        Ok(u16::from_le_bytes([low, high]))
    }

    /// 修飾キー 1 バイト（下位 4 bit = 正、上位 4 bit = 負）+ 正のキー + 負のキー
    fn positive_and_negative(&mut self) -> Result<PositiveAndNegative, ConfigError> {
        let modifier = self.u8()?;
        let positive = self.u8()?;
        let negative = self.u8()?;
        Ok(PositiveAndNegative {
            positive: KeyboardValue::new(modifier & 0x0f, positive),
            negative: KeyboardValue::new(modifier >> 4, negative),
        })
    }

    fn positive_and_negative_if(&mut self, active: bool) -> Result<PositiveAndNegative, ConfigError> {
        if active { self.positive_and_negative() } else { Ok(PositiveAndNegative::default()) }
    }

    /// 修飾キーが 2 つずつ詰まったバイト列 + キーコード列（4 方向 / 8 方向スティック用）
    fn key_list<const N: usize>(&mut self) -> Result<[KeyboardValue; N], ConfigError> {
        // Rust メモ: `const N: usize` は値をとるジェネリクス（C++ の `template <size_t N>` と同じ）。
        let mut modifiers = [0u8; N];
        for i in 0..N / 2 {
            let byte = self.u8()?;
            modifiers[i * 2] = byte & 0x0f;
            modifiers[i * 2 + 1] = byte >> 4;
        }
        let mut keys = [KeyboardValue::NONE; N];
        for (i, key) in keys.iter_mut().enumerate() {
            *key = KeyboardValue::new(modifiers[i], self.u8()?);
        }
        Ok(keys)
    }
}

impl Config {
    /// 設定バイナリを読む。`allowed` に無いキーパッド ID の設定は受け付けない（ボードごとに渡す）。
    ///
    /// `data` は設定バイナリの先頭から。後ろに余分なデータがあってもよい（フラッシュから読む場合など）。
    pub fn parse(data: &[u8], allowed: &[KeypadId]) -> Result<Self, ConfigError> {
        let mut reader = Reader { data, pos: 0 };

        if reader.u16_le()? != FORMAT_VERSION {
            return Err(ConfigError::UnknownVersion);
        }

        let raw_keypad_id = reader.u16_le()?;
        let keypad_id = KeypadId::from_u16(raw_keypad_id)
            .filter(|id| allowed.contains(id))
            .ok_or(ConfigError::UnknownKeypadId)?;
        let button_count = keypad_id.button_count();
        let stick_count = keypad_id.stick_count();

        // 組み合わせボタン: 3 バイト。ボタン数以上の値（未使用は 0xff）が来たらそこで終わり（C++ 版と同じ）
        let mut combination_buttons: Vec<u8, MAX_COMBINATION_BUTTONS> = Vec::new();
        let mut is_combination: u32 = 0;
        let raw_combination = [reader.u8()?, reader.u8()?, reader.u8()?];
        for number in raw_combination {
            if number >= button_count {
                break;
            }
            is_combination |= 1 << number;
            // 容量 3 に対して最大 3 回しか push しないので失敗しない
            let _ = combination_buttons.push(number);
        }
        let mut standard_buttons: Vec<u8, MAX_BUTTONS> = Vec::new();
        for number in 0..button_count {
            if is_combination & (1 << number) == 0 {
                let _ = standard_buttons.push(number);
            }
        }

        let mut needs_sensor_input = false;
        let mut combinations: Vec<CombinationConfig, MAX_COMBINATIONS> = Vec::new();
        for _ in 0..(1usize << combination_buttons.len()) {
            let header = reader.u8()?;
            let mut combination = CombinationConfig::default();

            if header & 0x01 != 0 {
                let mut buttons = [ButtonAction::Empty; MAX_BUTTONS];
                let mut index = 0;
                while index < standard_buttons.len() {
                    let block = reader.u8()?;
                    let modifier_or_flags = block >> 4;
                    match block & 0x0f {
                        // 空: 上位 4 bit の数だけ「さらに」飛ばす（0 なら自分 1 つだけ）
                        0 => index += modifier_or_flags as usize,
                        1 => buttons[index] = ButtonAction::Key(KeyboardValue::new(modifier_or_flags, reader.u8()?)),
                        2 => {
                            needs_sensor_input = true;
                            let rotate = Axes {
                                x: reader.positive_and_negative_if(modifier_or_flags & 0x01 != 0)?,
                                y: reader.positive_and_negative_if(modifier_or_flags & 0x02 != 0)?,
                                z: reader.positive_and_negative_if(modifier_or_flags & 0x04 != 0)?,
                            };
                            buttons[index] = ButtonAction::Gesture(GestureButtonConfig { rotate });
                        }
                        3 => {
                            needs_sensor_input = true;
                            let split_size = Axes { x: reader.u8()?, y: reader.u8()?, z: reader.u8()? };
                            let rotate = Axes {
                                x: reader.positive_and_negative_if(split_size.x > 0)?,
                                y: reader.positive_and_negative_if(split_size.y > 0)?,
                                z: reader.positive_and_negative_if(split_size.z > 0)?,
                            };
                            buttons[index] = ButtonAction::Rotate(RotateButtonConfig {
                                locks_axis: modifier_or_flags & 0x01 != 0,
                                split_size,
                                rotate,
                            });
                        }
                        _ => return Err(ConfigError::InvalidButtonBlock),
                    }
                    index += 1;
                }
                combination.buttons = Some(buttons);
            }

            if header & 0x02 != 0 {
                let mut sticks = [StickAction::Empty; MAX_STICKS];
                for stick in sticks.iter_mut().take(stick_count as usize) {
                    let block = reader.u8()?;
                    *stick = match block & 0x0f {
                        0 => StickAction::Empty,
                        1 => StickAction::Rotate(RotateStickConfig {
                            split_size: (block >> 4) << 2,
                            key: reader.positive_and_negative()?,
                        }),
                        2 => StickAction::FourButton(reader.key_list::<4>()?),
                        3 => StickAction::EightButton(reader.key_list::<8>()?),
                        _ => return Err(ConfigError::InvalidStickBlock),
                    };
                }
                combination.sticks = Some(sticks);
            }

            // 容量 8 に対して最大 8 回（組み合わせボタン 3 個のとき）なので失敗しない
            let _ = combinations.push(combination);
        }

        Ok(Self { keypad_id, stick_count, combination_buttons, standard_buttons, combinations, needs_sensor_input })
    }

    /// 設定が保存されていないときの既定値（C++ 版と同じ: 組み合わせなし、ボタン 0/1/2 に a/b/c）。
    pub fn default_for(keypad_id: KeypadId) -> Self {
        let mut buttons = [ButtonAction::Empty; MAX_BUTTONS];
        buttons[0] = ButtonAction::Key(KeyboardValue::new(0, 0x04)); // a
        buttons[1] = ButtonAction::Key(KeyboardValue::new(0, 0x05)); // b
        buttons[2] = ButtonAction::Key(KeyboardValue::new(0, 0x06)); // c
        let mut combinations = Vec::new();
        let _ = combinations.push(CombinationConfig { buttons: Some(buttons), sticks: None });
        Self {
            keypad_id,
            stick_count: 1,
            combination_buttons: Vec::new(),
            // C++ 版の既定値は通常ボタンを 0/1/2 の 3 つだけにしている（他のボタンは反応しない）
            standard_buttons: Vec::from_slice(&[0, 1, 2]).unwrap_or_default(),
            combinations,
            needs_sensor_input: false,
        }
    }

    pub fn keypad_id(&self) -> KeypadId {
        self.keypad_id
    }

    pub fn stick_count(&self) -> u8 {
        self.stick_count
    }

    /// 組み合わせボタンのボタン番号。並び順がそのまま組み合わせ番号のビット位置になる。
    pub fn combination_buttons(&self) -> &[u8] {
        &self.combination_buttons
    }

    /// 通常ボタン（組み合わせボタン以外）のボタン番号。並び順が [`Config::button`] の `index`。
    pub fn standard_buttons(&self) -> &[u8] {
        &self.standard_buttons
    }

    /// ジャイロ（モーション）を使う設定が含まれているか。
    pub fn needs_sensor_input(&self) -> bool {
        self.needs_sensor_input
    }

    /// 組み合わせ番号 `combination`（組み合わせボタン i が押されていれば bit i が 1）のときの、
    /// `index` 番目の通常ボタンの動作。
    pub fn button(&self, combination: u8, index: usize) -> ButtonAction {
        self.combinations
            .get(combination as usize)
            .and_then(|c| c.buttons)
            .and_then(|b| b.get(index).copied())
            .unwrap_or_default()
    }

    /// 組み合わせ番号 `combination` のときの、`index` 番目のスティックの動作。
    pub fn stick(&self, combination: u8, index: usize) -> StickAction {
        self.combinations
            .get(combination as usize)
            .and_then(|c| c.sticks)
            .and_then(|s| s.get(index).copied())
            .unwrap_or_default()
    }

    /// スティックの角度の補正（1 周 = 1.0）。基板の向きが機種で違うため（C++ 版と同じ値）。
    pub fn stick_rotate_offset(&self, _stick_index: usize) -> f32 {
        match self.keypad_id {
            KeypadId::ShControllerNrf52XiaoL | KeypadId::ShControllerNrf52XiaoSenseL => 0.45,
            KeypadId::ShControllerNrf52XiaoR | KeypadId::ShControllerNrf52XiaoSenseR => 0.82,
            _ => 0.0,
        }
    }
}

/// 設定の中身を人が読める形にする。C++ 版の `SHConfig::ToString` と同じ出力（ShowSettings 用）。
/// 改行は `\r\n`。C++ 版との一致はテスト（`tests/cpp_oracle.rs`）で確かめている。
impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Combination Buttons:")?;
        if self.combination_buttons.is_empty() {
            f.write_str(" None\r\n\r\n")?;
        } else {
            f.write_str("\r\n")?;
            for number in &self.combination_buttons {
                write!(f, "  {}\r\n", number)?;
            }
            f.write_str("\r\n")?;
        }

        for (combination_index, combination) in self.combinations.iter().enumerate() {
            write!(f, "Combination {:03b}:\r\n", combination_index)?;

            f.write_str("  Buttons:")?;
            match &combination.buttons {
                None => f.write_str(" Empty\r\n")?,
                Some(buttons) => {
                    f.write_str("\r\n")?;
                    for (i, number) in self.standard_buttons.iter().enumerate() {
                        write!(f, "    {} : ", number)?;
                        write_button(f, &buttons[i])?;
                    }
                }
            }

            f.write_str("  Sticks:")?;
            match &combination.sticks {
                None => f.write_str(" Empty\r\n")?,
                Some(sticks) => {
                    f.write_str("\r\n")?;
                    for (i, stick) in sticks.iter().take(self.stick_count as usize).enumerate() {
                        write!(f, "    {} : ", i)?;
                        write_stick(f, stick)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn write_axis_keys(f: &mut fmt::Formatter<'_>, axis: &str, keys: &PositiveAndNegative) -> fmt::Result {
    write!(f, "      {}+ : {}\r\n", axis, keys.positive)?;
    write!(f, "      {}- : {}\r\n", axis, keys.negative)
}

fn write_button(f: &mut fmt::Formatter<'_>, button: &ButtonAction) -> fmt::Result {
    match button {
        ButtonAction::Empty => f.write_str("Empty\r\n"),
        ButtonAction::Key(key) => write!(f, "Standard {}\r\n", key),
        ButtonAction::Gesture(gesture) => {
            f.write_str("Gesture \r\n")?;
            write_axis_keys(f, "x", &gesture.rotate.x)?;
            write_axis_keys(f, "y", &gesture.rotate.y)?;
            write_axis_keys(f, "z", &gesture.rotate.z)
        }
        ButtonAction::Rotate(rotate) => {
            // C++ 版の出力に閉じ括弧が無いのもそのまま再現している
            write!(f, "Rotation [lock:{}\r\n", if rotate.locks_axis { "enable" } else { "disable" })?;
            write!(f, "      x : split-{}\r\n", rotate.split_size.x)?;
            write_axis_keys(f, "x", &rotate.rotate.x)?;
            write!(f, "      y : split-{}\r\n", rotate.split_size.y)?;
            write_axis_keys(f, "y", &rotate.rotate.y)?;
            write!(f, "      z : split-{}\r\n", rotate.split_size.z)?;
            write_axis_keys(f, "z", &rotate.rotate.z)
        }
    }
}

fn write_stick(f: &mut fmt::Formatter<'_>, stick: &StickAction) -> fmt::Result {
    match stick {
        StickAction::Empty => f.write_str("Empty\r\n"),
        StickAction::FourButton(keys) => {
            f.write_str("4Button\r\n")?;
            for (label, key) in ["Up   ", "Right", "Down ", "Left "].iter().zip(keys) {
                write!(f, "      {} : {}\r\n", label, key)?;
            }
            Ok(())
        }
        StickAction::EightButton(keys) => {
            f.write_str("8Button\r\n")?;
            let labels =
                ["Up        ", "Up-Right  ", "Right     ", "Down-Right", "Down      ", "Down-Left ", "Left      ", "Up-Left   "];
            for (label, key) in labels.iter().zip(keys) {
                write!(f, "      {} : {}\r\n", label, key)?;
            }
            Ok(())
        }
        StickAction::Rotate(rotate) => {
            write!(f, "Rotate [split={}]\r\n", rotate.split_size)?;
            write!(f, "      + : {}\r\n", rotate.key.positive)?;
            write!(f, "      - : {}\r\n", rotate.key.negative)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RP2040: &[KeypadId] = &[KeypadId::ShControllerNrf52XiaoR, KeypadId::ShControllerNrf52XiaoL];

    /// sh-config の `KeyConfigHidService.ts` にある `sampleConfigData`
    const SAMPLE: &[u8] = &[
        1, 0, 4, 0, 0, 1, 2, 3, 1, 8, 1, 7, 1, 10, 1, 9, 1, 12, 1, 11, 1, 13, 33, 0, 30, 31, 0, 0, 0, 0, 0, 0, 0,
    ];

    #[test]
    fn parses_sample() {
        let config = Config::parse(SAMPLE, RP2040).unwrap();
        assert_eq!(config.keypad_id(), KeypadId::ShControllerNrf52XiaoL);
        assert_eq!(config.combination_buttons(), &[0, 1, 2]);
        assert_eq!(config.standard_buttons(), &[3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(config.button(0, 0), ButtonAction::Key(KeyboardValue::new(0, 8)));
        assert_eq!(config.button(0, 6), ButtonAction::Key(KeyboardValue::new(0, 13)));
        // スティック: 0x21 = 回転、分割数 2 (バイナリ上は 1/4 の値) → 8
        assert_eq!(
            config.stick(0, 0),
            StickAction::Rotate(RotateStickConfig {
                split_size: 8,
                key: PositiveAndNegative { positive: KeyboardValue::new(0, 30), negative: KeyboardValue::new(0, 31) },
            })
        );
        // 組み合わせ 1〜7 は設定なし
        assert_eq!(config.button(1, 0), ButtonAction::Empty);
        assert_eq!(config.stick(7, 0), StickAction::Empty);
    }

    #[test]
    fn rejects_other_keypad() {
        let mut data = SAMPLE.to_vec();
        data[2] = 0x06; // ジャイロ付き左手用は RP2040 では受け付けない
        assert_eq!(Config::parse(&data, RP2040), Err(ConfigError::UnknownKeypadId));
        assert!(Config::parse(&data, &[KeypadId::ShControllerNrf52XiaoSenseL]).is_ok());
    }

    #[test]
    fn rejects_unknown_version_and_truncated() {
        assert_eq!(Config::parse(&[2, 0, 4, 0], RP2040), Err(ConfigError::UnknownVersion));
        assert_eq!(Config::parse(&SAMPLE[..20], RP2040), Err(ConfigError::Truncated));
        assert_eq!(Config::parse(&[], RP2040), Err(ConfigError::Truncated));
    }

    #[test]
    fn rejects_unknown_block() {
        // 組み合わせなし、ボタン設定あり、最初のブロックが種別 4（未定義）
        let data = [1, 0, 4, 0, 0xff, 0xff, 0xff, 0x01, 0x04];
        assert_eq!(Config::parse(&data, RP2040), Err(ConfigError::InvalidButtonBlock));
        let data = [1, 0, 4, 0, 0xff, 0xff, 0xff, 0x02, 0x05];
        assert_eq!(Config::parse(&data, RP2040), Err(ConfigError::InvalidStickBlock));
    }

    #[test]
    fn gesture_axis_flags_follow_spec() {
        // ジェスチャー: y 軸だけ有効 (0x20 | 2)、続いて y のキー 3 バイト、残り 9 ボタンは空
        let data = [1, 0, 6, 0, 0xff, 0xff, 0xff, 0x01, 0x22, 0x01, 0x04, 0x05, 0x80];
        let config = Config::parse(&data, &[KeypadId::ShControllerNrf52XiaoSenseL]).unwrap();
        let ButtonAction::Gesture(gesture) = config.button(0, 0) else { panic!("not gesture") };
        assert_eq!(gesture.rotate.x, PositiveAndNegative::default());
        assert_eq!(gesture.rotate.y.positive, KeyboardValue::new(1, 4));
        assert_eq!(gesture.rotate.y.negative, KeyboardValue::new(0, 5));
        assert!(config.needs_sensor_input());
    }

    #[test]
    fn default_config() {
        let config = Config::default_for(KeypadId::ShControllerNrf52XiaoL);
        assert_eq!(config.standard_buttons(), &[0, 1, 2]);
        assert_eq!(config.button(0, 2), ButtonAction::Key(KeyboardValue::new(0, 6)));
        assert_eq!(config.stick(0, 0), StickAction::Empty);
    }

    #[test]
    fn error_codes_match_cpp() {
        assert_eq!(ConfigError::UnknownVersion.code(), 2);
        assert_eq!(ConfigError::UnknownKeypadId.code(), 3);
        assert_eq!(ConfigError::InvalidButtonBlock.code(), 4);
    }
}
