//! USB HID（キーボード + 設定用レポート）。
//!
//! C++ 版は 1 つの HID インターフェースにキーボードと設定用レポートを同居させていたが、ここでは 2 つに分けている。
//! 1 つに同居した構成では、iPad でキーボードとして入力できなかったため（分けると入力できることを実機で確認）。
//!
//! | 番号 | 用途 | レポート ID | エンドポイント |
//! |---|---|---|---|
//! | 0 | キーボード（Boot キーボード対応） | なし | IN |
//! | 1 | sh-config からの設定用 | 0x66 | IN / OUT |
//!
//! 次の値は C++ 版（`usb_descriptors.c`、TinyUSB）と同じ。**変えない。**
//!
//! - VID 0xCAFE / PID 0x4004（sh-config は `vendorId: 0xcafe` で探す）
//! - 製造者 "SH-Con"、製品 "SH-Controller v2"、シリアル番号 = フラッシュの固有 ID（16 進 16 文字）
//! - 設定用レポートの ID（0x66）・大きさ（20 バイト）・中身
//!
//! bcdDevice（デバイスのバージョン番号）は C++ 版の 0x0100 から 0x0200 に上げている。構成が変わったことを
//! OS に伝え、覚えている古い構成を使われにくくするため。
//!
//! タスク構成:
//!   usb_task         … USB の列挙と制御転送（embassy-usb の UsbDevice::run）
//!   keyboard_in_task … [`KEYS`]（キー入力）をキーボードの IN レポートで送る
//!   config_out_task  … ホストからの設定用レポートを [`OUT_REPORTS`] に流す
//!   config_in_task   … [`REPLIES`]（設定用の応答）を設定用の IN レポートで送る

use defmt::{info, unwrap, warn};
use embassy_executor::Spawner;
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Driver, InterruptHandler};
use embassy_rp::{Peri, bind_interrupts};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_usb::class::hid::{
    self, HidBootProtocol, HidProtocolMode, HidReader, HidReaderWriter, HidSubclass, HidWriter, ReportId,
    RequestHandler,
};
use embassy_usb::control::OutResponse;
use embassy_usb::{Builder, Handler, UsbDevice, UsbVersion};
use shared::config::KeyboardValue;
use shared::hid_config::{self, REPORT_ID, REPORT_SIZE, Report};
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

type UsbDriver = Driver<'static, USB>;

/// TinyUSB のテスト用 VID。C++ 版と同じ（sh-config がこの値で探す）
pub const VID: u16 = 0xCAFE;
/// TinyUSB の自動計算（0x4000 | HID のビット）で C++ 版についていた値
pub const PID: u16 = 0x4004;

/// デバイスのバージョン番号（BCD。0x0200 = 2.00）。USB の構成を変えたら上げる
const DEVICE_RELEASE: u16 = 0x0200;

/// キーボードのレポートの大きさ: [修飾キー, 予約, キー 1〜6]。Boot プロトコルで決められた形と同じ
const KEYBOARD_REPORT_SIZE: usize = 8;
/// 設定用エンドポイントの最大パケットサイズ。C++ 版の `CFG_TUD_HID_EP_BUFSIZE`（0x32）と同じ
const CONFIG_MAX_PACKET_SIZE: u16 = 50;
/// ホストが IN / OUT を見に来る周期 [ms]（C++ 版と同じ）
const POLL_MS: u8 = 5;

/// キーボードの HID レポート記述子。
/// C++ 版（TinyUSB の TUD_HID_REPORT_DESC_KEYBOARD）からレポート ID を除いたもの
#[rustfmt::skip]
const KEYBOARD_REPORT_DESCRIPTOR: [u8; 65] = [
    0x05, 0x01,       // Usage Page (Generic Desktop)
    0x09, 0x06,       // Usage (Keyboard)
    0xa1, 0x01,       // Collection (Application)
    0x05, 0x07,       //   Usage Page (Keyboard)
    0x19, 0xe0,       //   Usage Minimum (Left Control)
    0x29, 0xe7,       //   Usage Maximum (Right GUI)
    0x15, 0x00,       //   Logical Minimum (0)
    0x25, 0x01,       //   Logical Maximum (1)
    0x95, 0x08,       //   Report Count (8)
    0x75, 0x01,       //   Report Size (1)
    0x81, 0x02,       //   Input (Data, Variable, Absolute)   修飾キー 8 bit
    0x95, 0x01,       //   Report Count (1)
    0x75, 0x08,       //   Report Size (8)
    0x81, 0x01,       //   Input (Constant)                   予約 1 バイト
    0x05, 0x08,       //   Usage Page (LED)
    0x19, 0x01,       //   Usage Minimum (Num Lock)
    0x29, 0x05,       //   Usage Maximum (Kana)
    0x95, 0x05,       //   Report Count (5)
    0x75, 0x01,       //   Report Size (1)
    0x91, 0x02,       //   Output (Data, Variable, Absolute)  LED 5 bit
    0x95, 0x01,       //   Report Count (1)
    0x75, 0x03,       //   Report Size (3)
    0x91, 0x01,       //   Output (Constant)                  LED の埋め草 3 bit
    0x05, 0x07,       //   Usage Page (Keyboard)
    0x19, 0x00,       //   Usage Minimum (0)
    0x2a, 0xff, 0x00, //   Usage Maximum (255)
    0x15, 0x00,       //   Logical Minimum (0)
    0x26, 0xff, 0x00, //   Logical Maximum (255)
    0x95, 0x06,       //   Report Count (6)
    0x75, 0x08,       //   Report Size (8)
    0x81, 0x00,       //   Input (Data, Array, Absolute)      キーコード 6 個
    0xc0,             // End Collection
];

/// 設定用の HID レポート記述子（レポート ID 0x66、入出力とも 20 バイト）。
///
/// C++ 版は Gamepad のコレクションの中に置いていたが、ゲームパッドと間違われないよう Vendor 定義にしている。
/// sh-config はレポート ID だけを見るので、この違いは影響しないはず。
#[rustfmt::skip]
const CONFIG_REPORT_DESCRIPTOR: [u8; 26] = [
    0x06, 0x00, 0xff, // Usage Page (Vendor 0xFF00)
    0x09, 0x01,       // Usage (0x01)
    0xa1, 0x01,       // Collection (Application)
    0x85, 0x66,       //   Report ID (0x66)
    0x09, 0x66,       //   Usage (0x66)
    0x75, 0x08,       //   Report Size (8)
    0x95, 0x14,       //   Report Count (20)
    0x91, 0x02,       //   Output (Data, Variable, Absolute)  設定の書き込み用
    0x09, 0x66,       //   Usage (0x66)
    0x75, 0x08,       //   Report Size (8)
    0x95, 0x14,       //   Report Count (20)
    0x81, 0x02,       //   Input (Data, Variable, Absolute)   応答・デバッグ出力用
    0xc0,             // End Collection
];

/// 送信待ちのキー（入力処理タスク → keyboard_in_task）
pub static KEYS: Channel<CriticalSectionRawMutex, KeyboardValue, 32> = Channel::new();
/// 送信待ちの設定用の応答（設定処理タスク → config_in_task）
pub static REPLIES: Channel<CriticalSectionRawMutex, Report, 4> = Channel::new();
/// ホストから届いた OUT レポート（先頭のレポート ID を含む 21 バイト）
pub static OUT_REPORTS: Channel<CriticalSectionRawMutex, [u8; REPORT_SIZE + 1], 4> = Channel::new();

/// USB を初期化してタスクを起動する
pub fn start(spawner: &Spawner, usb: Peri<'static, USB>, serial: &'static str) {
    let driver = Driver::new(usb, Irqs);

    let mut config = embassy_usb::Config::new(VID, PID);
    config.manufacturer = Some("SH-Con");
    config.product = Some("SH-Controller v2");
    config.serial_number = Some(serial);
    config.device_release = DEVICE_RELEASE;
    config.bcd_usb = UsbVersion::Two;
    config.max_power = 100;
    // 複合デバイス（IAD）にはしない。デバイスクラス 0 = インターフェースごとにクラスを決める
    config.composite_with_iads = false;
    config.device_class = 0x00;
    config.device_sub_class = 0x00;
    config.device_protocol = 0x00;

    // Rust メモ: embassy-usb は記述子などのバッファを「プログラムが終わるまで生きる」参照（'static）で求める。
    // StaticCell は一度だけ初期化できる static 変数で、init() でその 'static な参照を取り出せる。
    static CONFIG_DESC: StaticCell<[u8; 128]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 16]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static KEYBOARD_STATE: StaticCell<hid::State> = StaticCell::new();
    static CONFIG_STATE: StaticCell<hid::State> = StaticCell::new();
    static DEVICE_HANDLER: StaticCell<DeviceHandler> = StaticCell::new();
    static KEYBOARD_HANDLER: StaticCell<KeyboardRequests> = StaticCell::new();
    static CONFIG_HANDLER: StaticCell<ForwardOutReports> = StaticCell::new();

    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 128]),
        BOS_DESC.init([0; 16]),
        &mut [], // Microsoft OS 記述子は使わない
        CONTROL_BUF.init([0; 64]),
    );
    builder.handler(DEVICE_HANDLER.init(DeviceHandler));

    // インターフェースの番号は作った順につく。キーボードを 0 にする（Boot キーボードを使うホスト向けの慣例）
    let keyboard_config = hid::Config {
        report_descriptor: &KEYBOARD_REPORT_DESCRIPTOR,
        request_handler: Some(KEYBOARD_HANDLER.init(KeyboardRequests { protocol: HidProtocolMode::Report })),
        poll_ms: POLL_MS,
        max_packet_size: KEYBOARD_REPORT_SIZE as u16,
        hid_subclass: HidSubclass::Boot,
        hid_boot_protocol: HidBootProtocol::Keyboard,
    };
    let keyboard = KeyboardWriter::new(&mut builder, KEYBOARD_STATE.init(hid::State::new()), keyboard_config);

    let config_config = hid::Config {
        report_descriptor: &CONFIG_REPORT_DESCRIPTOR,
        // 制御転送の SET_REPORT で送られてきた場合も、割り込み OUT と同じ処理に流す
        request_handler: Some(CONFIG_HANDLER.init(ForwardOutReports)),
        poll_ms: POLL_MS,
        max_packet_size: CONFIG_MAX_PACKET_SIZE,
        hid_subclass: HidSubclass::No,
        hid_boot_protocol: HidBootProtocol::None,
    };
    let config_hid =
        HidReaderWriter::<_, 64, 32>::new(&mut builder, CONFIG_STATE.init(hid::State::new()), config_config);
    let (config_reader, config_writer) = config_hid.split();

    let usb = builder.build();
    spawner.spawn(unwrap!(usb_task(usb)));
    spawner.spawn(unwrap!(keyboard_in_task(keyboard)));
    spawner.spawn(unwrap!(config_out_task(config_reader)));
    spawner.spawn(unwrap!(config_in_task(config_writer)));
}

/// Rust メモ: 最後の数字は「レポートの最大の大きさ」。`<…, 8>` のように型の一部として数値を渡せる（const ジェネリクス）。
/// ここをレポートと同じ 8 にしておかないと、embassy-usb が毎回、余分な空パケットを後ろに送る。
type KeyboardWriter = HidWriter<'static, UsbDriver, KEYBOARD_REPORT_SIZE>;

#[embassy_executor::task]
async fn usb_task(mut usb: UsbDevice<'static, UsbDriver>) -> ! {
    usb.run().await
}

#[embassy_executor::task]
async fn keyboard_in_task(mut writer: KeyboardWriter) -> ! {
    loop {
        // PC に認識されるまで待つ。認識される前に押したキーは送らない（意図しない入力になるため）
        writer.ready().await;
        KEYS.clear();

        loop {
            let key = KEYS.receive().await;
            // [修飾キー, 予約, キー 1〜6]。キーは 1 つだけ使う（C++ 版と同じ）
            let report: [u8; KEYBOARD_REPORT_SIZE] = [key.modifier, 0, key.key_code, 0, 0, 0, 0, 0];
            // PC がスリープ中は、PC が起きて読みに来るまでここで待つ（キーは送信待ちに残る）
            if let Err(e) = writer.write(&report).await {
                warn!("keyboard: write failed ({})", e);
                break;
            }
        }
    }
}

#[embassy_executor::task]
async fn config_out_task(reader: HidReader<'static, UsbDriver, 64>) -> ! {
    reader.run(true, &mut ForwardOutReports).await
}

#[embassy_executor::task]
async fn config_in_task(mut writer: HidWriter<'static, UsbDriver, 32>) -> ! {
    let mut buf = [0u8; REPORT_SIZE + 1];
    buf[0] = REPORT_ID;
    loop {
        writer.ready().await;
        loop {
            buf[1..].copy_from_slice(&REPLIES.receive().await);
            if let Err(e) = writer.write(&buf).await {
                warn!("config: write failed ({})", e);
                break;
            }
        }
    }
}

/// キーボードのインターフェースへの制御要求
struct KeyboardRequests {
    protocol: HidProtocolMode,
}

impl RequestHandler for KeyboardRequests {
    /// Caps Lock などの LED の状態。使わないので受け取るだけ
    fn set_report(&mut self, _id: ReportId, _data: &[u8]) -> OutResponse {
        OutResponse::Accepted
    }

    fn get_protocol(&self) -> HidProtocolMode {
        self.protocol
    }

    /// Boot と Report のどちらに切り替えられても、送るレポートの形は同じ 8 バイトなので、覚えておくだけでよい
    fn set_protocol(&mut self, protocol: HidProtocolMode) -> OutResponse {
        self.protocol = protocol;
        OutResponse::Accepted
    }
}

/// OUT レポートを設定処理タスクへ渡す
struct ForwardOutReports;

impl RequestHandler for ForwardOutReports {
    fn set_report(&mut self, id: ReportId, data: &[u8]) -> OutResponse {
        // 大きさが合うもの（設定用レポート）だけを渡す
        if let Ok(report) = <[u8; REPORT_SIZE + 1]>::try_from(data) {
            if OUT_REPORTS.try_send(report).is_err() {
                warn!("hid: out report dropped (queue full)");
            }
        } else if matches!(id, ReportId::Out(REPORT_ID)) {
            warn!("hid: unexpected report size {}", data.len());
        }
        OutResponse::Accepted
    }
}

/// USB の状態をログに出す
struct DeviceHandler;

impl Handler for DeviceHandler {
    fn configured(&mut self, configured: bool) {
        info!("usb: configured = {}", configured);
    }

    fn suspended(&mut self, suspended: bool) {
        info!("usb: suspended = {}", suspended);
    }
}

/// 設定用レポートの応答を送る（DebugMessage のように複数に分かれるものは順番に）
pub async fn send_reply(report: Report) {
    REPLIES.send(report).await;
}

/// 文字列を DebugMessage として送る
pub async fn send_debug_message(message: &[u8]) {
    for report in hid_config::debug_message(message) {
        REPLIES.send(report).await;
    }
}
