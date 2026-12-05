//! XIAO nRF52840: バッテリー電圧を測って BLE で公開する（ステップ 1、SoftDevice S140 版）
//!
//! - 標準の Battery Service (0x180F) … 残量 [%]。OS やスマホアプリがそのまま読める
//! - 独自の Device Status サービス   … 電圧 [mV] と充電中フラグ。Web アプリ用
//!
//! BLE スタックは Nordic の SoftDevice S140 v7.3.0（Bluetooth SIG 認証済み、QDID 138767）。
//! S140 はアプリとは別のバイナリとしてフラッシュの 0x1000–0x27000 に置かれ、
//! このファームウェアは nrf-softdevice crate 経由で S140 の API（SVC 呼び出し）を使う。
//!
//! 構成:
//!   main ─┬─ softdevice_task … SoftDevice からのイベントを処理する。常に回しておく
//!         ├─ battery_task    … 5 秒ごとに ADC で測定し、Watch に最新値を流す
//!         └─ ble::run        … アドバタイズ → 接続 → 値の変化を notify
#![no_std]
#![no_main]

mod battery;
mod ble;

use defmt::{info, unwrap};
use embassy_executor::Spawner;
use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pull};
use embassy_nrf::interrupt::{self, InterruptExt, Priority};
use embassy_nrf::{bind_interrupts, saadc};
use nrf_softdevice::Softdevice;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    SAADC => saadc::InterruptHandler;
});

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
    info!("boot");

    // ---- バッテリー測定 ----
    // P0.14 (VBAT_ENABLE) は常に LOW にしておく。
    // HIGH にすると分圧回路の下側が浮いて P0.31 に 3.6V 近くかかり、端子の定格を超えるおそれがある。
    // （LOW のままだと分圧抵抗に約 3µA 流れ続けるが、安全側を優先）
    let vbat_enable = Output::new(p.P0_14, Level::Low, OutputDrive::Standard);
    // 充電 IC の状態出力（赤 LED と同じ線）。充電中は LOW
    let charging = Input::new(p.P0_17, Pull::Up);

    let adc = battery::new_adc(p.SAADC, p.P0_31, Irqs);
    interrupt::SAADC.set_priority(Priority::P3);
    spawner.spawn(unwrap!(battery::battery_task(adc, vbat_enable, charging)));

    // ---- BLE（SoftDevice S140）----
    let sd = Softdevice::enable(&ble::softdevice_config());
    let server = unwrap!(ble::Server::new(sd));
    spawner.spawn(unwrap!(softdevice_task(sd)));

    // BLE アドレスは SoftDevice がチップ固有の ID（FICR）から作る固定値をそのまま使う
    info!("address = {:?}", nrf_softdevice::ble::get_address(sd));

    ble::run(sd, &server).await;
}
