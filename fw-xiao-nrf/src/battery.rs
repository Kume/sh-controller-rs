//! 電池電圧の測定（XIAO nRF52840 固有の部分）。
//!
//! いまは「ADC の生の値」と「端子の電圧 [mV]」をそのまま出すだけで、電池の種類に応じた換算はしない。
//!
//! 測定する端子は `new_adc` の引数で決まる（main.rs で指定）。
//! - 現在: P0.31 (AIN7)。XIAO 裏面の BAT パッドの分圧回路（1MΩ / 510kΩ、約 1/3）につながっている
//! - 乾電池 + 昇圧の構成にしたら、昇圧前の電池電圧を A0〜A5 のどれかに入れてそこを測る想定
//!   （端子に入れてよいのは VDD(3.3V) まで。乾電池 3 本以上なら分圧が必要）

use defmt::{Format, info};
use embassy_nrf::saadc::{self, ChannelConfig, Gain, Input, Oversample, Saadc, Time};
use embassy_nrf::{Peri, interrupt, peripherals};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::watch::Watch;
use embassy_time::{Duration, Ticker};

/// 測定値。BLE 側はこれを受け取って notify する
#[derive(Clone, Copy, PartialEq, Format)]
pub struct Reading {
    /// ADC の生の値（12bit、0〜4095。ノイズで 0 付近がわずかに負になることがある）
    pub raw: i16,
    /// 端子の電圧 [mV]（分圧前の電池電圧ではない）
    pub millivolts: u16,
}

/// 最新値を複数のタスクに配る入れ物（受け手は最大 2 つ）
pub static READING: Watch<CriticalSectionRawMutex, Reading, 2> = Watch::new();

const MEASURE_INTERVAL: Duration = Duration::from_secs(5);

// 内部基準 0.6V / ゲイン 1/6 → フルスケール 3.6V。
// 端子に入りうる最大電圧（VDD = 3.3V）まで飽和せずに測れる。
const FULL_SCALE_MV: u32 = 3600;
const RESOLUTION_BITS: u32 = 12;

pub fn new_adc(
    saadc: Peri<'static, peripherals::SAADC>,
    pin: impl Input + 'static,
    irq: impl interrupt::typelevel::Binding<interrupt::typelevel::SAADC, saadc::InterruptHandler> + 'static,
) -> Saadc<'static, 1> {
    let mut config = saadc::Config::default();
    config.oversample = Oversample::Over8x; // ハードウェアで 8 回平均

    let mut ch = ChannelConfig::single_ended(pin);
    ch.gain = Gain::Gain1_6;
    // 分圧回路など出力インピーダンスが高い信号源でも正しく測れるよう、取り込み時間を長めに取る
    ch.time = Time::_40US;

    Saadc::new(saadc, irq, config, [ch])
}

#[embassy_executor::task]
pub async fn measure_task(mut adc: Saadc<'static, 1>) -> ! {
    adc.calibrate().await;
    let sender = READING.sender();
    let mut ticker = Ticker::every(MEASURE_INTERVAL);

    loop {
        let mut buf = [0i16; 1];
        adc.sample(&mut buf).await;
        let reading = Reading {
            raw: buf[0],
            millivolts: shared::adc::raw_to_millivolts(buf[0], FULL_SCALE_MV, RESOLUTION_BITS),
        };
        info!("adc: {}", reading);
        sender.send(reading);

        ticker.next().await;
    }
}
