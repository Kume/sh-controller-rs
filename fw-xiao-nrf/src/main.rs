//! XIAO nRF52840 版 SH-CONTROLLER（BLE キーボード、SoftDevice S140 版）
//!
//! 設定は sh-config（Web Bluetooth）から書き込む。設定データの形式と BLE の UUID は sh-config と対になっているので変えない。
//!
//! 起動時のボタンで動作モードが決まる:
//!
//! | 起動時に押すボタン | モード |
//! |---|---|
//! | D6 または D7（ボタン 0 / 1） | 設定モード: "SH-CONF" として広告し、sh-config から設定を受け取る |
//! | D8（ボタン 2） | ペアリングモード: 新しい相手を待つ。ペアリングに成功したら、そちらに乗り換える |
//! | なし | 通常モード: "SH-CON2" という BLE キーボードとして動く |
//!
//! BLE スタックは Nordic の SoftDevice S140 v7.3.0（Bluetooth SIG 認証済み、QDID 138767）。
//! S140 はアプリとは別のバイナリとしてフラッシュの 0x1000–0x27000 に置かれ、
//! このファームウェアは nrf-softdevice crate 経由で S140 の API（SVC 呼び出し）を使う。
//!
//! 構成:
//!   main ─┬─ softdevice_task … SoftDevice からのイベントを処理する。常に回しておく
//!         ├─ measure_task    … 5 秒ごとに ADC で電池電圧を測定する
//!         ├─ led_task        … 状態に応じて RGB LED を点滅させる
//!         ├─ (通常) input_task / persist_task / keyboard::run
//!         └─ (設定) save_task / config_mode::run
#![no_std]
#![no_main]

mod battery;
mod ble;
mod bond;
mod config_mode;
mod hid;
mod imu;
mod input;
mod keyboard;
mod led;
mod storage;

use defmt::{info, unwrap};
use embassy_executor::Spawner;
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::interrupt::{self, InterruptExt, Priority};
use embassy_nrf::{bind_interrupts, saadc};
use defmt::warn;
use embassy_sync::mutex::Mutex;
use nrf_softdevice::Softdevice;
use shared::bond_record::SERIALIZED_MAX;
use shared::config::{Config, KeypadId, MAX_CONFIG_SIZE};
use static_cell::StaticCell;
use defmt_rtt as _;

use storage::{Key, SharedStorage, Storage};

/// この基板で受け付ける設定のキーパッド ID（sh-config の keypads.ts と同じ）
pub const VALID_KEYPADS: &[KeypadId] = &[
    KeypadId::ShControllerNrf52XiaoR,
    KeypadId::ShControllerNrf52XiaoL,
    KeypadId::ShControllerNrf52XiaoSenseR,
    KeypadId::ShControllerNrf52XiaoSenseL,
];

#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
enum Mode {
    Keyboard,
    Pairing,
    Config,
}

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
    info!("boot: fw-xiao-nrf v{}", ble::FIRMWARE_VERSION);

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

    // ---- 起動モード ----
    let buttons = input::DirectButtons::new(p.P1_11, p.P1_12, p.P1_13);
    // プルアップが効くまで少し待ってから読む
    embassy_time::Timer::after_millis(10).await;
    let mode = if buttons.is_pressed(0) || buttons.is_pressed(1) {
        Mode::Config
    } else if buttons.is_pressed(2) {
        Mode::Pairing
    } else {
        Mode::Keyboard
    };
    info!("mode: {}", mode);

    // ---- BLE（SoftDevice S140）----
    let sd = Softdevice::enable(&ble::softdevice_config());

    if mode == Mode::Config {
        ble::set_random_address(sd);
        info!("address = {:?}", nrf_softdevice::ble::get_address(sd));
        ble::set_device_name(sd, "SH-CONF");
        static SERVER: StaticCell<config_mode::ConfigServer> = StaticCell::new();
        let server = SERVER.init(unwrap!(config_mode::ConfigServer::new(sd)));
        spawner.spawn(unwrap!(softdevice_task(sd)));

        let storage = init_storage(sd).await;
        let mut buf = [0u8; MAX_CONFIG_SIZE];
        if let Some(len) = storage.lock().await.load(Key::Config, &mut buf).await {
            server.set_current(sd, &buf[..len]);
        }
        spawner.spawn(unwrap!(config_mode::save_task(storage)));
        config_mode::run(sd, server).await;
    }

    ble::set_device_name(sd, keyboard::DEVICE_NAME);
    static SERVER: StaticCell<hid::KeyboardServer> = StaticCell::new();
    let server = SERVER.init(unwrap!(hid::KeyboardServer::new(sd)));
    spawner.spawn(unwrap!(softdevice_task(sd)));

    let storage = init_storage(sd).await;

    // 設定（なければ既定値: ボタン 0〜2 = a / b / c）
    static CONFIG: StaticCell<Config> = StaticCell::new();
    let config = {
        let mut buf = [0u8; MAX_CONFIG_SIZE];
        let loaded = storage.lock().await.load(Key::Config, &mut buf).await;
        let parsed = loaded.map(|len| Config::parse(&buf[..len], VALID_KEYPADS));
        match parsed {
            Some(Ok(config)) => config,
            Some(Err(e)) => {
                warn!("saved config is invalid ({}), using default", e);
                Config::default_for(KeypadId::ShControllerNrf52XiaoL)
            }
            None => {
                info!("no saved config, using default");
                Config::default_for(KeypadId::ShControllerNrf52XiaoL)
            }
        }
    };
    let config = CONFIG.init(config);
    info!("config: {}", config);

    // ペアリング情報
    static BONDER: StaticCell<bond::Bonder> = StaticCell::new();
    let bond = if mode == Mode::Pairing {
        // 前の相手は、新しい相手とのペアリングに成功したときに上書きする
        info!("pairing mode: wait for a new peer");
        None
    } else {
        let mut buf = [0u8; SERIALIZED_MAX];
        let len = storage.lock().await.load(Key::Bond, &mut buf).await;
        len.and_then(|len| bond::Bond::load(&buf[..len]))
    };
    // 名乗るアドレス。相手はペアリングしたときのアドレスを探すので、覚えている相手がいれば同じものを使う
    match &bond {
        Some(bond) => {
            if let Some(addr) = bond.own_addr() {
                nrf_softdevice::ble::set_address(sd, &addr);
            }
        }
        None => ble::set_random_address(sd),
    }
    let own_addr = nrf_softdevice::ble::get_address(sd);
    info!("address = {:?}", own_addr);
    let bonder = BONDER.init(bond::Bonder::new(bond, own_addr));
    spawner.spawn(unwrap!(bond::persist_task(bonder, storage)));

    // 入力
    let reader = input::InputReader::new(buttons, p.TWISPI0, p.P0_04, p.P0_05);
    interrupt::TWISPI0.set_priority(Priority::P3);
    // ジャイロは設定で使っているときだけ動かす（Sense ではない XIAO では P1.08 を触らないため）
    let imu = if config.needs_sensor_input() {
        let imu = imu::Imu::new(p.TWISPI1, p.P0_07, p.P0_27, p.P1_08).await;
        interrupt::TWISPI1.set_priority(Priority::P3);
        imu
    } else {
        None
    };
    spawner.spawn(unwrap!(keyboard::input_task(reader, imu, config)));

    keyboard::run(sd, server, bonder).await;
}

/// フラッシュのキー・値ストアを用意する（SoftDevice が動き始めてから呼ぶこと）
async fn init_storage(sd: &'static Softdevice) -> &'static SharedStorage {
    static STORAGE: StaticCell<SharedStorage> = StaticCell::new();
    STORAGE.init(Mutex::new(Storage::open(sd).await))
}
