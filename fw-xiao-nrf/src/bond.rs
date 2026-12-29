//! ペアリング（ボンディング）の処理と、ペアリング情報の保存。
//!
//! - LE Secure Connections（LESC）でペアリングする。鍵交換（P-256 ECDH）は p256 crate で計算する
//! - 入出力手段（画面・キー入力）がないので、方式は Just Works になる。盗聴には強いが、
//!   ペアリングの瞬間の中間者攻撃は防げない
//! - ペアリングする相手は 1 台だけ覚える。新しくペアリングすると、そちらに乗り換える
//! - ペアリングを待つ間は、起動ごとに新しい BLE アドレスを名乗る（main.rs）。前の相手には別の機器に見えるので、
//!   自動で再接続してきて新しい相手の邪魔をすることがない。成功したら、そのアドレスも一緒に保存して使い続ける
//! - ペアリングに成功するまで、前の相手の情報はフラッシュに残す。やめて普通に起動し直せば、前の相手とつながる
//! - ペアリング情報（暗号鍵と CCCD の状態）はフラッシュに保存し、再起動後も再接続できるようにする

use core::cell::RefCell;

use defmt::{info, unwrap, warn};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use heapless::Vec;
use nrf_softdevice::ble::gatt_server::{get_sys_attrs, set_sys_attrs};
use nrf_softdevice::ble::security::{IoCapabilities, SecurityHandler};
use nrf_softdevice::ble::{
    Address, Connection, EncryptionInfo, IdentityKey, IdentityResolutionKey, MasterId, SecurityMode,
};
use nrf_softdevice::raw;
use p256::elliptic_curve::sec1::{FromEncodedPoint, ToEncodedPoint};
use p256::{EncodedPoint, FieldBytes, PublicKey, SecretKey};
use shared::bond_record::{BondRecord, RawAddress, SYS_ATTRS_MAX};

use crate::storage::{Key, SharedStorage};

/// ペアリング情報の変化をフラッシュに書くタスクへ知らせる
static PERSIST: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// 覚えている相手
#[derive(Clone)]
pub struct Bond {
    master_id: MasterId,
    key: EncryptionInfo,
    peer_id: IdentityKey,
    /// ペアリングしたときにこちらが名乗っていたアドレス。None は、チップ固有のアドレス（v0.1.0 までの記録）
    own_addr: Option<Address>,
    sys_attrs: Vec<u8, SYS_ATTRS_MAX>,
}

fn to_raw(addr: Address) -> RawAddress {
    RawAddress { flags: addr.flags, bytes: addr.bytes }
}

fn from_raw(addr: RawAddress) -> Address {
    Address { flags: addr.flags, bytes: addr.bytes }
}

impl Bond {
    /// 保存データを読む。壊れていれば None
    pub fn load(data: &[u8]) -> Option<Self> {
        let Some(r) = BondRecord::parse(data) else {
            warn!("bond: saved data is broken");
            return None;
        };
        let irk = IdentityResolutionKey::from_raw(raw::ble_gap_irk_t { irk: r.peer_irk });
        Some(Self {
            master_id: MasterId { ediv: r.ediv, rand: r.rand },
            key: EncryptionInfo { ltk: r.ltk, flags: r.key_flags },
            peer_id: IdentityKey { irk, addr: from_raw(r.peer_addr) },
            own_addr: r.own_addr.map(from_raw),
            sys_attrs: r.sys_attrs,
        })
    }

    fn to_record(&self) -> BondRecord {
        BondRecord {
            ediv: self.master_id.ediv,
            rand: self.master_id.rand,
            ltk: self.key.ltk,
            key_flags: self.key.flags,
            peer_irk: self.peer_id.irk.as_raw().irk,
            peer_addr: to_raw(self.peer_id.addr),
            own_addr: self.own_addr.map(to_raw),
            sys_attrs: self.sys_attrs.clone(),
        }
    }

    /// ホワイトリスト（接続を受け付ける相手）の設定に使う
    pub fn peer_id(&self) -> IdentityKey {
        self.peer_id
    }

    /// 相手が IRK を配っていれば true（アドレスが変わる相手でも識別できる）
    pub fn has_irk(&self) -> bool {
        self.peer_id.irk.as_raw().irk != [0; 16]
    }

    pub fn own_addr(&self) -> Option<Address> {
        self.own_addr
    }
}

/// SoftDevice の乱数（ハードウェア乱数器は SoftDevice が占有している）
pub struct SoftdeviceRng;

impl rand_core::RngCore for SoftdeviceRng {
    fn next_u32(&mut self) -> u32 {
        rand_core::impls::next_u32_via_fill(self)
    }

    fn next_u64(&mut self) -> u64 {
        rand_core::impls::next_u64_via_fill(self)
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        // SoftDevice は溜まっている分しか返さないので、揃うまで繰り返す
        for chunk in dest.chunks_mut(16) {
            while unsafe { raw::sd_rand_application_vector_get(chunk.as_mut_ptr(), chunk.len() as u8) } != raw::NRF_SUCCESS {}
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl rand_core::CryptoRng for SoftdeviceRng {}

/// SEC1（一般的な暗号ライブラリ）はビッグエンディアン、SMP（SoftDevice）はリトルエンディアン
fn reversed(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    out.copy_from_slice(bytes);
    out.reverse();
    out
}

fn public_key_to_smp(key: &PublicKey) -> [u8; 64] {
    let point = key.to_encoded_point(false);
    let mut out = [0; 64];
    out[..32].copy_from_slice(&reversed(unwrap!(point.x())));
    out[32..].copy_from_slice(&reversed(unwrap!(point.y())));
    out
}

/// 曲線上にない不正な鍵なら None
fn public_key_from_smp(key: &[u8; 64]) -> Option<PublicKey> {
    let x = FieldBytes::from(reversed(&key[..32]));
    let y = FieldBytes::from(reversed(&key[32..]));
    PublicKey::from_encoded_point(&EncodedPoint::from_affine_coordinates(&x, &y, false)).into()
}

pub struct Bonder {
    secret_key: SecretKey,
    public_key: [u8; 64],
    bond: RefCell<Option<Bond>>,
    /// 今名乗っているアドレス
    own_addr: Address,
}

impl Bonder {
    /// 起動ごとに LESC の鍵ペアを作る（Bluetooth の仕様上、複数回のペアリングに使い回してよい）
    pub fn new(bond: Option<Bond>, own_addr: Address) -> Self {
        let secret_key = SecretKey::random(&mut SoftdeviceRng);
        let public_key = public_key_to_smp(&secret_key.public_key());
        Self { secret_key, public_key, bond: RefCell::new(bond), own_addr }
    }

    pub fn bond(&self) -> Option<Bond> {
        self.bond.borrow().clone()
    }

    fn is_bonded_peer(&self, conn: &Connection) -> bool {
        self.bond.borrow().as_ref().is_some_and(|b| b.peer_id.is_match(conn.peer_address()))
    }
}

impl SecurityHandler for Bonder {
    fn io_capabilities(&self) -> IoCapabilities {
        IoCapabilities::None
    }

    fn can_bond(&self, _conn: &Connection) -> bool {
        true
    }

    fn lesc_public_key(&self) -> Option<&[u8; 64]> {
        Some(&self.public_key)
    }

    fn lesc_dhkey(&self, _conn: &Connection, peer_public_key: &[u8; 64]) -> Option<[u8; 32]> {
        let Some(peer) = public_key_from_smp(peer_public_key) else {
            warn!("bond: invalid LESC peer public key");
            return None;
        };
        let shared = p256::ecdh::diffie_hellman(self.secret_key.to_nonzero_scalar(), peer.as_affine());
        Some(reversed(shared.raw_secret_bytes()))
    }

    fn on_security_update(&self, _conn: &Connection, security_mode: SecurityMode) {
        info!("bond: security mode {}", security_mode);
    }

    fn on_bonded(&self, conn: &Connection, master_id: MasterId, key: EncryptionInfo, peer_id: IdentityKey) {
        info!("bond: bonded with {}", conn.peer_address());
        *self.bond.borrow_mut() =
            Some(Bond { master_id, key, peer_id, own_addr: Some(self.own_addr), sys_attrs: Vec::new() });
        PERSIST.signal(());
    }

    fn get_key(&self, _conn: &Connection, master_id: MasterId) -> Option<EncryptionInfo> {
        self.bond.borrow().as_ref().and_then(|b| (b.master_id == master_id).then_some(b.key))
    }

    fn save_sys_attrs(&self, conn: &Connection) {
        if !self.is_bonded_peer(conn) {
            return;
        }
        let mut buf = [0u8; SYS_ATTRS_MAX];
        match get_sys_attrs(conn, &mut buf) {
            Ok(len) => {
                if let Some(bond) = self.bond.borrow_mut().as_mut()
                    && bond.sys_attrs.as_slice() != &buf[..len]
                {
                    // len <= SYS_ATTRS_MAX なので必ず収まる
                    bond.sys_attrs.clear();
                    let _ = bond.sys_attrs.extend_from_slice(&buf[..len]);
                    PERSIST.signal(());
                }
            }
            Err(e) => warn!("bond: get_sys_attrs failed: {}", e),
        }
    }

    fn load_sys_attrs(&self, conn: &Connection) {
        let bond = self.bond.borrow();
        let attrs = bond
            .as_ref()
            .filter(|b| b.peer_id.is_match(conn.peer_address()) && !b.sys_attrs.is_empty())
            .map(|b| b.sys_attrs.as_slice());
        if let Err(e) = set_sys_attrs(conn, attrs) {
            warn!("bond: set_sys_attrs failed: {}", e);
        }
    }
}

/// ペアリング情報が変わるたびにフラッシュへ書く
#[embassy_executor::task]
pub async fn persist_task(bonder: &'static Bonder, storage: &'static SharedStorage) -> ! {
    loop {
        PERSIST.wait().await;
        let Some(bond) = bonder.bond() else {
            continue;
        };
        if storage.lock().await.save(Key::Bond, &bond.to_record().serialize()).await {
            info!("bond: saved");
        }
    }
}
