//! キー設定データ（sh-config が書き込むバイナリ）の解析。
//!
//! 形式は sh-config の `devdocs/ConfigDataStructure.md` のとおり。
//! C++ 版（sh-controller-xiao の `SHConfig.cpp`）からの移植だが、次の点を変えている。
//!
//! - ヒープを使わない（固定長の配列に展開する）
//! - データ長を確認しながら読む。足りなければ `Truncated` エラーにする（C++ 版は範囲外を読んでいた）
//! - ジェスチャーの有効軸を仕様どおり header の bit4〜6 から読む
//!   （C++ 版は bit0〜2 を見ていたため、種別の値と混ざってデータがずれていた）
//! - 未知のスティック種別をエラーにする（C++ 版は読み飛ばさずにずれていた）

use heapless::Vec;

/// 設定データの最大長。保存領域・BLE の書き込みともにこの長さまで
pub const MAX_CONFIG_SIZE: usize = 512;
/// 対応するボタン数の上限（JoyCon の 11 を含めて余裕を持たせる）
pub const MAX_BUTTONS: usize = 16;
/// 対応するスティック数の上限
pub const MAX_STICKS: usize = 2;
/// 組み合わせボタンの最大数（形式上 3 つ固定）
pub const MAX_COMBINATION_BUTTONS: usize = 3;
const MAX_COMBINATIONS: usize = 1 << MAX_COMBINATION_BUTTONS;

const FORMAT_VERSION: u16 = 1;

/// 機種 ID。sh-config の `keypads.ts` の `id` と一致させる
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[repr(u16)]
pub enum KeypadId {
    ShControllerNrf52 = 0x0001,
    ShControllerNrf52XiaoR = 0x0003,
    ShControllerNrf52XiaoL = 0x0004,
    ShControllerNrf52XiaoSenseR = 0x0005,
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

    /// スティックの角度の補正（1 周 = 1.0）。基板への取り付け向きの違いを吸収する
    pub const fn stick_rotate_offset(self) -> f32 {
        match self {
            Self::ShControllerNrf52XiaoL | Self::ShControllerNrf52XiaoSenseL => 0.45,
            Self::ShControllerNrf52XiaoR | Self::ShControllerNrf52XiaoSenseR => 0.82,
            _ => 0.0,
        }
    }
}

/// 送るキー 1 つ分（修飾キー + キーコード）。
///
/// 修飾キーのビットは設定データと USB HID のキーボードレポート（左側の修飾キー）で同じ:
/// bit0 Ctrl / bit1 Shift / bit2 Alt / bit3 GUI。キーコードは HID Usage ID。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct KeyboardValue {
    pub modifier: u8,
    pub key_code: u8,
}

impl KeyboardValue {
    /// 何も押していない状態（キーを離すときに送る）
    pub const RELEASED: Self = Self { modifier: 0, key_code: 0 };

    pub const fn new(modifier: u8, key_code: u8) -> Self {
        Self { modifier, key_code }
    }

    pub const fn is_released(&self) -> bool {
        self.modifier == 0 && self.key_code == 0
    }
}

/// 正方向・負方向のキーの組
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct PositiveAndNegative {
    pub positive: KeyboardValue,
    pub negative: KeyboardValue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct GestureButtonConfig {
    /// x, y, z 軸の回転に対応するキー
    pub rotate: [PositiveAndNegative; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct RotateButtonConfig {
    /// 最初に大きく回した軸だけを有効にする
    pub locks_axis: bool,
    /// 1 回転あたりの分割数（x, y, z）。0 の軸は無効
    pub split_size: [u8; 3],
    pub rotate: [PositiveAndNegative; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum ButtonConfig {
    #[default]
    Empty,
    Standard(KeyboardValue),
    Gesture(GestureButtonConfig),
    Rotation(RotateButtonConfig),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum StickConfig {
    #[default]
    Empty,
    /// 回転。1 回転を `split_size` 分割し、時計回り(positive) / 反時計回り(negative) のキーを送る
    Rotate { split_size: u8, key: PositiveAndNegative },
    /// 上・右・下・左
    FourButton([KeyboardValue; 4]),
    /// 上・右上・右・右下・下・左下・左・左上
    EightButton([KeyboardValue; 8]),
}

/// 組み合わせボタンの押下状態 1 つ分の設定
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct CombinationConfig {
    /// `Config::standard_buttons()` と同じ並び
    pub buttons: [ButtonConfig; MAX_BUTTONS],
    pub sticks: [StickConfig; MAX_STICKS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum ConfigError {
    /// データが途中で終わっている
    Truncated,
    UnknownVersion(u16),
    /// 未知の機種、またはこのデバイスでは使えない機種
    UnknownKeypadId(u16),
    InvalidButtonBlock(u8),
    InvalidStickBlock(u8),
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct Config {
    keypad: KeypadId,
    combination_buttons: Vec<u8, MAX_COMBINATION_BUTTONS>,
    standard_buttons: Vec<u8, MAX_BUTTONS>,
    combinations: Vec<CombinationConfig, MAX_COMBINATIONS>,
    needs_sensor_input: bool,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Result<u8, ConfigError> {
        let v = *self.data.get(self.pos).ok_or(ConfigError::Truncated)?;
        self.pos += 1;
        Ok(v)
    }

    fn u16(&mut self) -> Result<u16, ConfigError> {
        Ok(u16::from_le_bytes([self.u8()?, self.u8()?]))
    }

    fn positive_and_negative(&mut self) -> Result<PositiveAndNegative, ConfigError> {
        let modifier = self.u8()?;
        Ok(PositiveAndNegative {
            positive: KeyboardValue::new(modifier & 0x0f, self.u8()?),
            negative: KeyboardValue::new(modifier >> 4, self.u8()?),
        })
    }

    /// 修飾キー n/2 バイト（4bit ずつ）+ キーコード n バイトの並びを読む
    fn keys<const N: usize>(&mut self) -> Result<[KeyboardValue; N], ConfigError> {
        let mut modifiers = [0u8; N];
        for pair in modifiers.chunks_mut(2) {
            let m = self.u8()?;
            pair[0] = m & 0x0f;
            if let Some(second) = pair.get_mut(1) {
                *second = m >> 4;
            }
        }
        let mut keys = [KeyboardValue::RELEASED; N];
        for (key, modifier) in keys.iter_mut().zip(modifiers) {
            *key = KeyboardValue::new(modifier, self.u8()?);
        }
        Ok(keys)
    }
}

impl Config {
    /// 設定データを解析する。`valid_keypads` にない機種の設定はエラーにする。
    ///
    /// データの後ろに余分なバイト（保存領域の埋め草など）があっても無視する。
    pub fn parse(data: &[u8], valid_keypads: &[KeypadId]) -> Result<Self, ConfigError> {
        let mut r = Reader { data, pos: 0 };

        let version = r.u16()?;
        if version != FORMAT_VERSION {
            return Err(ConfigError::UnknownVersion(version));
        }

        let raw_id = r.u16()?;
        let keypad = KeypadId::from_u16(raw_id)
            .filter(|id| valid_keypads.contains(id))
            .ok_or(ConfigError::UnknownKeypadId(raw_id))?;
        let button_count = keypad.button_count();
        let stick_count = keypad.stick_count() as usize;

        // 組み合わせボタン。ボタン数以上の値（未使用は 0xff）が来たらそこで終わり
        let mut combination_buttons = Vec::new();
        let mut is_combination = 0u32;
        let mut ended = false;
        for _ in 0..MAX_COMBINATION_BUTTONS {
            let number = r.u8()?;
            ended |= number >= button_count;
            if !ended {
                is_combination |= 1 << number;
                // 3 回しか回らないので溢れない
                let _ = combination_buttons.push(number);
            }
        }
        let standard_buttons: Vec<u8, MAX_BUTTONS> =
            (0..button_count).filter(|i| is_combination & (1 << i) == 0).collect();

        let mut needs_sensor_input = false;
        let mut combinations = Vec::new();
        for _ in 0..(1usize << combination_buttons.len()) {
            let header = r.u8()?;
            let mut combination = CombinationConfig::default();

            if header & 0x01 != 0 {
                let mut index = 0;
                while index < standard_buttons.len() {
                    let block = r.u8()?;
                    let flags = block >> 4;
                    let button = &mut combination.buttons[index];
                    match block & 0x0f {
                        // 空ブロック: 自分を含めて flags + 1 個のボタンを飛ばす
                        0 => index += flags as usize,
                        1 => *button = ButtonConfig::Standard(KeyboardValue::new(flags, r.u8()?)),
                        2 => {
                            needs_sensor_input = true;
                            let mut config = GestureButtonConfig::default();
                            for (axis, rotate) in config.rotate.iter_mut().enumerate() {
                                if flags & (1 << axis) != 0 {
                                    *rotate = r.positive_and_negative()?;
                                }
                            }
                            *button = ButtonConfig::Gesture(config);
                        }
                        3 => {
                            needs_sensor_input = true;
                            let mut config = RotateButtonConfig {
                                locks_axis: flags & 0x01 != 0,
                                split_size: [r.u8()?, r.u8()?, r.u8()?],
                                ..Default::default()
                            };
                            for axis in 0..3 {
                                if config.split_size[axis] > 0 {
                                    config.rotate[axis] = r.positive_and_negative()?;
                                }
                            }
                            *button = ButtonConfig::Rotation(config);
                        }
                        _ => return Err(ConfigError::InvalidButtonBlock(block)),
                    }
                    index += 1;
                }
            }

            if header & 0x02 != 0 {
                for stick in combination.sticks.iter_mut().take(stick_count) {
                    let block = r.u8()?;
                    *stick = match block & 0x0f {
                        0 => StickConfig::Empty,
                        1 => StickConfig::Rotate {
                            split_size: (block >> 4) << 2,
                            key: r.positive_and_negative()?,
                        },
                        2 => StickConfig::FourButton(r.keys()?),
                        3 => StickConfig::EightButton(r.keys()?),
                        _ => return Err(ConfigError::InvalidStickBlock(block)),
                    };
                }
            }

            // 組み合わせの数は MAX_COMBINATIONS 以下なので溢れない
            let _ = combinations.push(combination);
        }

        Ok(Self {
            keypad,
            combination_buttons,
            standard_buttons,
            combinations,
            needs_sensor_input,
        })
    }

    /// 設定が保存されていないときの設定。ボタン 0〜2 に a / b / c を割り当てる
    pub fn default_for(keypad: KeypadId) -> Self {
        let mut combination = CombinationConfig::default();
        for (button, key_code) in combination.buttons.iter_mut().zip([0x04, 0x05, 0x06]) {
            *button = ButtonConfig::Standard(KeyboardValue::new(0, key_code));
        }
        let mut combinations = Vec::new();
        let _ = combinations.push(combination);
        Self {
            keypad,
            combination_buttons: Vec::new(),
            standard_buttons: (0..3).collect(),
            combinations,
            needs_sensor_input: false,
        }
    }

    pub fn keypad(&self) -> KeypadId {
        self.keypad
    }

    /// 組み合わせボタンのボタン番号。i 番目が押されていると組み合わせ番号の bit i が立つ
    pub fn combination_buttons(&self) -> &[u8] {
        &self.combination_buttons
    }

    /// 組み合わせボタン以外のボタン番号（昇順）
    pub fn standard_buttons(&self) -> &[u8] {
        &self.standard_buttons
    }

    pub fn stick_count(&self) -> usize {
        self.keypad.stick_count() as usize
    }

    /// 組み合わせ番号ごとの設定。番号の範囲外なら None
    pub fn combination(&self, combination: usize) -> Option<&CombinationConfig> {
        self.combinations.get(combination)
    }

    /// ジャイロを使う設定が含まれているか
    pub fn needs_sensor_input(&self) -> bool {
        self.needs_sensor_input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[KeypadId] = &[
        KeypadId::ShControllerNrf52XiaoR,
        KeypadId::ShControllerNrf52XiaoL,
        KeypadId::ShControllerNrf52XiaoSenseR,
        KeypadId::ShControllerNrf52XiaoSenseL,
    ];

    fn kv(modifier: u8, key_code: u8) -> KeyboardValue {
        KeyboardValue::new(modifier, key_code)
    }

    fn pn(positive: KeyboardValue, negative: KeyboardValue) -> PositiveAndNegative {
        PositiveAndNegative { positive, negative }
    }

    // 以下のバイト列は sh-config の encodeSHConfig で生成したもの（生成元の設定はコメントのとおり）

    /// 左手用。組み合わせなし。R = Ctrl+Z, 上1 = A, 4 = Shift+GUI+B, スティックは 4 方向
    const SIMPLE: &[u8] = &[
        1, 0, 4, 0, 255, 255, 255, 3, 17, 29, 32, 1, 4, 48, 161, 5, 2, 16, 64, 82, 79, 81, 80,
    ];

    /// 右手用ジャイロ有り。組み合わせボタン R, L
    /// - なし: Z = モーション回転（軸ロック、x/z 有効）、スティック = 回転 16 分割
    /// - R: 上3 = ジェスチャー（x/z 有効）、4 = C
    /// - L: スティック = 8 方向
    /// - R+L: 空
    const COMBO: &[u8] = &[
        1, 0, 5, 0, 0, 1, 255, 3, 19, 8, 0, 32, 0, 45, 46, 1, 29, 0, 96, 65, 32, 47, 48, 1, 64, 82, 0, 4, 0, 64, 0, 5,
        0, 1, 6, 2, 3, 0, 1, 32, 128, 1, 2, 3, 4, 5, 6, 7, 8, 0,
    ];

    /// sh-config の KeyConfigHidService.ts にある sampleConfigData
    const HID_SAMPLE: &[u8] = &[
        1, 0, 4, 0, 0, 1, 2, 3, 1, 8, 1, 7, 1, 10, 1, 9, 1, 12, 1, 11, 1, 13, 33, 0, 30, 31, 0, 0, 0, 0, 0, 0, 0,
    ];

    #[test]
    fn parses_simple() {
        let c = Config::parse(SIMPLE, ALL).unwrap();
        assert_eq!(c.keypad(), KeypadId::ShControllerNrf52XiaoL);
        assert!(c.combination_buttons().is_empty());
        assert_eq!(c.standard_buttons(), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let b = c.combination(0).unwrap();
        // 左手用のボタン番号: R=0, 上1=4, 4=9
        assert_eq!(b.buttons[0], ButtonConfig::Standard(kv(0x01, 0x1d)));
        assert_eq!(b.buttons[1], ButtonConfig::Empty);
        assert_eq!(b.buttons[3], ButtonConfig::Empty);
        assert_eq!(b.buttons[4], ButtonConfig::Standard(kv(0, 0x04)));
        assert_eq!(b.buttons[8], ButtonConfig::Empty);
        assert_eq!(b.buttons[9], ButtonConfig::Standard(kv(0x0a, 0x05)));
        assert_eq!(
            b.sticks[0],
            StickConfig::FourButton([kv(0, 0x52), kv(0x01, 0x4f), kv(0, 0x51), kv(0x04, 0x50)])
        );
        assert!(c.combination(1).is_none());
        assert!(!c.needs_sensor_input());
    }

    #[test]
    fn parses_combinations_and_motion() {
        let c = Config::parse(COMBO, ALL).unwrap();
        assert_eq!(c.keypad(), KeypadId::ShControllerNrf52XiaoSenseR);
        assert_eq!(c.combination_buttons(), &[0, 1]);
        assert_eq!(c.standard_buttons(), &[2, 3, 4, 5, 6, 7, 8, 9]);
        assert!(c.needs_sensor_input());

        // 組み合わせなし
        let none = c.combination(0).unwrap();
        assert_eq!(
            none.buttons[0],
            ButtonConfig::Rotation(RotateButtonConfig {
                locks_axis: true,
                split_size: [8, 0, 32],
                rotate: [pn(kv(0, 0x2d), kv(0, 0x2e)), PositiveAndNegative::default(), pn(kv(0x01, 0x1d), kv(0, 0))],
            })
        );
        assert!(none.buttons[1..8].iter().all(|b| *b == ButtonConfig::Empty));
        assert_eq!(
            none.sticks[0],
            StickConfig::Rotate { split_size: 16, key: pn(kv(0, 0x2f), kv(0x02, 0x30)) }
        );

        // R（bit0）: 上3 はボタン番号 7 → standard_buttons の 5 番目
        let r = c.combination(1).unwrap();
        assert_eq!(
            r.buttons[5],
            ButtonConfig::Gesture(GestureButtonConfig {
                rotate: [pn(kv(0, 0x04), kv(0, 0)), PositiveAndNegative::default(), pn(kv(0, 0), kv(0x04, 0x05))],
            })
        );
        assert_eq!(r.buttons[6], ButtonConfig::Empty);
        assert_eq!(r.buttons[7], ButtonConfig::Standard(kv(0, 0x06)));
        assert_eq!(r.sticks[0], StickConfig::Empty);

        // L（bit1）
        let l = c.combination(2).unwrap();
        assert!(l.buttons.iter().all(|b| *b == ButtonConfig::Empty));
        assert_eq!(
            l.sticks[0],
            StickConfig::EightButton([
                kv(0, 1),
                kv(0, 2),
                kv(0x01, 3),
                kv(0, 4),
                kv(0, 5),
                kv(0x02, 6),
                kv(0, 7),
                kv(0x08, 8)
            ])
        );

        assert_eq!(*c.combination(3).unwrap(), CombinationConfig::default());
    }

    #[test]
    fn parses_hid_sample() {
        let c = Config::parse(HID_SAMPLE, ALL).unwrap();
        assert_eq!(c.combination_buttons(), &[0, 1, 2]);
        assert_eq!(c.standard_buttons(), &[3, 4, 5, 6, 7, 8, 9]);
        let b = c.combination(0).unwrap();
        assert_eq!(b.buttons[0], ButtonConfig::Standard(kv(0, 8)));
        assert_eq!(b.buttons[6], ButtonConfig::Standard(kv(0, 13)));
        assert_eq!(b.sticks[0], StickConfig::Rotate { split_size: 8, key: pn(kv(0, 30), kv(0, 31)) });
        assert_eq!(*c.combination(7).unwrap(), CombinationConfig::default());
    }

    #[test]
    fn ignores_trailing_bytes() {
        let mut padded = [0xffu8; MAX_CONFIG_SIZE];
        padded[..SIMPLE.len()].copy_from_slice(SIMPLE);
        assert_eq!(Config::parse(&padded, ALL), Config::parse(SIMPLE, ALL));
    }

    #[test]
    fn rejects_truncated_data_at_every_length() {
        for len in 0..COMBO.len() {
            assert_eq!(Config::parse(&COMBO[..len], ALL), Err(ConfigError::Truncated), "len={len}");
        }
    }

    #[test]
    fn rejects_unknown_version_and_keypad() {
        assert_eq!(Config::parse(&[2, 0, 4, 0], ALL), Err(ConfigError::UnknownVersion(2)));
        assert_eq!(Config::parse(&[1, 0, 0x99, 0], ALL), Err(ConfigError::UnknownKeypadId(0x99)));
        // 機種としては存在するが、このデバイスでは使えない
        assert_eq!(
            Config::parse(SIMPLE, &[KeypadId::ShControllerNrf52XiaoR]),
            Err(ConfigError::UnknownKeypadId(4))
        );
    }

    #[test]
    fn rejects_invalid_blocks() {
        // 組み合わせなし、ボタンのみ、最初のブロックが未知の種別 4
        assert_eq!(
            Config::parse(&[1, 0, 4, 0, 255, 255, 255, 1, 0x04], ALL),
            Err(ConfigError::InvalidButtonBlock(0x04))
        );
        // スティックのみ、未知の種別 5
        assert_eq!(
            Config::parse(&[1, 0, 4, 0, 255, 255, 255, 2, 0x05], ALL),
            Err(ConfigError::InvalidStickBlock(0x05))
        );
    }

    #[test]
    fn empty_block_can_skip_past_the_end() {
        // 空ブロックで 16 個飛ばす（ボタンは 10 個）。範囲外に書き込まずに終わること
        let c = Config::parse(&[1, 0, 4, 0, 255, 255, 255, 1, 0xf0], ALL).unwrap();
        assert_eq!(*c.combination(0).unwrap(), CombinationConfig::default());
    }

    #[test]
    fn default_config_maps_abc() {
        let c = Config::default_for(KeypadId::ShControllerNrf52XiaoL);
        assert_eq!(c.standard_buttons(), &[0, 1, 2]);
        assert_eq!(c.combination(0).unwrap().buttons[2], ButtonConfig::Standard(kv(0, 0x06)));
    }
}
