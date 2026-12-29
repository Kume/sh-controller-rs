//! ボタンとスティックの読み取り（XIAO RP2040 固有の部分）。
//!
//! ボタン番号（設定データのボタン番号）は nRF 版と同じ:
//!
//! | 番号 | 入力 |
//! |---|---|
//! | 0〜2 | 本体に直接つないだボタン D6 / D7 / D8（GPIO0 / GPIO1 / GPIO2、押すと LOW） |
//! | 3〜9 | パッド基板（I2C 0x19）のボタン 0〜6 |
//!
//! パッド基板は D4 = SDA（GPIO6）、D5 = SCL（GPIO7）の I2C1 につなぐ。400kHz、内蔵プルアップあり。

use defmt::{info, warn};
use embassy_rp::gpio::{Input, Pull};
use embassy_rp::i2c::{self, I2c};
use embassy_rp::peripherals::{I2C1, PIN_0, PIN_1, PIN_2, PIN_6, PIN_7};
use embassy_rp::{Peri, bind_interrupts};
use embassy_time::{Duration, with_timeout};
use shared::controller::Inputs;
use shared::pad::{self, PadState};

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
});

/// 本体に直接つないだボタンの数
pub const DIRECT_BUTTON_COUNT: usize = 3;

/// パッド基板が応答しないときに待つ時間
const PAD_TIMEOUT: Duration = Duration::from_millis(30);
/// 一度読めなかったら、しばらく読みに行かない（10 回 = 約 0.1 秒。毎回待つとキー処理が遅れるため）
const PAD_RETRY_TICKS: u8 = 10;

/// ある時点の入力
#[derive(Clone, Copy, defmt::Format)]
pub struct InputSnapshot {
    /// bit i = ボタン番号 i
    pub buttons: u32,
    pub pad: PadState,
}

impl Inputs for InputSnapshot {
    fn button(&self, index: u8) -> bool {
        index < 32 && self.buttons & (1 << index) != 0
    }

    fn stick(&self, _index: usize) -> (f32, f32) {
        self.pad.stick()
    }
}

pub struct DirectButtons {
    pins: [Input<'static>; DIRECT_BUTTON_COUNT],
}

impl DirectButtons {
    pub fn new(d6: Peri<'static, PIN_0>, d7: Peri<'static, PIN_1>, d8: Peri<'static, PIN_2>) -> Self {
        Self { pins: [Input::new(d6, Pull::Up), Input::new(d7, Pull::Up), Input::new(d8, Pull::Up)] }
    }

    /// bit i = ボタン i が押されている
    pub fn read(&self) -> u32 {
        self.pins.iter().enumerate().filter(|(_, p)| p.is_low()).fold(0, |acc, (i, _)| acc | (1 << i))
    }
}

pub struct InputReader {
    direct: DirectButtons,
    i2c: I2c<'static, I2C1, i2c::Async>,
    suspend_ticks: u8,
    /// 直前にパッド基板から読めたか（ログを状態が変わったときだけ出すため）
    pad_present: bool,
}

impl InputReader {
    pub fn new(direct: DirectButtons, i2c: Peri<'static, I2C1>, sda: Peri<'static, PIN_6>, scl: Peri<'static, PIN_7>) -> Self {
        let mut config = i2c::Config::default();
        config.frequency = 400_000;
        // 外付けのプルアップがない基板でも動くよう、内蔵プルアップも有効にする
        config.sda_pullup = true;
        config.scl_pullup = true;
        let i2c = I2c::new_async(i2c, scl, sda, Irqs, config);
        Self { direct, i2c, suspend_ticks: 0, pad_present: true }
    }

    pub async fn read(&mut self) -> InputSnapshot {
        let pad = self.read_pad().await;
        InputSnapshot { buttons: self.direct.read() | ((pad.buttons as u32) << DIRECT_BUTTON_COUNT), pad }
    }

    async fn read_pad(&mut self) -> PadState {
        if self.suspend_ticks > 0 {
            self.suspend_ticks -= 1;
            return PadState::NEUTRAL;
        }
        let mut packet = [0u8; pad::PACKET_SIZE];
        match with_timeout(PAD_TIMEOUT, self.i2c.read_async(pad::ADDRESS, &mut packet)).await {
            Ok(Ok(())) => {
                if !self.pad_present {
                    info!("pad: connected");
                    self.pad_present = true;
                }
                PadState::parse(&packet)
            }
            result => {
                if self.pad_present {
                    match result {
                        Ok(Err(e)) => warn!("pad: not responding (i2c error {})", e),
                        _ => warn!("pad: not responding (timeout)"),
                    }
                    self.pad_present = false;
                }
                self.suspend_ticks = PAD_RETRY_TICKS;
                PadState::NEUTRAL
            }
        }
    }
}
