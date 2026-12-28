//! USB HID（キーボード + 設定用レポート）。
//!
//! sh-config と既存の利用者の PC から見て C++ 版と同じデバイスに見えるよう、次の値は C++ 版
//! （`usb_descriptors.c`、TinyUSB）と同じにしている。**変えない。**
//!
//! - VID 0xCAFE / PID 0x4004（sh-config は `vendorId: 0xcafe` で探す）
//! - 製造者 "SH-Con"、製品 "SH-Controller v2"、シリアル番号 = フラッシュの固有 ID（16 進 16 文字）
//! - bcdDevice 0x0100、USB 2.0、デバイスクラス 0（インターフェースで決める）
//! - HID インターフェース 1 つ（サブクラス 0・プロトコル 0）、IN / OUT の割り込みエンドポイント、5ms 周期
//! - HID レポート記述子（[`REPORT_DESCRIPTOR`]）
//!
//! 1 つのインターフェースに、キーボード（レポート ID 1）と設定用（レポート ID 0x66、Generic Desktop / Gamepad の
//! コレクションの中の Vendor 0xFF00）の 2 つのトップレベルコレクションがある。WebHID はキーボードには触れないので、
//! 設定用を別のコレクションに置いている。
//!
//! タスク構成:
//!   usb_task    … USB の列挙と制御転送（embassy-usb の UsbDevice::run）
//!   hid_out_task … ホストからの OUT レポートを [`OUT_REPORTS`] に流す
//!   hid_in_task  … [`KEYS`]（キー入力）と [`REPLIES`]（設定用の応答）を IN レポートで送る。
//!                  IN エンドポイントは 1 つなので、送るのはこのタスクだけにまとめている

use defmt::{info, unwrap, warn};
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Driver, InterruptHandler};
use embassy_rp::{Peri, bind_interrupts};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_usb::class::hid::{
    self, HidBootProtocol, HidReader, HidReaderWriter, HidSubclass, HidWriter, ReportId, RequestHandler,
};
use embassy_usb::control::OutResponse;
use embassy_usb::{Builder, Handler, UsbDevice, UsbVersion};
use shared::config::KeyboardValue;
use shared::hid_config::{self, REPORT_ID, REPORT_SIZE, Report};
use static_cell::StaticCell;

use crate::led::{self, LedState};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

type UsbDriver = Driver<'static, USB>;

/// TinyUSB のテスト用 VID。C++ 版と同じ（sh-config がこの値で探す）
pub const VID: u16 = 0xCAFE;
/// TinyUSB の自動計算（0x4000 | HID のビット）で C++ 版についていた値
pub const PID: u16 = 0x4004;

const KEYBOARD_REPORT_ID: u8 = 1;
/// エンドポイントの最大パケットサイズ。C++ 版の `CFG_TUD_HID_EP_BUFSIZE`（0x32）と同じ
const MAX_PACKET_SIZE: u16 = 50;
/// ホストが IN / OUT を見に来る周期 [ms]（C++ 版と同じ）
const POLL_MS: u8 = 5;

/// HID レポート記述子。C++ 版（TinyUSB のマクロ）を展開したバイト列そのもの（95 バイト）
#[rustfmt::skip]
pub const REPORT_DESCRIPTOR: [u8; 95] = [
    // ---- キーボード（TinyUSB の TUD_HID_REPORT_DESC_KEYBOARD、レポート ID 1）----
    0x05, 0x01,       // Usage Page (Generic Desktop)
    0x09, 0x06,       // Usage (Keyboard)
    0xa1, 0x01,       // Collection (Application)
    0x85, 0x01,       //   Report ID (1)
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
    // ---- 設定用（レポート ID 0x66、入出力とも 20 バイト）----
    0x05, 0x01,       // Usage Page (Generic Desktop)
    0x09, 0x05,       // Usage (Gamepad)
    0xa1, 0x01,       // Collection (Application)
    0x06, 0x00, 0xff, //   Usage Page (Vendor 0xFF00)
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

/// 送信待ちのキー（入力処理タスク → hid_in_task）
pub static KEYS: Channel<CriticalSectionRawMutex, KeyboardValue, 32> = Channel::new();
/// 送信待ちの設定用の応答（設定処理タスク → hid_in_task）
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
    config.device_release = 0x0100;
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
    static HID_STATE: StaticCell<hid::State> = StaticCell::new();
    static DEVICE_HANDLER: StaticCell<DeviceHandler> = StaticCell::new();
    static CONTROL_HANDLER: StaticCell<ForwardOutReports> = StaticCell::new();

    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 128]),
        BOS_DESC.init([0; 16]),
        &mut [], // Microsoft OS 記述子は使わない
        CONTROL_BUF.init([0; 64]),
    );
    builder.handler(DEVICE_HANDLER.init(DeviceHandler { configured: false }));

    let hid_config = hid::Config {
        report_descriptor: &REPORT_DESCRIPTOR,
        // 制御転送の SET_REPORT で送られてきた場合も、割り込み OUT と同じ処理に流す
        request_handler: Some(CONTROL_HANDLER.init(ForwardOutReports)),
        poll_ms: POLL_MS,
        max_packet_size: MAX_PACKET_SIZE,
        hid_subclass: HidSubclass::No,
        hid_boot_protocol: HidBootProtocol::None,
    };
    let hid = HidReaderWriter::<_, 64, 32>::new(&mut builder, HID_STATE.init(hid::State::new()), hid_config);
    let (reader, writer) = hid.split();

    let usb = builder.build();
    spawner.spawn(unwrap!(usb_task(usb)));
    spawner.spawn(unwrap!(hid_out_task(reader)));
    spawner.spawn(unwrap!(hid_in_task(writer)));
}

#[embassy_executor::task]
async fn usb_task(mut usb: UsbDevice<'static, UsbDriver>) -> ! {
    usb.run().await
}

#[embassy_executor::task]
async fn hid_out_task(reader: HidReader<'static, UsbDriver, 64>) -> ! {
    reader.run(true, &mut ForwardOutReports).await
}

#[embassy_executor::task]
async fn hid_in_task(mut writer: HidWriter<'static, UsbDriver, 32>) -> ! {
    let mut buf = [0u8; 32];
    loop {
        // PC に認識されるまで待つ。認識される前に押したキーは送らない（意図しない入力になるため）
        writer.ready().await;
        KEYS.clear();

        loop {
            // 設定用の応答を優先する（sh-config は応答を待って次のパケットを送るため）
            let len = match select(REPLIES.receive(), KEYS.receive()).await {
                Either::First(report) => {
                    buf[0] = REPORT_ID;
                    buf[1..=REPORT_SIZE].copy_from_slice(&report);
                    REPORT_SIZE + 1
                }
                Either::Second(key) => {
                    // [レポート ID, 修飾キー, 予約, キー 1〜6]。キーは 1 つだけ使う（C++ 版と同じ）
                    buf[..9].copy_from_slice(&[KEYBOARD_REPORT_ID, key.modifier, 0, key.key_code, 0, 0, 0, 0, 0]);
                    9
                }
            };
            // PC がスリープ中は、PC が起きて読みに来るまでここで待つ（キーは送信待ちに残る）
            if let Err(e) = writer.write(&buf[..len]).await {
                warn!("hid: write failed ({})", e);
                break;
            }
        }
    }
}

/// OUT レポートを設定処理タスクへ渡す
struct ForwardOutReports;

impl RequestHandler for ForwardOutReports {
    fn set_report(&mut self, id: ReportId, data: &[u8]) -> OutResponse {
        // 大きさが合うもの（設定用レポート）だけを渡す。キーボードの LED（2 バイト）などは捨てる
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

/// USB の状態に合わせて LED を変える
struct DeviceHandler {
    configured: bool,
}

impl Handler for DeviceHandler {
    fn reset(&mut self) {
        self.configured = false;
        led::set_state(LedState::Waiting);
    }

    fn configured(&mut self, configured: bool) {
        info!("usb: configured = {}", configured);
        self.configured = configured;
        led::set_state(if configured { LedState::Connected } else { LedState::Waiting });
    }

    fn suspended(&mut self, suspended: bool) {
        led::set_state(match (suspended, self.configured) {
            (true, _) => LedState::Suspended,
            (false, true) => LedState::Connected,
            (false, false) => LedState::Waiting,
        });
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
