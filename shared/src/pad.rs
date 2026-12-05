//! パッド基板（I2C アドレス 0x19）から読んだデータの解釈。
//!
//! C++ 版（sh-controller-xiao / sh-controller-xiao-rp2040 の `Input.cpp`）からの移植。
//! パケットは 12 バイト:
//!
//! | バイト | 内容 |
//! |---|---|
//! | 0     | （未使用） |
//! | 1〜7  | ボタン 7 個の状態（0 / 1） |
//! | 8〜9  | スティック X（ビッグエンディアン） |
//! | 10〜11 | スティック Y（ビッグエンディアン） |

/// パッド基板の I2C アドレス
pub const ADDRESS: u8 = 0x19;
/// 1 回に読むバイト数
pub const PACKET_SIZE: usize = 12;
/// パッド基板のボタン数
pub const BUTTON_COUNT: usize = 7;

const STICK_CENTER: u16 = 0x0200;
const STICK_MAX: u16 = 0x0388;
const STICK_MIN: u16 = 0x0088;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct PadState {
    /// bit i = パッド基板のボタン i
    pub buttons: u8,
    pub stick_x: u16,
    pub stick_y: u16,
}

impl PadState {
    /// 読めなかったときの状態（何も押していない、スティックは中央）
    pub const NEUTRAL: Self = Self { buttons: 0, stick_x: STICK_CENTER, stick_y: STICK_CENTER };

    pub fn parse(packet: &[u8; PACKET_SIZE]) -> Self {
        let mut buttons = 0;
        for (i, &b) in packet[1..=BUTTON_COUNT].iter().enumerate() {
            // C++ 版は値をそのままシフトして OR していた。0 / 1 以外が来ても隣のビットを汚さないようにする
            if b != 0 {
                buttons |= 1 << i;
            }
        }
        Self {
            buttons,
            stick_x: u16::from_be_bytes([packet[8], packet[9]]),
            stick_y: u16::from_be_bytes([packet[10], packet[11]]),
        }
    }

    /// スティックの倒し量 (x, y)。それぞれ -1.0〜1.0
    pub fn stick(&self) -> (f32, f32) {
        (axis_to_f32(self.stick_x), axis_to_f32(self.stick_y))
    }
}

fn axis_to_f32(value: u16) -> f32 {
    if value >= STICK_MAX {
        return 1.0;
    }
    if value <= STICK_MIN {
        return -1.0;
    }
    (value as i32 - STICK_CENTER as i32) as f32 / ((STICK_MAX - STICK_MIN) as f32 / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_packet() {
        let p = PadState::parse(&[0xaa, 1, 0, 1, 0, 0, 0, 1, 0x03, 0x88, 0x00, 0x88]);
        assert_eq!(p.buttons, 0b100_0101);
        assert_eq!(p.stick(), (1.0, -1.0));
    }

    #[test]
    fn stick_scale() {
        let center = PadState::NEUTRAL;
        assert_eq!(center.stick(), (0.0, 0.0));
        let half = PadState { buttons: 0, stick_x: STICK_CENTER + 0x00c0, stick_y: STICK_CENTER - 0x00c0 };
        assert_eq!(half.stick(), (0.5, -0.5));
    }

    #[test]
    fn non_binary_button_bytes_do_not_spill() {
        let p = PadState::parse(&[0, 2, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0]);
        assert_eq!(p.buttons, 0b1);
    }
}
