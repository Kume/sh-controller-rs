//! 設定モード: sh-config（Web Bluetooth）からキー設定を受け取って保存する。
//!
//! C++ 版（sh-controller-xiao の `KeyConfigService.cpp`）と同じ UUID・同じ形式なので、
//! 今の sh-config からそのまま書き込める。
//!
//! - 設定データ全体を 1 つのキャラクタリスティックに Write する（最大 512 バイト）
//! - MTU を超える長さは Long Write（Prepare Write + Execute Write）で届くので、ここで組み立てる
//! - 解析できない設定は保存しない（C++ 版と同じく、書き込み自体はエラーにならない）
//! - 保存した設定は、通常モードで起動し直したときに反映される

use core::cell::RefCell;

use defmt::{info, unwrap, warn};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use heapless::Vec;
use nrf_softdevice::ble::gatt_server::builder::ServiceBuilder;
use nrf_softdevice::ble::gatt_server::characteristic::{Attribute, Metadata, Properties};
use nrf_softdevice::ble::gatt_server::{self, RegisterError, WriteOp};
use nrf_softdevice::ble::{Connection, Uuid};
use nrf_softdevice::Softdevice;
use shared::config::{Config, MAX_CONFIG_SIZE};
use shared::uuid;

use crate::VALID_KEYPADS;
use crate::ble::{self, DeviceStatusService};
use crate::storage::{Key, SharedStorage};

type ConfigData = Vec<u8, MAX_CONFIG_SIZE>;

/// 受け取った設定データ。保存タスクに渡す
static RECEIVED: Signal<CriticalSectionRawMutex, ConfigData> = Signal::new();

pub struct ConfigServer {
    config_value: u16,
    pub status: DeviceStatusService,
    /// Long Write の組み立て中のデータ
    prepared: RefCell<ConfigData>,
}

impl ConfigServer {
    pub fn new(sd: &mut Softdevice) -> Result<Self, RegisterError> {
        ble::add_device_information_service(sd)?;

        let mut sb = ServiceBuilder::new(sd, Uuid::new_128(&uuid::to_le(uuid::KEY_CONFIG_SERVICE)))?;
        let config = sb
            .add_characteristic(
                Uuid::new_128(&uuid::to_le(uuid::KEY_CONFIG_CHAR)),
                Attribute::new(&[] as &[u8]).variable_len(MAX_CONFIG_SIZE as u16),
                Metadata::new(Properties::new().read().write()),
            )?
            .build();
        sb.build();

        let status = DeviceStatusService::new(sd)?;
        Ok(Self { config_value: config.value_handle, status, prepared: RefCell::new(Vec::new()) })
    }

    /// 保存済みの設定を読み出せるようにしておく
    pub fn set_current(&self, sd: &Softdevice, data: &[u8]) {
        if let Err(e) = gatt_server::set_value(sd, self.config_value, data) {
            warn!("[config] set_value failed: {}", e);
        }
    }

    fn on_prepare_write(&self, offset: usize, data: &[u8]) {
        let mut prepared = self.prepared.borrow_mut();
        // 届くのは先頭から順番の想定。違ったら作り直し、Execute 時に解析エラーで捨てる
        if offset != prepared.len() {
            warn!("[config] unexpected prepare write offset {} (have {})", offset, prepared.len());
            prepared.clear();
        }
        if prepared.extend_from_slice(data).is_err() {
            warn!("[config] config data too long");
            prepared.clear();
        }
    }
}

impl gatt_server::Server for ConfigServer {
    type Event = ();

    fn on_write(&self, _conn: &Connection, handle: u16, op: WriteOp, offset: usize, data: &[u8]) -> Option<()> {
        self.status.handle_write(handle, data);
        match op {
            // Execute / Cancel はキュー全体に対する操作で、イベントのハンドルは意味を持たないので見ない
            WriteOp::ExecutePreparedWrites => {
                let data = core::mem::take(&mut *self.prepared.borrow_mut());
                if data.is_empty() {
                    return None;
                }
                // Long Write ではアプリが値を反映する決まり（SoftDevice は書き換えない）
                // SAFETY: SoftDevice は有効化済みで、set_value は SoftDevice の API を呼ぶだけ
                let sd = unsafe { Softdevice::steal() };
                if let Err(e) = gatt_server::set_value(sd, self.config_value, &data) {
                    warn!("[config] set_value failed: {}", e);
                }
                RECEIVED.signal(data);
            }
            WriteOp::CancelPreparedWrites => self.prepared.borrow_mut().clear(),
            _ if handle != self.config_value => {}
            WriteOp::PrepareWriteRequest => self.on_prepare_write(offset, data),
            WriteOp::Request | WriteOp::Command if offset == 0 => match Vec::from_slice(data) {
                Ok(v) => RECEIVED.signal(v),
                Err(_) => warn!("[config] config data too long"),
            },
            _ => warn!("[config] unsupported write {} at offset {}", op, offset),
        }
        None
    }
}

/// 受け取った設定を確認して保存する
#[embassy_executor::task]
pub async fn save_task(storage: &'static SharedStorage) -> ! {
    loop {
        let data = RECEIVED.wait().await;
        info!("[config] received {} bytes", data.len());
        match Config::parse(&data, VALID_KEYPADS) {
            Ok(config) => {
                info!("[config] {}", config);
                if storage.lock().await.save(Key::Config, &data).await {
                    info!("[config] saved. restart in normal mode to apply");
                }
            }
            Err(e) => warn!("[config] invalid config, not saved: {}", e),
        }
    }
}

/// 設定モードの広告と接続の処理（戻らない）
pub async fn run(sd: &'static Softdevice, server: &ConfigServer) -> ! {
    use embassy_futures::select::select;
    use nrf_softdevice::ble::advertisement_builder::{Flag, LegacyAdvertisementBuilder, LegacyAdvertisementPayload};
    use nrf_softdevice::ble::peripheral;

    use crate::led::{self, LedState};

    // フラグ 3 + 名前 "SH-CONF" 9 バイト
    static ADV_DATA: LegacyAdvertisementPayload =
        LegacyAdvertisementBuilder::new().flags(&[Flag::GeneralDiscovery, Flag::LE_Only]).full_name("SH-CONF").build();
    // サービス UUID はスキャン応答に入れる（128bit UUID 18 バイト）
    static SCAN_DATA: LegacyAdvertisementPayload = LegacyAdvertisementBuilder::new()
        .services_128(
            nrf_softdevice::ble::advertisement_builder::ServiceList::Complete,
            &[uuid::to_le(uuid::KEY_CONFIG_SERVICE)],
        )
        .build();

    loop {
        let adv = peripheral::ConnectableAdvertisement::ScannableUndirected { adv_data: &ADV_DATA, scan_data: &SCAN_DATA };
        info!("[config] advertising");
        led::set_state(LedState::ConfigAdvertising);
        let conn = unwrap!(peripheral::advertise_connectable(sd, adv, &peripheral::Config::default()).await);
        info!("[config] connected");
        led::set_state(LedState::ConfigConnected);
        select(gatt_server::run(&conn, server, |_| {}), server.status.notify_readings(&conn)).await;
        server.prepared.borrow_mut().clear();
        info!("[config] disconnected");
    }
}
