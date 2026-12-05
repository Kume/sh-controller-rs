//! ボタンとスティックの読み取り（XIAO nRF52840 固有の部分）。
//!
//! ボタン番号（設定データのボタン番号）:
//!
//! | 番号 | 入力 |
//! |---|---|
//! | 0〜2 | 本体に直接つないだボタン D6 / D7 / D8（P1.11 / P1.12 / P1.13、押すと LOW） |
//! | 3〜9 | パッド基板（I2C 0x19）のボタン 0〜6 |
//!
//! パッド基板は D4 = SDA（P0.04）、D5 = SCL（P0.05）の I2C につなぐ。C++ 版（Arduino の Wire）と同じ 100kHz。

use defmt::{info, warn};
use embassy_nrf::gpio::{Input, Pull};
use embassy_nrf::twim::{self, Twim};
use embassy_nrf::{Peri, bind_interrupts, peripherals};
use embassy_time::{Duration, with_timeout};
use shared::controller::Inputs;
use shared::pad::{self, PadState};
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    TWISPI0 => twim::InterruptHandler<peripherals::TWISPI0>;
});

/// 本体に直接つないだボタンの数
pub const DIRECT_BUTTON_COUNT: usize = 3;

/// パッド基板が応答しないときに待つ時間。応答がない間もキー処理を止めないため短くする
const PAD_TIMEOUT: Duration = Duration::from_millis(5);
/// 一度タイムアウトしたら、しばらく読みに行かない（C++ 版の RP2040 版と同じ考え方）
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
    pub fn new(d6: Peri<'static, peripherals::P1_11>, d7: Peri<'static, peripherals::P1_12>, d8: Peri<'static, peripherals::P1_13>) -> Self {
        Self { pins: [Input::new(d6, Pull::Up), Input::new(d7, Pull::Up), Input::new(d8, Pull::Up)] }
    }

    /// bit i = ボタン i が押されている
    pub fn read(&self) -> u32 {
        self.pins.iter().enumerate().filter(|(_, p)| p.is_low()).fold(0, |acc, (i, _)| acc | (1 << i))
    }

    pub fn is_pressed(&self, index: usize) -> bool {
        self.pins[index].is_low()
    }
}

pub struct InputReader {
    pub direct: DirectButtons,
    twim: Twim<'static>,
    suspend_ticks: u8,
    /// 直前にパッド基板から読めたか（ログを状態が変わったときだけ出すため）
    pad_present: bool,
}

impl InputReader {
    pub fn new(
        direct: DirectButtons,
        twim: Peri<'static, peripherals::TWISPI0>,
        sda: Peri<'static, peripherals::P0_04>,
        scl: Peri<'static, peripherals::P0_05>,
    ) -> Self {
        static TX_BUF: StaticCell<[u8; 16]> = StaticCell::new();
        let mut config = twim::Config::default();
        config.frequency = twim::Frequency::K100;
        // 外付けのプルアップがない基板でも動くよう、内蔵プルアップも有効にする
        config.sda_pullup = true;
        config.scl_pullup = true;
        let twim = Twim::new(twim, Irqs, sda, scl, config, TX_BUF.init([0; 16]));
        Self { direct, twim, suspend_ticks: 0, pad_present: true }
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
        match with_timeout(PAD_TIMEOUT, self.twim.read(pad::ADDRESS, &mut packet)).await {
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
