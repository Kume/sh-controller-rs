//! XIAO nRF52840: 電池電圧を測って BLE で公開する（ステップ 1、SoftDevice S140 版）
//!
//! - 独自の Device Status サービス … 測定端子の ADC 生値と電圧 [mV]。Web アプリ用
//!   （電池の種類に応じた残量 % の換算と標準 Battery Service は、電源構成が決まってから足す）
//!
//! BLE スタックは Nordic の SoftDevice S140 v7.3.0（Bluetooth SIG 認証済み、QDID 138767）。
//! S140 はアプリとは別のバイナリとしてフラッシュの 0x1000–0x27000 に置かれ、
//! このファームウェアは nrf-softdevice crate 経由で S140 の API（SVC 呼び出し）を使う。
//!
//! 構成:
//!   main ─┬─ softdevice_task … SoftDevice からのイベントを処理する。常に回しておく
//!         ├─ measure_task    … 5 秒ごとに ADC で測定し、Watch に最新値を流す
//!         ├─ led_task        … 状態に応じて RGB LED を点滅させる
//!         └─ ble::run        … アドバタイズ → 接続 → 値の変化を notify
#![no_std]
#![no_main]

mod battery;
mod ble;
mod led;

use defmt::{info, unwrap};
use embassy_executor::Spawner;
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::interrupt::{self, InterruptExt, Priority};
use embassy_nrf::{bind_interrupts, saadc};
use nrf_softdevice::Softdevice;
use defmt_rtt as _;

bind_interrupts!(struct Irqs {
    SAADC => saadc::InterruptHandler;
});

/// Rust の panic（SoftDevice の内部エラーもここに来る）: ログを出して赤 LED を点滅させ続ける
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    defmt::error!("panic: {}", defmt::Display2Format(info));
    led::panic_blink()
}

/// defmt の `unwrap!` などが失敗したとき（メッセージは defmt が出力済み）
#[defmt::panic_handler]
fn defmt_panic() -> ! {
    led::panic_blink()
}

#[embassy_executor::task]
async fn softdevice_task(sd: &'static Softdevice) -> ! {
    sd.run().await
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // SoftDevice は割り込み優先度 0・1・4 を予約している。アプリ側はそれ以外を使う
    let mut config = embassy_nrf::config::Config::default();
    config.time_interrupt_priority = Priority::P2;
    let p = embassy_nrf::init(config);
    info!("boot: fw-xiao-nrf v{}", env!("CARGO_PKG_VERSION"));

    // ---- LED ----
    spawner.spawn(unwrap!(led::led_task(led::Leds::new(p.P0_26, p.P0_30, p.P0_06))));

    // ---- 電池電圧の測定 ----
    // P0.14 (VBAT_ENABLE) は LOW にしておく。BAT パッドの分圧回路は使わないが、
    // HIGH にすると BAT パッドに何かつながったとき P0.31 に定格を超える電圧がかかるおそれがあるため。
    let _vbat_enable = Output::new(p.P0_14, Level::Low, OutputDrive::Standard);
    // 測定端子: A0 (P0.02 / AIN0)。昇圧前の乾電池の電圧を入れる（VDD = 3.3V まで）
    let adc = battery::new_adc(p.SAADC, p.P0_02, Irqs);
    interrupt::SAADC.set_priority(Priority::P3);
    spawner.spawn(unwrap!(battery::measure_task(adc)));

    // ---- BLE（SoftDevice S140）----
    let sd = Softdevice::enable(&ble::softdevice_config());
    let server = ble::new_server(sd);
    spawner.spawn(unwrap!(softdevice_task(sd)));

    // BLE アドレスは SoftDevice がチップ固有の ID（FICR）から作る固定値をそのまま使う
    info!("address = {:?}", nrf_softdevice::ble::get_address(sd));

    ble::run(sd, &server).await;
}
