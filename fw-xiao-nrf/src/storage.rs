//! フラッシュへの保存（設定データとペアリング情報）。
//!
//! memory.x の App Data 領域（0xEA000〜0xF4000、40KB）に sequential-storage のキー・値ストアを置く。
//! 書き込みは SoftDevice 経由（`nrf_softdevice::Flash`）なので、BLE の通信中でも安全に書ける。
//! 同じキーに書き直すと新しい値が後ろに追記され、領域がいっぱいになると古いページから消して再利用する。
//!
//! この領域は Arduino（Bluefruit）のファームウェアもファイルシステムに使う場所で、UF2 を書き込んでもそのデータは消えない。
//! 他のファームウェアの残りデータは、起動時に `shared::kv_store` が見つけて消す。

use defmt::{Format, warn};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use nrf_softdevice::{Flash, Softdevice};
use shared::kv_store::KvStore;

/// memory.x の `__config_storage_start` / `__config_storage_end` と同じ値にすること
const FLASH_RANGE: core::ops::Range<u32> = 0x000E_A000..0x000F_4000;

/// 保存する項目のキー
#[derive(Clone, Copy, Format)]
#[repr(u8)]
pub enum Key {
    /// sh-config が書き込んだ設定データ（そのままのバイト列）
    Config = 0,
    /// ペアリング情報（bond.rs の形式）
    Bond = 1,
}

pub struct Storage {
    store: KvStore<Flash>,
}

pub type SharedStorage = Mutex<CriticalSectionRawMutex, Storage>;

impl Storage {
    pub async fn open(sd: &Softdevice) -> Self {
        Self { store: KvStore::open(Flash::take(sd), FLASH_RANGE).await }
    }

    /// 保存されている値を `out` にコピーし、長さを返す。なければ None
    pub async fn load(&mut self, key: Key, out: &mut [u8]) -> Option<usize> {
        match self.store.load(key as u8, out).await {
            Ok(len) => len,
            Err(e) => {
                warn!("storage: load {} failed: {}", key, e);
                None
            }
        }
    }

    pub async fn save(&mut self, key: Key, value: &[u8]) -> bool {
        match self.store.save(key as u8, value).await {
            Ok(()) => true,
            Err(e) => {
                warn!("storage: save {} failed: {}", key, e);
                false
            }
        }
    }

    pub async fn remove(&mut self, key: Key) -> bool {
        match self.store.remove(key as u8).await {
            Ok(()) => true,
            Err(e) => {
                warn!("storage: remove {} failed: {}", key, e);
                false
            }
        }
    }
}
