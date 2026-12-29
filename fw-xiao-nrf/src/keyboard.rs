//! 通常モード: BLE キーボードとして動く。
//!
//! - 入力処理タスク（60Hz）がボタンとスティックを読み、`shared::controller` でキーに変換して [`hid::KEYS`] に積む
//! - ペアリング済みの相手がいても、誰からでも接続とペアリングを受け付ける。新しくペアリングすると、そちらに乗り換える

use defmt::{info, unwrap, warn};
use embassy_futures::select::select3;
use embassy_time::{Duration, Ticker, Timer};
use nrf_softdevice::Softdevice;
use nrf_softdevice::ble::advertisement_builder::{
    Flag, LegacyAdvertisementBuilder, LegacyAdvertisementPayload, ServiceList, ServiceUuid16,
};
use nrf_softdevice::ble::{gatt_server, peripheral, set_device_identities_list};
use shared::config::Config;
use shared::controller::{Controller, KeyQueue, MotionSample};
use shared::params::Params;

use crate::bond::Bonder;
use crate::hid::{KEYS, KeyboardServer};
use crate::imu::Imu;
use crate::input::InputReader;
use crate::led::{self, LedState};

pub const DEVICE_NAME: &str = "SH-CON2";

/// 入力を読む周期。60Hz（ジャイロの積分もこの周期が前提）
const TICK: Duration = Duration::from_hz(60);
const TICK_S: f32 = 1.0 / 60.0;

/// 入力処理のパラメータ
///
/// Rust メモ: `cfg!(feature = "…")` は、そのフィーチャーを付けてビルドしたかどうかをコンパイル時に true / false にする。
const PARAMS: Params = if cfg!(feature = "tilt50") { Params::TILT50 } else { Params::DEFAULT };

/// ボタン・スティックを読み、キーに変換して送信待ちに積む
#[embassy_executor::task]
pub async fn input_task(mut reader: InputReader, mut imu: Option<Imu>, config: &'static Config) -> ! {
    let mut controller = Controller::with_params(PARAMS);
    let mut queue = KeyQueue::new();
    let mut ticker = Ticker::every(TICK);
    loop {
        ticker.next().await;
        let inputs = reader.read().await;
        let mut motion = None;
        if let Some(imu) = imu.as_mut() {
            motion = imu.read_gyro().await.map(|gyro| MotionSample { time_span_s: TICK_S, gyro });
        }
        controller.tick(config, &inputs, motion.as_slice(), &mut queue);
        while let Some(key) = queue.pop_front() {
            if KEYS.try_send(key).is_err() {
                // 未接続のまま押され続けたなど。古いキーを溜め込むより捨てる
                warn!("key queue full, dropped");
            }
        }
    }
}

/// 広告を始められなかったときに、やり直すまで待つ時間
const ADVERTISE_RETRY: Duration = Duration::from_secs(1);

/// アドバタイズ: フラグ 3 + Appearance(キーボード) 4 + HID サービス UUID 4 + 名前 "SH-CON2" 9 = 20 バイト
const fn adv_data(flags: &[Flag]) -> LegacyAdvertisementPayload {
    LegacyAdvertisementBuilder::new()
        .flags(flags)
        .raw(nrf_softdevice::ble::advertisement_builder::AdvertisementDataType::APPEARANCE, &[0xc1, 0x03])
        .services_16(ServiceList::Incomplete, &[ServiceUuid16::HUMAN_INTERFACE_DEVICE])
        .full_name(DEVICE_NAME)
        .build()
}

/// 誰からでも見つけられる広告
static ADV_DATA: LegacyAdvertisementPayload = adv_data(&[Flag::GeneralDiscovery, Flag::LE_Only]);

static SCAN_DATA: [u8; 0] = [];

pub async fn run(sd: &'static Softdevice, server: &KeyboardServer, bonder: &'static Bonder) -> ! {
    loop {
        let config = peripheral::Config::default();
        match bonder.bond() {
            Some(bond) => {
                let id = bond.peer_id();
                // 相手がランダムアドレス（RPA）を使う場合に備え、IRK を登録してアドレスを解決させる
                let ids = if bond.has_irk() { core::slice::from_ref(&id) } else { &[] };
                unwrap!(set_device_identities_list(sd, ids, None));
                info!("[kbd] advertising (bonded)");
                led::set_state(LedState::Advertising);
            }
            None => {
                info!("[kbd] advertising (no bond)");
                led::set_state(LedState::Pairing);
            }
        }

        let adv = peripheral::ConnectableAdvertisement::ScannableUndirected { adv_data: &ADV_DATA, scan_data: &SCAN_DATA };
        let conn = match peripheral::advertise_pairable(sd, adv, &config, bonder).await {
            Ok(conn) => conn,
            Err(e) => {
                warn!("[kbd] advertise failed: {}", e);
                // すぐ失敗したときは advertise_pairable が一度も待たずに戻る。ここで待たないと
                // このループが CPU を占有し、LED など他のタスクがまったく動かなくなる
                Timer::after(ADVERTISE_RETRY).await;
                continue;
            }
        };
        info!("[kbd] connected: {}", conn.peer_address());
        led::set_state(LedState::Connected);

        // ペアリング済みの相手なら、こちらから暗号化を始める（ホストを待つより早くキーを送れる）
        if bonder.bond().is_some_and(|b| b.peer_id().is_match(conn.peer_address()))
            && let Err(e) = conn.request_security()
        {
            warn!("[kbd] request_security failed: {}", e);
        }

        // 接続前に溜まったキーは送らない（意図しない入力になるため）
        KEYS.clear();
        select3(
            gatt_server::run(&conn, server, |_| {}),
            server.send_keys(&conn),
            server.status.notify_readings(&conn),
        )
        .await;
        info!("[kbd] disconnected");
    }
}
