//! HID over GATT（BLE キーボード）。通常モードで使う。
//!
//! HID サービスの各キャラクタリスティックは暗号化された接続でだけ読み書きできるようにする
//! （HID over GATT Profile の要件）。PC やスマホは最初に読みに来た時点でペアリングを始める。

use defmt::{info, warn};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::Timer;
use nrf_softdevice::ble::gatt_server::builder::ServiceBuilder;
use nrf_softdevice::ble::gatt_server::characteristic::{Attribute, Metadata, Properties};
use nrf_softdevice::ble::gatt_server::{self, NotifyValueError, RegisterError, WriteOp};
use nrf_softdevice::ble::{Connection, SecurityMode, Uuid};
use nrf_softdevice::{RawError, Softdevice};
use shared::config::KeyboardValue;

use crate::ble::{self, DeviceStatusService};

/// 送信待ちのキー。入力処理タスクが積み、接続中の送信処理が取り出す
pub static KEYS: Channel<CriticalSectionRawMutex, KeyboardValue, 32> = Channel::new();

const KEYBOARD_REPORT_ID: u8 = 1;

/// キーボード 1 つ分のレポートディスクリプタ（ブートキーボードと同じ 8 バイトのレポート + LED 出力）
#[rustfmt::skip]
const REPORT_MAP: &[u8] = &[
    0x05, 0x01,       // Usage Page (Generic Desktop)
    0x09, 0x06,       // Usage (Keyboard)
    0xa1, 0x01,       // Collection (Application)
    0x85, KEYBOARD_REPORT_ID, //   Report ID (1)
    0x05, 0x07,       //   Usage Page (Keyboard/Keypad)
    0x19, 0xe0,       //   Usage Minimum (Left Control)
    0x29, 0xe7,       //   Usage Maximum (Right GUI)
    0x15, 0x00,       //   Logical Minimum (0)
    0x25, 0x01,       //   Logical Maximum (1)
    0x75, 0x01,       //   Report Size (1)
    0x95, 0x08,       //   Report Count (8)
    0x81, 0x02,       //   Input (Data, Variable, Absolute) ; 修飾キー
    0x95, 0x01,       //   Report Count (1)
    0x75, 0x08,       //   Report Size (8)
    0x81, 0x01,       //   Input (Constant) ; 予約
    0x95, 0x05,       //   Report Count (5)
    0x75, 0x01,       //   Report Size (1)
    0x05, 0x08,       //   Usage Page (LEDs)
    0x19, 0x01,       //   Usage Minimum (Num Lock)
    0x29, 0x05,       //   Usage Maximum (Kana)
    0x91, 0x02,       //   Output (Data, Variable, Absolute) ; LED
    0x95, 0x01,       //   Report Count (1)
    0x75, 0x03,       //   Report Size (3)
    0x91, 0x01,       //   Output (Constant) ; 余り
    0x95, 0x06,       //   Report Count (6)
    0x75, 0x08,       //   Report Size (8)
    0x15, 0x00,       //   Logical Minimum (0)
    0x26, 0xff, 0x00, //   Logical Maximum (255)
    0x05, 0x07,       //   Usage Page (Keyboard/Keypad)
    0x19, 0x00,       //   Usage Minimum (0)
    0x29, 0xff,       //   Usage Maximum (255)
    0x81, 0x00,       //   Input (Data, Array) ; キー 6 個
    0xc0,             // End Collection
];

pub struct HidService {
    input_report: u16,
    input_cccd: u16,
    output_report: u16,
    protocol_mode: u16,
    control_point: u16,
}

impl HidService {
    pub fn new(sd: &mut Softdevice) -> Result<Self, RegisterError> {
        let encrypted = SecurityMode::JustWorks;
        let mut sb = ServiceBuilder::new(sd, Uuid::new_16(0x1812))?;

        // HID Information: bcdHID 1.11, 国コードなし, フラグ（RemoteWake | NormallyConnectable）
        sb.add_characteristic(
            Uuid::new_16(0x2a4a),
            Attribute::new([0x11u8, 0x01, 0x00, 0x03]).security(encrypted),
            Metadata::new(Properties::new().read()),
        )?
        .build();

        sb.add_characteristic(
            Uuid::new_16(0x2a4b),
            Attribute::new(REPORT_MAP).security(encrypted),
            Metadata::new(Properties::new().read()),
        )?
        .build();

        let control_point = sb
            .add_characteristic(
                Uuid::new_16(0x2a4c),
                Attribute::new([0u8]).security(encrypted),
                Metadata::new(Properties::new().write_without_response()),
            )?
            .build();

        // Protocol Mode: 1 = Report Protocol
        let protocol_mode = sb
            .add_characteristic(
                Uuid::new_16(0x2a4e),
                Attribute::new([1u8]).security(encrypted),
                Metadata::new(Properties::new().read().write_without_response()),
            )?
            .build();

        // 入力レポート（キーボード → ホスト）
        let mut input = sb.add_characteristic(
            Uuid::new_16(0x2a4d),
            Attribute::new([0u8; 8]).security(encrypted),
            Metadata::new(Properties::new().read().notify()).security(encrypted),
        )?;
        // Report Reference: レポート ID, 種別（1 = Input）
        input.add_descriptor(Uuid::new_16(0x2908), Attribute::new([KEYBOARD_REPORT_ID, 1u8]).security(encrypted))?;
        let input = input.build();

        // 出力レポート（ホスト → キーボード、Caps Lock などの LED）
        let mut output = sb.add_characteristic(
            Uuid::new_16(0x2a4d),
            Attribute::new([0u8; 1]).security(encrypted),
            Metadata::new(Properties::new().read().write().write_without_response()),
        )?;
        output.add_descriptor(Uuid::new_16(0x2908), Attribute::new([KEYBOARD_REPORT_ID, 2u8]).security(encrypted))?;
        let output = output.build();

        sb.build();

        Ok(Self {
            input_report: input.value_handle,
            input_cccd: input.cccd_handle,
            output_report: output.value_handle,
            protocol_mode: protocol_mode.value_handle,
            control_point: control_point.value_handle,
        })
    }

    fn handle_write(&self, handle: u16, data: &[u8]) {
        if handle == self.input_cccd {
            info!("[hid] input report notify: {}", data.first().is_some_and(|v| v & 0x01 != 0));
        } else if handle == self.output_report {
            info!("[hid] output report (LED): {=[u8]:x}", data);
        } else if handle == self.protocol_mode {
            info!("[hid] protocol mode: {=[u8]}", data);
        } else if handle == self.control_point {
            // 0 = Suspend, 1 = Exit Suspend
            info!("[hid] control point: {=[u8]}", data);
        }
    }

    fn send(&self, conn: &Connection, key: KeyboardValue) -> Result<(), NotifyValueError> {
        let report = [key.modifier, 0, key.key_code, 0, 0, 0, 0, 0];
        gatt_server::notify_value(conn, self.input_report, &report)
    }
}

pub struct KeyboardServer {
    pub status: DeviceStatusService,
    pub hid: HidService,
}

impl KeyboardServer {
    pub fn new(sd: &mut Softdevice) -> Result<Self, RegisterError> {
        ble::add_device_information_service(sd)?;
        let hid = HidService::new(sd)?;
        let status = DeviceStatusService::new(sd)?;
        Ok(Self { status, hid })
    }

    /// 接続中、送信待ちのキーを順に送る。切断されたら戻る
    pub async fn send_keys(&self, conn: &Connection) {
        loop {
            let key = KEYS.receive().await;
            loop {
                match self.hid.send(conn, key) {
                    Ok(()) => break,
                    // SoftDevice の送信キューがいっぱい。少し待って送り直す
                    Err(NotifyValueError::Raw(RawError::Resources)) => Timer::after_millis(5).await,
                    Err(NotifyValueError::Disconnected) => return,
                    Err(e) => {
                        // 通知が購読されていない（ペアリング前など）。このキーは捨てる
                        warn!("[hid] key dropped: {}", e);
                        break;
                    }
                }
            }
        }
    }
}

impl gatt_server::Server for KeyboardServer {
    type Event = ();

    fn on_write(&self, _conn: &Connection, handle: u16, _op: WriteOp, _offset: usize, data: &[u8]) -> Option<()> {
        self.hid.handle_write(handle, data);
        self.status.handle_write(handle, data);
        None
    }
}
