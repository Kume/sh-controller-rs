//! XIAO nRF52840 固有のバッテリー測定。
//!
//! 回路: VBAT ─ 1MΩ ─ P0.31(AIN7) ─ 510kΩ ─ P0.14(VBAT_ENABLE)
//! P0.14 を LOW にすると分圧回路が GND につながり、P0.31 に約 1/3 の電圧が出る。

use defmt::{Format, info};
use embassy_nrf::gpio::{Input, Output};
use embassy_nrf::saadc::{self, ChannelConfig, Gain, Oversample, Saadc, Time};
use embassy_nrf::{Peri, interrupt, peripherals};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::watch::Watch;
use embassy_time::{Duration, Ticker};

/// 測定値。BLE 側はこれを受け取って notify する
#[derive(Clone, Copy, PartialEq, Format)]
pub struct BatteryState {
    pub millivolts: u16,
    pub percent: u8,
    pub charging: bool,
}

/// 最新値を複数のタスクに配る入れ物（受け手は最大 2 つ）
pub static BATTERY: Watch<CriticalSectionRawMutex, BatteryState, 2> = Watch::new();

const MEASURE_INTERVAL: Duration = Duration::from_secs(5);

// 分圧抵抗 [kΩ]
const R_TOP: u32 = 1000;
const R_BOTTOM: u32 = 510;

// 内部基準 0.6V / ゲイン 1/3 → フルスケール 1.8V。
// 満充電 4.2V でも端子は約 1.42V なので収まり、1/6（3.6V）より分解能が倍になる。
const FULL_SCALE_MV: u32 = 1800;
const ADC_MAX: u32 = 4096; // 12bit

pub fn new_adc(
    saadc: Peri<'static, peripherals::SAADC>,
    pin: Peri<'static, peripherals::P0_31>,
    irq: impl interrupt::typelevel::Binding<interrupt::typelevel::SAADC, saadc::InterruptHandler> + 'static,
) -> Saadc<'static, 1> {
    let mut config = saadc::Config::default();
    config.oversample = Oversample::Over8x; // ハードウェアで 8 回平均

    let mut ch = ChannelConfig::single_ended(pin);
    ch.gain = Gain::Gain1_3;
    // 分圧回路の出力インピーダンスが高い（約 340kΩ）ので、取り込み時間を長めに取る
    ch.time = Time::_40US;

    Saadc::new(saadc, irq, config, [ch])
}

#[embassy_executor::task]
pub async fn battery_task(
    mut adc: Saadc<'static, 1>,
    // 所有権を持っておくことで LOW 出力を維持する（drop されると入力に戻ってしまう）
    _vbat_enable: Output<'static>,
    charging: Input<'static>,
) -> ! {
    adc.calibrate().await;
    let sender = BATTERY.sender();
    let mut ticker = Ticker::every(MEASURE_INTERVAL);

    loop {
        let mut buf = [0i16; 1];
        adc.sample(&mut buf).await;
        let raw = buf[0].max(0) as u32;

        let pin_mv = raw * FULL_SCALE_MV / ADC_MAX;
        let mv = shared::battery::undo_divider(pin_mv, R_TOP, R_BOTTOM);
        let state = BatteryState {
            millivolts: mv.min(u16::MAX as u32) as u16,
            percent: shared::battery::lipo_percent(mv),
            charging: charging.is_low(),
        };
        info!("battery: raw={} {}", raw, state);
        sender.send(state);

        ticker.next().await;
    }
}
