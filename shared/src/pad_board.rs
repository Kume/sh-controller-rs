//! 入力基板（I2C アドレス 0x19）のパケットの解釈と、ボタン番号の割り振り。
//!
//! XIAO nRF52840 版と XIAO RP2040 版は同じ基板を使っている（C++ 版の `Input.cpp` はどちらも同じ処理）。
//! I2C の読み取りそのものはボードごとの HAL で行い、読めた 12 バイトをここに渡す。

/// 入力基板の I2C アドレス（7bit）
pub const I2C_ADDRESS: u8 = 0x19;
/// 1 回に読むバイト数
pub const PACKET_SIZE: usize = 12;
/// 入力基板のボタン数
pub const PAD_BUTTON_COUNT: usize = 7;
/// マイコンに直結しているボタン数（ボタン番号 0〜2）。入力基板のボタンは 3〜9 番になる
pub const DIRECT_BUTTON_COUNT: usize = 3;

const STICK_CENTER: u16 = 0x0200;
const STICK_MAX: u16 = 0x0388;
const STICK_MIN: u16 = 0x0088;

/// 入力基板から読んだ状態。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PadState {
    /// bit i が 1 なら入力基板の i 番目のボタンが押されている
    pub buttons: u8,
    pub stick_x: u16,
    pub stick_y: u16,
}

impl PadState {
    /// 読み取りに失敗したときの状態（全部離していて、スティックは中央）。C++ 版の `ClearInputState` と同じ
    pub const RELEASED: PadState = PadState { buttons: 0, stick_x: STICK_CENTER, stick_y: STICK_CENTER };

    /// 12 バイトのパケットを読む。`[0]` は未使用、`[1..8]` がボタン 7 個（1 バイトずつ）、
    /// `[8..10]` が X、`[10..12]` が Y（ビッグエンディアン）。
    pub fn from_packet(packet: &[u8; PACKET_SIZE]) -> Self {
        let mut buttons: u8 = 0;
        for i in 0..PAD_BUTTON_COUNT {
            // C++ 版と同じく、値をそのまま i ビット左にずらして重ねる（通常は 0 か 1 が来る）
            buttons |= packet[i + 1].wrapping_shl(i as u32);
        }
        Self {
            buttons,
            stick_x: u16::from_be_bytes([packet[8], packet[9]]),
            stick_y: u16::from_be_bytes([packet[10], packet[11]]),
        }
    }

    pub fn stick_x_f32(&self) -> f32 {
        stick_to_f32(self.stick_x)
    }

    pub fn stick_y_f32(&self) -> f32 {
        stick_to_f32(self.stick_y)
    }
}

/// スティックの生の値を -1.0〜1.0 にする（中心 0x200、0x088〜0x388 の範囲）。
pub fn stick_to_f32(value: u16) -> f32 {
    if value >= STICK_MAX {
        return 1.0;
    }
    if value <= STICK_MIN {
        return -1.0;
    }
    let centered = value as i32 - STICK_CENTER as i32;
    centered as f32 / ((STICK_MAX - STICK_MIN) as f32 / 2.0)
}

/// ボタン番号 `index` が押されているか。0〜2 はマイコン直結（`direct`）、3 以降は入力基板。
pub fn button_is_on(index: usize, direct: [bool; DIRECT_BUTTON_COUNT], pad: &PadState) -> bool {
    if index < DIRECT_BUTTON_COUNT {
        direct[index]
    } else {
        let pad_index = index - DIRECT_BUTTON_COUNT;
        pad_index < 8 && pad.buttons & (1 << pad_index) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_packet() {
        let packet = [0xaa, 1, 0, 1, 0, 0, 0, 1, 0x03, 0x88, 0x00, 0x88];
        let state = PadState::from_packet(&packet);
        assert_eq!(state.buttons, 0b100_0101);
        assert_eq!(state.stick_x, 0x0388);
        assert_eq!(state.stick_y, 0x0088);
        assert_eq!(state.stick_x_f32(), 1.0);
        assert_eq!(state.stick_y_f32(), -1.0);
    }

    #[test]
    fn stick_center_and_half() {
        assert_eq!(stick_to_f32(0x0200), 0.0);
        assert_eq!(stick_to_f32(0x0200 + 0x0180), 1.0 * (0x180 as f32 / 384.0));
        assert!((stick_to_f32(0x0140) + 0.5).abs() < 1e-6);
    }

    #[test]
    fn button_numbers() {
        let pad = PadState { buttons: 0b000_0010, ..PadState::RELEASED };
        let direct = [true, false, false];
        assert!(button_is_on(0, direct, &pad));
        assert!(!button_is_on(1, direct, &pad));
        assert!(!button_is_on(3, direct, &pad));
        assert!(button_is_on(4, direct, &pad));
        assert!(!button_is_on(9, direct, &pad));
    }
}
