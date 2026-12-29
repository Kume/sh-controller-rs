//! 本体の RGB LED で状態を知らせる。
//!
//! XIAO nRF52840 の RGB LED: 赤 P0.26 / 緑 P0.30 / 青 P0.06（いずれも LOW で点灯）
//!
//! | 状態           | パターン                                   |
//! |----------------|--------------------------------------------|
//! | 起動直後        | 赤 → 緑 → 青 を順に 1 回ずつ点灯             |
//! | 接続待ち        | 青を短く 1 回点滅、1 秒周期                  |
//! | ペアリング待ち  | 青を短く 2 回点滅、1 秒周期                  |
//! | 接続中          | 緑を短く 2 回点滅、3 秒周期                  |
//! | 設定モード待ち  | 紫（赤＋青）を短く 1 回点滅、1 秒周期        |
//! | 設定モード接続中| 紫を長めに 1 回点灯、2 秒周期                |
//! | 異常停止(panic) | 赤が速く点滅し続ける                         |
//!
//! 点灯時間を短くしているのは消費電流を抑えるため（LED は 1 個あたり数 mA 流れる）。

use embassy_futures::select::{Either, select};
use embassy_nrf::Peri;
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::peripherals::{P0_06, P0_26, P0_30};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::watch::Watch;
use embassy_time::{Duration, Timer};

#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum LedState {
    /// ペアリング済みの相手がいる状態で接続待ち（新しい相手とのペアリングも受け付ける）
    Advertising,
    /// ペアリング済みの相手がいない状態で接続待ち
    Pairing,
    /// セントラル（PC・スマホ）と接続中
    Connected,
    /// 設定モードで接続待ち
    ConfigAdvertising,
    /// 設定モードで接続中
    ConfigConnected,
}

static STATE: Watch<CriticalSectionRawMutex, LedState, 1> = Watch::new();

/// 状態を変える。どのタスクから呼んでもよい
pub fn set_state(state: LedState) {
    STATE.sender().send(state);
}

#[derive(Clone, Copy)]
enum Color {
    Red,
    Green,
    Blue,
    /// 赤 + 青
    Magenta,
}

/// 点滅パターンの 1 ステップ: (色, 点灯時間 ms, 消灯時間 ms)
type Step = (Color, u64, u64);

const ADVERTISING: &[Step] = &[(Color::Blue, 40, 960)];
const PAIRING: &[Step] = &[(Color::Blue, 40, 160), (Color::Blue, 40, 760)];
const CONNECTED: &[Step] = &[(Color::Green, 40, 160), (Color::Green, 40, 2760)];
const CONFIG_ADVERTISING: &[Step] = &[(Color::Magenta, 40, 960)];
const CONFIG_CONNECTED: &[Step] = &[(Color::Magenta, 300, 1700)];

pub struct Leds {
    red: Output<'static>,
    green: Output<'static>,
    blue: Output<'static>,
}

impl Leds {
    pub fn new(red: Peri<'static, P0_26>, green: Peri<'static, P0_30>, blue: Peri<'static, P0_06>) -> Self {
        // HIGH = 消灯
        Self {
            red: Output::new(red, Level::High, OutputDrive::Standard),
            green: Output::new(green, Level::High, OutputDrive::Standard),
            blue: Output::new(blue, Level::High, OutputDrive::Standard),
        }
    }

    fn on(&mut self, color: Color) {
        self.off();
        match color {
            Color::Red => self.red.set_low(),
            Color::Green => self.green.set_low(),
            Color::Blue => self.blue.set_low(),
            Color::Magenta => {
                self.red.set_low();
                self.blue.set_low();
            }
        }
    }

    fn off(&mut self) {
        self.red.set_high();
        self.green.set_high();
        self.blue.set_high();
    }
}

#[embassy_executor::task]
pub async fn led_task(mut leds: Leds) -> ! {
    // 起動の合図
    for color in [Color::Red, Color::Green, Color::Blue] {
        leds.on(color);
        Timer::after_millis(150).await;
    }
    leds.off();

    let mut rx = defmt::unwrap!(STATE.receiver());
    let mut state = rx.get().await;

    loop {
        let pattern = match state {
            LedState::Advertising => ADVERTISING,
            LedState::Pairing => PAIRING,
            LedState::Connected => CONNECTED,
            LedState::ConfigAdvertising => CONFIG_ADVERTISING,
            LedState::ConfigConnected => CONFIG_CONNECTED,
        };
        // パターンを 1 周流す。途中で状態が変わったらすぐに新しいパターンへ切り替える
        if let Some(new_state) = play(&mut leds, pattern, &mut rx).await {
            state = new_state;
        }
    }
}

/// パターンを 1 周再生する。途中で状態が変わったら中断して新しい状態を返す
async fn play(
    leds: &mut Leds,
    pattern: &[Step],
    rx: &mut embassy_sync::watch::Receiver<'static, CriticalSectionRawMutex, LedState, 1>,
) -> Option<LedState> {
    for &(color, on_ms, off_ms) in pattern {
        leds.on(color);
        let changed = wait_or_change(on_ms, rx).await;
        leds.off();
        if changed.is_some() {
            return changed;
        }
        if let Some(s) = wait_or_change(off_ms, rx).await {
            return Some(s);
        }
    }
    None
}

async fn wait_or_change(
    ms: u64,
    rx: &mut embassy_sync::watch::Receiver<'static, CriticalSectionRawMutex, LedState, 1>,
) -> Option<LedState> {
    match select(Timer::after(Duration::from_millis(ms)), rx.changed()).await {
        Either::First(()) => None,
        Either::Second(s) => Some(s),
    }
}

/// panic 時に呼ばれる。赤を速く点滅させ続ける（戻らない）
///
/// panic 中は executor もタイマーも当てにできないので、ピンを直接取り直してビジーループで点滅させる。
pub fn panic_blink() -> ! {
    // SAFETY: panic 後は他のコードが LED ピンを使うことはない
    let (r, g, b) = unsafe { (P0_26::steal(), P0_30::steal(), P0_06::steal()) };
    let mut leds = Leds::new(r, g, b);
    const CYCLES_100MS: u32 = 64_000_000 / 10; // CPU 64MHz
    loop {
        leds.on(Color::Red);
        cortex_m::asm::delay(CYCLES_100MS);
        leds.off();
        cortex_m::asm::delay(CYCLES_100MS);
    }
}
