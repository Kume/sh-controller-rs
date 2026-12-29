//! XIAO RP2040 版 SH-CONTROLLER（USB キーボード）
//!
//! fuzzilia/sh-controller-xiao-rp2040（C++ / pico-sdk + TinyUSB 版）の移植。設定用の HID レポートの中身・
//! 設定の保存場所と形式は C++ 版と同じで、C++ 版で書き込んだ設定もそのまま使える。
//! USB の構成は C++ 版と違い、キーボードと設定用を別のインターフェースに分けている（usb.rs）。
//!
//! 構成:
//!   main ─┬─ usb::start    … USB の列挙、HID レポートの送受信（usb.rs）
//!         ├─ config_task   … sh-config からの設定用レポートを処理し、設定をフラッシュに保存する
//!         └─ input_task    … 10ms ごとにボタンとスティックを読み、キーに変換して送信待ちに積む
#![no_std]
#![no_main]

mod input;
mod led;
mod storage;
mod usb;

use core::fmt::Write as _;

use defmt::{info, unwrap, warn};
use embassy_executor::Spawner;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Ticker};
use shared::config::Config;
use shared::config_dump::ConfigDump;
use shared::controller::{Controller, KeyQueue};
use shared::params::Params;
use shared::hid_config::{
    self, DUMP_BLOCK_SIZE, DataOutcome, MAX_DUMP_BLOCK, Request, SettingReply, SettingsReceiver,
};
use static_cell::StaticCell;
use defmt_rtt as _;

use input::{DirectButtons, InputReader};
use storage::{Storage, VALID_KEYPADS};

pub const FIRMWARE_VERSION: &str = env!("FW_VERSION");

/// 入力を読む周期。C++ 版 RP2040 のメインループ（10ms 待ち）と同じ
const TICK: Duration = Duration::from_millis(10);

/// 入力処理のパラメータ
///
/// Rust メモ: `cfg!(feature = "…")` は、そのフィーチャーを付けてビルドしたかどうかをコンパイル時に true / false にする。
const PARAMS: Params = if cfg!(feature = "tilt50") { Params::TILT50 } else { Params::DEFAULT };

/// 新しく保存された設定（config_task → input_task）
///
/// Rust メモ: `Signal` は「最新の値を 1 つだけ置いておける箱」。受け取る側が取り出すまで、
/// 後から来た値で上書きされる。
static NEW_CONFIG: Signal<CriticalSectionRawMutex, Config> = Signal::new();

/// Rust の panic: ログを出して赤 LED を点滅させ続ける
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

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("boot: fw-xiao-rp2040 v{}", FIRMWARE_VERSION);

    // ---- LED: C++ 版と同じく消したまま（異常停止したときだけ赤が点滅する）----
    // ピンの設定を保つため、main が終わっても消えない static に置いておく
    static LEDS: StaticCell<led::Leds> = StaticCell::new();
    LEDS.init(led::Leds::new(p.PIN_17, p.PIN_16, p.PIN_25));

    // ---- フラッシュ: シリアル番号と保存済みの設定 ----
    let mut storage = Storage::new(p.FLASH);
    static SERIAL: StaticCell<heapless::String<16>> = StaticCell::new();
    let serial = SERIAL.init(hex_upper(&storage.unique_id()));
    info!("serial = {}", serial.as_str());
    let config = storage.load_config();
    info!("config: {}", config);

    // ---- USB ----
    usb::start(&spawner, p.USB, serial.as_str());

    // ---- 設定の受け付け ----
    spawner.spawn(unwrap!(config_task(storage, config.clone())));

    // ---- 入力 ----
    let buttons = DirectButtons::new(p.PIN_0, p.PIN_1, p.PIN_2);
    let reader = InputReader::new(buttons, p.I2C1, p.PIN_6, p.PIN_7);
    spawner.spawn(unwrap!(input_task(reader, config)));
}

/// バイト列を大文字の 16 進文字列にする（pico-sdk の `pico_get_unique_board_id_string` と同じ表記）
fn hex_upper(bytes: &[u8; 8]) -> heapless::String<16> {
    let mut s = heapless::String::new();
    for b in bytes {
        // 16 文字ちょうどなので溢れない
        let _ = write!(s, "{:02X}", b);
    }
    s
}

/// ボタン・スティックを読み、キーに変換して送信待ちに積む
#[embassy_executor::task]
async fn input_task(mut reader: InputReader, mut config: Config) -> ! {
    let mut controller = Controller::with_params(PARAMS);
    let mut queue = KeyQueue::new();
    let mut ticker = Ticker::every(TICK);
    let mut dropping = false;
    loop {
        ticker.next().await;
        // 設定が書き換えられたら、C++ 版と同じく処理の状態も作り直す
        if let Some(new_config) = NEW_CONFIG.try_take() {
            info!("config updated: {}", new_config);
            config = new_config;
            controller = Controller::with_params(PARAMS);
        }
        let inputs = reader.read().await;
        // RP2040 版にはジャイロが無い（ジャイロ付きの設定は受け付けていない）
        controller.tick(&config, &inputs, &[], &mut queue);
        while let Some(key) = queue.pop_front() {
            let sent = usb::KEYS.try_send(key).is_ok();
            if !sent && !dropping {
                // PC がスリープ中なのに押され続けたなど。古いキーを溜め込むより捨てる
                warn!("key queue full, dropping keys");
            }
            dropping = !sent;
        }
    }
}

/// sh-config からの設定用レポート（ID 0x66）を処理する
#[embassy_executor::task]
async fn config_task(mut storage: Storage, mut current: Config) -> ! {
    // DumpFlash の 4KB 分の文字列（1 行 49 文字 × 256 行 ≒ 12.6KB）が収まる大きさ
    static TEXT: StaticCell<heapless::String<16384>> = StaticCell::new();
    static DUMP: StaticCell<[u8; DUMP_BLOCK_SIZE]> = StaticCell::new();
    static RECEIVER: StaticCell<SettingsReceiver> = StaticCell::new();
    let text = TEXT.init(heapless::String::new());
    let dump = DUMP.init([0; DUMP_BLOCK_SIZE]);
    let receiver = RECEIVER.init(SettingsReceiver::new());

    loop {
        let raw = usb::OUT_REPORTS.receive().await;
        let Some(request) = Request::parse(&raw) else { continue };
        match request {
            Request::Echo(body) => usb::send_reply(hid_config::echo_reply(&body)).await,
            Request::ShowSettings => {
                text.clear();
                // 文字列が長すぎて入りきらなかった分は捨てる（設定は最大 512 バイトなので実際には収まる）
                let _ = write!(text, "{}", ConfigDump(&current));
                usb::send_debug_message(text.as_bytes()).await;
            }
            Request::DumpFlash { block } => {
                text.clear();
                if block > MAX_DUMP_BLOCK {
                    let _ = hid_config::write_invalid_block(text, block);
                } else if storage.read(block as u32 * DUMP_BLOCK_SIZE as u32, dump) {
                    let _ = hid_config::write_flash_dump(text, block, dump);
                } else {
                    let _ = writeln!(text, "Flash read failed. {}", block);
                }
                usb::send_debug_message(text.as_bytes()).await;
            }
            Request::SaveSettingsHeader { size } => {
                usb::send_reply(hid_config::save_reply(receiver.header(size), 0)).await;
            }
            Request::SaveSettingsData { sequence, chunk } => {
                let reply = match receiver.data(sequence, &chunk) {
                    DataOutcome::Reply(reply) => hid_config::save_reply(reply, 0),
                    DataOutcome::Complete(len) => {
                        let data = &receiver.data_buffer()[..len];
                        match Config::parse(data, VALID_KEYPADS) {
                            Err(e) => {
                                warn!("received config is invalid ({})", e);
                                hid_config::save_reply(SettingReply::InvalidSetting, hid_config::config_error_code(e))
                            }
                            Ok(config) => match storage.save_config(data) {
                                Ok(()) => {
                                    info!("config saved ({} bytes)", len);
                                    current = config.clone();
                                    NEW_CONFIG.signal(config);
                                    hid_config::save_reply(SettingReply::Complete, 0)
                                }
                                Err(e) => {
                                    warn!("config save failed ({})", e);
                                    hid_config::save_reply(SettingReply::Unknown, 0)
                                }
                            },
                        }
                    }
                };
                usb::send_reply(reply).await;
            }
        }
    }
}
