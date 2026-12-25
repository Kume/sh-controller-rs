//! フラッシュへの保存（設定データとペアリング情報）。
//!
//! memory.x の設定保存領域（0xEA000〜0xED000、12KB）に sequential-storage のキー・値ストアを置く。
//! 書き込みは SoftDevice 経由（`nrf_softdevice::Flash`）なので、BLE の通信中でも安全に書ける。
//! 同じキーに書き直すと新しい値が後ろに追記され、領域がいっぱいになると古いページから消して再利用する。
//!
//! App Data 領域の残り（0xED000〜0xF4000）は、C++ 版のファイルシステムが使っていた場所なので使わない。
//! UF2 で書き込んでもそのデータは消えず、重ねて使うと「保存成功」なのに読み戻せないことがある。
//! 中身が壊れていたときの初期化は `shared::kv_store` が行う。

use defmt::{Format, warn};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use nrf_softdevice::{Flash, Softdevice};
use shared::kv_store::KvStore;

/// memory.x の `__config_storage_start` / `__config_storage_end` と同じ値にすること
const FLASH_RANGE: core::ops::Range<u32> = 0x000E_A000..0x000E_D000;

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
    pub fn new(sd: &Softdevice) -> Self {
        Self { store: KvStore::new(Flash::take(sd), FLASH_RANGE) }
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
