//! 本体の RGB LED で状態を知らせる。
//!
//! XIAO RP2040 の RGB LED: 赤 GPIO17 / 緑 GPIO16 / 青 GPIO25（いずれも LOW で点灯）。
//! 基板上のもう 1 つの LED（NeoPixel、GPIO12）は使わない。
//!
//! | 状態           | パターン                                   |
//! |----------------|--------------------------------------------|
//! | 起動直後        | 赤 → 緑 → 青 を順に 1 回ずつ点灯             |
//! | USB 接続待ち    | 青を短く 1 回点滅、1 秒周期                  |
//! | USB 接続中      | 緑を短く 2 回点滅、3 秒周期                  |
//! | PC がスリープ中 | 消灯                                         |
//! | 異常停止(panic) | 赤が速く点滅し続ける                         |
//!
//! nRF 版（BLE）の「接続待ち」「接続中」と同じ色にしている。

use embassy_futures::select::{Either, select};
use embassy_rp::Peri;
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::{PIN_16, PIN_17, PIN_25};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::watch::{Receiver, Watch};
use embassy_time::{Duration, Timer};

#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum LedState {
    /// USB につながっていない、または PC がまだ認識していない
    Waiting,
    /// PC に認識された（キーを送れる）
    Connected,
    /// PC がスリープ中（USB サスペンド）。消費電流の制限があるので消灯する
    Suspended,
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
}

/// 点滅パターンの 1 ステップ: (色, 点灯時間 ms, 消灯時間 ms)
type Step = (Color, u64, u64);

const WAITING: &[Step] = &[(Color::Blue, 40, 960)];
const CONNECTED: &[Step] = &[(Color::Green, 40, 160), (Color::Green, 40, 2760)];

pub struct Leds {
    red: Output<'static>,
    green: Output<'static>,
    blue: Output<'static>,
}

impl Leds {
    pub fn new(red: Peri<'static, PIN_17>, green: Peri<'static, PIN_16>, blue: Peri<'static, PIN_25>) -> Self {
        // HIGH = 消灯
        Self { red: Output::new(red, Level::High), green: Output::new(green, Level::High), blue: Output::new(blue, Level::High) }
    }

    fn on(&mut self, color: Color) {
        self.off();
        match color {
            Color::Red => self.red.set_low(),
            Color::Green => self.green.set_low(),
            Color::Blue => self.blue.set_low(),
        }
    }

    fn off(&mut self) {
        self.red.set_high();
        self.green.set_high();
        self.blue.set_high();
    }
}

type StateReceiver = Receiver<'static, CriticalSectionRawMutex, LedState, 1>;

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
            LedState::Waiting => WAITING,
            LedState::Connected => CONNECTED,
            LedState::Suspended => {
                // 状態が変わるまで消灯のまま待つ
                state = rx.changed().await;
                continue;
            }
        };
        // パターンを 1 周流す。途中で状態が変わったらすぐに新しいパターンへ切り替える
        if let Some(new_state) = play(&mut leds, pattern, &mut rx).await {
            state = new_state;
        }
    }
}

/// パターンを 1 周再生する。途中で状態が変わったら中断して新しい状態を返す
async fn play(leds: &mut Leds, pattern: &[Step], rx: &mut StateReceiver) -> Option<LedState> {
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

async fn wait_or_change(ms: u64, rx: &mut StateReceiver) -> Option<LedState> {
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
    let (r, g, b) = unsafe { (PIN_17::steal(), PIN_16::steal(), PIN_25::steal()) };
    let mut leds = Leds::new(r, g, b);
    const CYCLES_100MS: u32 = 125_000_000 / 10; // CPU 125MHz
    loop {
        leds.on(Color::Red);
        cortex_m::asm::delay(CYCLES_100MS);
        leds.off();
        cortex_m::asm::delay(CYCLES_100MS);
    }
}
