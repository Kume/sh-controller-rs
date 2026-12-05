//! BLE ペリフェラル部分（SoftDevice S140 / nrf-softdevice 版）。

use core::mem;

use defmt::{info, unwrap, warn};
use embassy_futures::select::select;
use nrf_softdevice::ble::advertisement_builder::{
    Flag, LegacyAdvertisementBuilder, LegacyAdvertisementPayload, ServiceList,
};
use nrf_softdevice::ble::{Connection, gatt_server, peripheral};
use nrf_softdevice::{Softdevice, raw};
use shared::uuid::{self, str_eq};

use crate::battery::{READING, Reading};
use crate::led::{self, LedState};

const DEVICE_NAME: &str = "XIAO-HID";

// GATT マクロには文字列リテラルしか書けないので UUID を直書きしている。
// shared の定義（Web アプリと共通）とずれたらここでコンパイルエラーになる。
const _: () = assert!(str_eq("bf1d0100-2636-4e4e-a2e0-59738c3c70f4", uuid::DEVICE_STATUS_SERVICE_STR));
const _: () = assert!(str_eq("bf1d0101-2636-4e4e-a2e0-59738c3c70f4", uuid::ADC_MILLIVOLTS_CHAR_STR));
const _: () = assert!(str_eq("bf1d0102-2636-4e4e-a2e0-59738c3c70f4", uuid::ADC_RAW_CHAR_STR));

/// 独自サービス。Web アプリ（Web Bluetooth）から測定値を見るためのもの
#[nrf_softdevice::gatt_service(uuid = "bf1d0100-2636-4e4e-a2e0-59738c3c70f4")]
pub struct DeviceStatusService {
    /// 測定端子の電圧 [mV]（u16 リトルエンディアン）
    #[characteristic(uuid = "bf1d0101-2636-4e4e-a2e0-59738c3c70f4", read, notify)]
    adc_mv: u16,
    /// 測定端子の ADC 生値（i16 リトルエンディアン、12bit）
    #[characteristic(uuid = "bf1d0102-2636-4e4e-a2e0-59738c3c70f4", read, notify)]
    adc_raw: i16,
}

/// 標準の Device Information Service。nRF Connect などでもそのまま読める
#[nrf_softdevice::gatt_service(uuid = "180a")]
pub struct DeviceInformationService {
    /// Model Number String
    #[characteristic(uuid = "2a24", read)]
    model_number: heapless::String<24>,
    /// Firmware Revision String（ワークスペースの Cargo.toml の version）
    #[characteristic(uuid = "2a26", read)]
    firmware_revision: heapless::String<16>,
}

#[nrf_softdevice::gatt_server]
pub struct Server {
    device_info: DeviceInformationService,
    status: DeviceStatusService,
}

pub const FIRMWARE_VERSION: &str = env!("CARGO_PKG_VERSION");
const MODEL_NUMBER: &str = "XIAO nRF52840";

/// GATT サーバーを作り、固定値（モデル名・バージョン）を入れる
pub fn new_server(sd: &mut Softdevice) -> Server {
    let server = unwrap!(Server::new(sd));
    unwrap!(server.device_info.model_number_set(&unwrap!(heapless::String::try_from(MODEL_NUMBER))));
    unwrap!(server.device_info.firmware_revision_set(&unwrap!(heapless::String::try_from(FIRMWARE_VERSION))));
    server
}

/// SoftDevice の設定。ここで決めた接続数や MTU に応じて SoftDevice が使う RAM 量が変わる
/// （memory.x の RAM 開始位置が足りないと、起動時に必要なアドレスをログに出して止まる）
pub fn softdevice_config() -> nrf_softdevice::Config {
    nrf_softdevice::Config {
        // XIAO には 32.768kHz 水晶が載っているので低速クロックはそれを使う（RC より省電力・高精度）
        clock: Some(raw::nrf_clock_lf_cfg_t {
            source: raw::NRF_CLOCK_LF_SRC_XTAL as u8,
            rc_ctiv: 0,
            rc_temp_ctiv: 0,
            accuracy: raw::NRF_CLOCK_LF_ACCURACY_20_PPM as u8,
        }),
        conn_gap: Some(raw::ble_gap_conn_cfg_t { conn_count: 1, event_length: 24 }),
        conn_gatt: Some(raw::ble_gatt_conn_cfg_t { att_mtu: 247 }),
        gatts_attr_tab_size: Some(raw::ble_gatts_cfg_attr_tab_size_t {
            attr_tab_size: raw::BLE_GATTS_ATTR_TAB_SIZE_DEFAULT,
        }),
        gap_role_count: Some(raw::ble_gap_cfg_role_count_t {
            adv_set_count: 1,
            periph_role_count: 1,
            central_role_count: 0,
            central_sec_count: 0,
            _bitfield_1: raw::ble_gap_cfg_role_count_t::new_bitfield_1(0),
        }),
        gap_device_name: Some(raw::ble_gap_cfg_device_name_t {
            p_value: DEVICE_NAME.as_ptr() as *const u8 as _,
            current_len: DEVICE_NAME.len() as u16,
            max_len: DEVICE_NAME.len() as u16,
            write_perm: unsafe { mem::zeroed() },
            _bitfield_1: raw::ble_gap_cfg_device_name_t::new_bitfield_1(raw::BLE_GATTS_VLOC_STACK as u8),
        }),
        ..Default::default()
    }
}

// アドバタイズパケットは 31 バイトまで。
// フラグ 3 + 128bit UUID 18 + 名前 "XIAO-HID" 10 = 31 バイトでちょうど収まる
static ADV_DATA: LegacyAdvertisementPayload = LegacyAdvertisementBuilder::new()
    .flags(&[Flag::GeneralDiscovery, Flag::LE_Only])
    .services_128(ServiceList::Incomplete, &[uuid::to_le(uuid::DEVICE_STATUS_SERVICE)])
    .full_name(DEVICE_NAME)
    .build();

static SCAN_DATA: [u8; 0] = [];

pub async fn run(sd: &'static Softdevice, server: &Server) -> ! {
    loop {
        let adv = peripheral::ConnectableAdvertisement::ScannableUndirected {
            adv_data: &ADV_DATA,
            scan_data: &SCAN_DATA,
        };
        info!("[adv] advertising");
        led::set_state(LedState::Advertising);
        let conn = unwrap!(peripheral::advertise_connectable(sd, adv, &peripheral::Config::default()).await);
        info!("[adv] connected");
        led::set_state(LedState::Connected);

        // 接続中だけ動かすタスク。どちらかが終わったら（=切断）アドバタイズに戻る
        let gatt = gatt_server::run(&conn, server, |e| match e {
            ServerEvent::DeviceInfo(e) => match e {},
            ServerEvent::Status(DeviceStatusServiceEvent::AdcMvCccdWrite { notifications }) => {
                info!("[gatt] adc_mv notify: {}", notifications)
            }
            ServerEvent::Status(DeviceStatusServiceEvent::AdcRawCccdWrite { notifications }) => {
                info!("[gatt] adc_raw notify: {}", notifications)
            }
        });
        select(gatt, notify_readings(server, &conn)).await;
        info!("[gatt] disconnected");
    }
}

/// 測定値が更新されるたびに値を書き換え、購読されていれば notify する
async fn notify_readings(server: &Server, conn: &Connection) {
    let Some(mut rx) = READING.receiver() else {
        warn!("no free reading receiver");
        return;
    };

    // 接続直後に読まれても正しい値が返るよう、最新値があれば先に入れておく
    if let Some(reading) = rx.try_get() {
        store(server, &reading);
    }

    loop {
        let reading = rx.changed().await;
        store(server, &reading);
        // 購読されていない場合はエラーが返るが、値自体は store 済みなので無視してよい
        let _ = server.status.adc_mv_notify(conn, &reading.millivolts);
        let _ = server.status.adc_raw_notify(conn, &reading.raw);
    }
}

fn store(server: &Server, reading: &Reading) {
    let _ = server.status.adc_mv_set(&reading.millivolts);
    let _ = server.status.adc_raw_set(&reading.raw);
}
