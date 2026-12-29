//! BLE の共通部分（SoftDevice S140 / nrf-softdevice 版）: SoftDevice の設定、共通のサービス。

use core::mem;

use defmt::{info, unwrap, warn};
use nrf_softdevice::ble::Connection;
use nrf_softdevice::ble::gatt_server::builder::ServiceBuilder;
use nrf_softdevice::ble::gatt_server::characteristic::{Attribute, Metadata, Properties};
use nrf_softdevice::ble::gatt_server::RegisterError;
use nrf_softdevice::ble::{Address, AddressType, Uuid, set_address};
use nrf_softdevice::{Softdevice, raw};
use rand_core::RngCore;
use shared::uuid::{self, str_eq};

use crate::battery::{READING, Reading};
use crate::bond::SoftdeviceRng;

/// build.rs が決める。main の CI ビルドだけ `0.0.3` の形で、それ以外は `-dev` が付く
pub const FIRMWARE_VERSION: &str = env!("FW_VERSION");
const MANUFACTURER: &str = "FUZZILIA";
const MODEL_NUMBER: &str = "SH-CONTROLLER-NRF52 (XIAO nRF52840)";

/// デバイス名の最大長（SoftDevice に確保させる領域）
const DEVICE_NAME_MAX: usize = 16;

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

impl DeviceStatusService {
    pub fn handle_write(&self, handle: u16, data: &[u8]) {
        use nrf_softdevice::ble::gatt_server::Service;
        match self.on_write(handle, data) {
            Some(DeviceStatusServiceEvent::AdcMvCccdWrite { notifications }) => {
                info!("[gatt] adc_mv notify: {}", notifications)
            }
            Some(DeviceStatusServiceEvent::AdcRawCccdWrite { notifications }) => {
                info!("[gatt] adc_raw notify: {}", notifications)
            }
            None => {}
        }
    }

    /// 測定値が更新されるたびに値を書き換え、購読されていれば notify する（接続中だけ動かす）
    pub async fn notify_readings(&self, conn: &Connection) {
        let Some(mut rx) = READING.receiver() else {
            warn!("no free reading receiver");
            return;
        };

        // 接続直後に読まれても正しい値が返るよう、最新値があれば先に入れておく
        if let Some(reading) = rx.try_get() {
            self.store(&reading);
        }

        loop {
            let reading = rx.changed().await;
            self.store(&reading);
            // 購読されていない場合はエラーが返るが、値自体は store 済みなので無視してよい
            let _ = self.adc_mv_notify(conn, &reading.millivolts);
            let _ = self.adc_raw_notify(conn, &reading.raw);
        }
    }

    fn store(&self, reading: &Reading) {
        let _ = self.adc_mv_set(&reading.millivolts);
        let _ = self.adc_raw_set(&reading.raw);
    }
}

/// 標準の Device Information Service。HID over GATT では PnP ID が必須
pub fn add_device_information_service(sd: &mut Softdevice) -> Result<(), RegisterError> {
    let mut sb = ServiceBuilder::new(sd, Uuid::new_16(0x180a))?;
    for (uuid, value) in [(0x2a29, MANUFACTURER), (0x2a24, MODEL_NUMBER), (0x2a26, FIRMWARE_VERSION)] {
        sb.add_characteristic(Uuid::new_16(uuid), Attribute::new(value.as_bytes()), Metadata::new(Properties::new().read()))?
            .build();
    }
    // PnP ID: Vendor ID Source(1) + Vendor ID(2) + Product ID(2) + Product Version(2)、すべてリトルエンディアン。
    // Vendor ID は pid.codes のテスト用（0x1209 / 0x0001）。頒布するなら正式な ID に置き換える
    const PNP_ID: [u8; 7] = [0x02, 0x09, 0x12, 0x01, 0x00, 0x01, 0x00];
    sb.add_characteristic(Uuid::new_16(0x2a50), Attribute::new(PNP_ID), Metadata::new(Properties::new().read()))?
        .build();
    sb.build();
    Ok(())
}

/// 新しいランダムなアドレス（random static）を名乗る。広告を始める前に呼ぶこと。
///
/// 前にペアリングした PC などに、同じ機器だと思わせないために使う。
/// - 設定モード: 通常モードとサービス構成が違うので、自動で接続されたり、覚えていた構成を使われたりしないようにする
/// - ペアリング待ち: 前の相手が自動で再接続してきて、新しい相手がつなげなくなるのを防ぐ
///
/// 変更は SoftDevice の RAM 上だけなので、次の起動では元のアドレスに戻る。
pub fn set_random_address(sd: &Softdevice) {
    let mut bytes = [0; 6];
    SoftdeviceRng.fill_bytes(&mut bytes);
    // random static アドレスは、最上位 2 ビットを 1 にする決まり（bytes はリトルエンディアン）
    bytes[5] |= 0xC0;
    set_address(sd, &Address::new(AddressType::RandomStatic, bytes));
}

/// SoftDevice の設定。ここで決めた接続数や MTU に応じて SoftDevice が使う RAM 量が変わる
/// （memory.x の RAM 開始位置が足りないと、起動時に必要なアドレスをログに出して止まる）
pub fn softdevice_config() -> nrf_softdevice::Config {
    static INITIAL_NAME: &[u8] = b"SH-CON2";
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
        // 設定データ（最大 512 バイト）や HID のレポートマップの値も属性テーブルに置くので大きめに取る
        gatts_attr_tab_size: Some(raw::ble_gatts_cfg_attr_tab_size_t { attr_tab_size: 4096 }),
        gap_role_count: Some(raw::ble_gap_cfg_role_count_t {
            adv_set_count: 1,
            periph_role_count: 1,
            central_role_count: 0,
            central_sec_count: 0,
            _bitfield_1: raw::ble_gap_cfg_role_count_t::new_bitfield_1(0),
        }),
        gap_device_name: Some(raw::ble_gap_cfg_device_name_t {
            p_value: INITIAL_NAME.as_ptr() as _,
            current_len: INITIAL_NAME.len() as u16,
            max_len: DEVICE_NAME_MAX as u16,
            write_perm: unsafe { mem::zeroed() },
            _bitfield_1: raw::ble_gap_cfg_device_name_t::new_bitfield_1(raw::BLE_GATTS_VLOC_STACK as u8),
        }),
        ..Default::default()
    }
}

/// GAP のデバイス名（接続後に読まれる名前）を変える。相手からの書き換えは許可しない
pub fn set_device_name(_sd: &Softdevice, name: &str) {
    assert!(name.len() <= DEVICE_NAME_MAX);
    let no_access: raw::ble_gap_conn_sec_mode_t = unsafe { mem::zeroed() };
    let ret = unsafe { raw::sd_ble_gap_device_name_set(&no_access, name.as_ptr(), name.len() as u16) };
    unwrap!(nrf_softdevice::RawError::convert(ret));
}
