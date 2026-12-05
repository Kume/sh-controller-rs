//! フラッシュへの保存（設定データとペアリング情報）。
//!
//! memory.x の App Data 領域（0xEA000〜0xF4000、40KB）に sequential-storage のキー・値ストアを置く。
//! 書き込みは SoftDevice 経由（`nrf_softdevice::Flash`）なので、BLE の通信中でも安全に書ける。
//! 同じキーに書き直すと新しい値が後ろに追記され、領域がいっぱいになると古いページから消して再利用する。

use defmt::{Format, warn};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use nrf_softdevice::{Flash, Softdevice};
use sequential_storage::cache::{Cache, Uncached};
use sequential_storage::map::{MapConfig, MapStorage};
use shared::config::MAX_CONFIG_SIZE;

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

/// 読み書きに使う作業領域。キー + 値 + 余白
const BUFFER_SIZE: usize = MAX_CONFIG_SIZE + 32;

type Map = MapStorage<u8, Flash, Cache<Uncached, Uncached, Uncached, u8>>;

pub struct Storage {
    map: Map,
    buffer: [u8; BUFFER_SIZE],
}

pub type SharedStorage = Mutex<CriticalSectionRawMutex, Storage>;

impl Storage {
    pub fn new(sd: &Softdevice) -> Self {
        let flash = Flash::take(sd);
        Self { map: MapStorage::new(flash, MapConfig::new(FLASH_RANGE), Cache::new_uncached()), buffer: [0; BUFFER_SIZE] }
    }

    /// 保存されている値を `out` にコピーし、長さを返す。なければ None
    pub async fn load(&mut self, key: Key, out: &mut [u8]) -> Option<usize> {
        match self.map.fetch_item::<&[u8]>(&mut self.buffer, &(key as u8)).await {
            Ok(Some(value)) if value.len() <= out.len() => {
                out[..value.len()].copy_from_slice(value);
                Some(value.len())
            }
            Ok(Some(value)) => {
                warn!("storage: {} is too long ({} bytes)", key, value.len());
                None
            }
            Ok(None) => None,
            Err(e) => {
                warn!("storage: load {} failed: {}", key, e);
                None
            }
        }
    }

    pub async fn save(&mut self, key: Key, value: &[u8]) -> bool {
        match self.map.store_item(&mut self.buffer, &(key as u8), &value).await {
            Ok(()) => true,
            Err(e) => {
                warn!("storage: save {} failed: {}", key, e);
                false
            }
        }
    }

    pub async fn remove(&mut self, key: Key) -> bool {
        match self.map.remove_item(&mut self.buffer, &(key as u8)).await {
            Ok(()) => true,
            Err(e) => {
                warn!("storage: remove {} failed: {}", key, e);
                false
            }
        }
    }
}
