//! フラッシュ上のキー・値ストア（sequential-storage の薄いラッパー）。
//!
//! 中身が壊れていて使えないとき（`Error::Corrupted`）は、領域を全部消して使える状態に戻す。
//! ライブラリは自動では全消去しないので、これがないと壊れた個体は二度と保存できなくなる。
//!
//! フラッシュの種類には依存しない（`F` に実機のフラッシュやテスト用の RAM を渡す）。

use core::ops::Range;

use embedded_storage_async::nor_flash::MultiwriteNorFlash;
use sequential_storage::Error;
use sequential_storage::cache::{Cache, Uncached};
use sequential_storage::map::{MapConfig, MapStorage};

use crate::config::MAX_CONFIG_SIZE;

/// 読み書きに使う作業領域。キー + 値 + 余白
const BUFFER_SIZE: usize = MAX_CONFIG_SIZE + 32;

/// SoftDevice のフラッシュ書き込みは、元データが 4 バイト境界にあることを要求する
#[repr(align(4))]
struct Buffer([u8; BUFFER_SIZE]);

pub struct KvStore<F: MultiwriteNorFlash> {
    map: MapStorage<u8, F, Cache<Uncached, Uncached, Uncached, u8>>,
    buffer: Buffer,
}

impl<F: MultiwriteNorFlash> KvStore<F> {
    /// `range` はページ境界に揃った 2 ページ以上の範囲（違反していると panic する）
    pub fn new(flash: F, range: Range<u32>) -> Self {
        Self { map: MapStorage::new(flash, MapConfig::new(range), Cache::new_uncached()), buffer: Buffer([0; BUFFER_SIZE]) }
    }

    /// 保存されている値を返す。なければ None。壊れていたときは領域を初期化して None を返す
    pub async fn load(&mut self, key: u8, out: &mut [u8]) -> Result<Option<usize>, Error<F::Error>> {
        match self.map.fetch_item::<&[u8]>(&mut self.buffer.0, &key).await {
            Ok(Some(value)) => {
                let out = out.get_mut(..value.len()).ok_or(Error::BufferTooSmall(value.len()))?;
                out.copy_from_slice(value);
                Ok(Some(value.len()))
            }
            Ok(None) => Ok(None),
            Err(Error::Corrupted { .. }) => {
                self.reset().await?;
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// 値を保存する。壊れていたときは領域を初期化して、1 回だけやり直す
    pub async fn save(&mut self, key: u8, value: &[u8]) -> Result<(), Error<F::Error>> {
        match self.map.store_item(&mut self.buffer.0, &key, &value).await {
            Err(Error::Corrupted { .. }) => {
                self.reset().await?;
                self.map.store_item(&mut self.buffer.0, &key, &value).await
            }
            result => result,
        }
    }

    /// 値を消す。壊れていたときは領域を初期化する（結果として値も消える）
    pub async fn remove(&mut self, key: u8) -> Result<(), Error<F::Error>> {
        match self.map.remove_item(&mut self.buffer.0, &key).await {
            Err(Error::Corrupted { .. }) => self.reset().await,
            result => result,
        }
    }

    async fn reset(&mut self) -> Result<(), Error<F::Error>> {
        #[cfg(feature = "defmt")]
        defmt::warn!("storage: corrupted, erasing all saved data");
        self.map.erase_all().await
    }
}

#[cfg(test)]
mod tests {
    use embassy_futures::block_on;
    use embedded_storage_async::nor_flash::{
        ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
    };

    use super::*;

    const PAGE: usize = 4096;
    /// XIAO nRF52840 の App Data 領域のうち、Rust 版が使う部分と C++ 版が使っていた部分
    const BASE: u32 = 0xE_A000;
    const RANGE: Range<u32> = 0xE_A000..0xE_D000;
    const CPP_OFFSET: usize = 0x3000;
    const TOTAL: usize = 0xA000;

    #[derive(Debug, PartialEq)]
    struct FlashFailed;

    impl NorFlashError for FlashFailed {
        fn kind(&self) -> NorFlashErrorKind {
            NorFlashErrorKind::Other
        }
    }

    /// RAM 上の模擬フラッシュ。実物と同じく、書き込みではビットを 1 → 0 にしかできない
    struct RamFlash {
        data: Vec<u8>,
        fail_writes: bool,
    }

    impl ErrorType for RamFlash {
        type Error = FlashFailed;
    }

    impl ReadNorFlash for RamFlash {
        const READ_SIZE: usize = 1;

        async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), FlashFailed> {
            let start = (offset - BASE) as usize;
            bytes.copy_from_slice(&self.data[start..start + bytes.len()]);
            Ok(())
        }

        fn capacity(&self) -> usize {
            BASE as usize + TOTAL
        }
    }

    impl NorFlash for RamFlash {
        const WRITE_SIZE: usize = 4;
        const ERASE_SIZE: usize = PAGE;

        async fn erase(&mut self, from: u32, to: u32) -> Result<(), FlashFailed> {
            self.data[(from - BASE) as usize..(to - BASE) as usize].fill(0xFF);
            Ok(())
        }

        async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), FlashFailed> {
            assert!(offset % 4 == 0 && bytes.len() % 4 == 0 && bytes.as_ptr() as usize % 4 == 0, "misaligned write");
            if self.fail_writes {
                return Err(FlashFailed);
            }
            let start = (offset - BASE) as usize;
            for (dst, src) in self.data[start..].iter_mut().zip(bytes) {
                *dst &= src;
            }
            Ok(())
        }
    }

    impl MultiwriteNorFlash for RamFlash {}

    fn store(data: Vec<u8>) -> KvStore<RamFlash> {
        KvStore::new(RamFlash { data, fail_writes: false }, RANGE)
    }

    fn load(store: &mut KvStore<RamFlash>, key: u8) -> Option<Vec<u8>> {
        let mut out = [0; MAX_CONFIG_SIZE];
        block_on(store.load(key, &mut out)).unwrap().map(|len| out[..len].to_vec())
    }

    /// 全ページが「満杯」の目印になっている状態。ライブラリ自身では直せず Corrupted を返し続ける
    fn all_pages_closed() -> Vec<u8> {
        let mut data = vec![0xFF; TOTAL];
        for page in data[..CPP_OFFSET].chunks_mut(PAGE) {
            page[..4].fill(0);
            page[PAGE - 4..].fill(0);
        }
        data
    }

    #[test]
    fn library_alone_cannot_recover() {
        let mut store = store(all_pages_closed());
        let result = block_on(store.map.store_item(&mut store.buffer.0, &0, &[1u8, 2, 3].as_slice()));
        assert!(matches!(result, Err(Error::Corrupted { .. })));
    }

    #[test]
    fn load_recovers_from_corruption() {
        let mut store = store(all_pages_closed());
        assert_eq!(load(&mut store, 0), None);
        assert!(store.map.flash().data[..CPP_OFFSET].iter().all(|b| *b == 0xFF));
    }

    #[test]
    fn save_recovers_from_corruption() {
        let mut store = store(all_pages_closed());
        block_on(store.save(0, &[7; MAX_CONFIG_SIZE])).unwrap();
        block_on(store.save(1, &[1, 2, 3])).unwrap();
        assert_eq!(load(&mut store, 0), Some(vec![7; MAX_CONFIG_SIZE]));
        assert_eq!(load(&mut store, 1), Some(vec![1, 2, 3]));
    }

    /// 消去の途中で電源が切れたようなページ（末尾の目印だけ残っている）があっても、消去と保存ができる
    #[test]
    fn remove_works_on_broken_page() {
        let mut data = all_pages_closed();
        data[..4].fill(0xFF);
        let mut store = store(data);
        block_on(store.remove(1)).unwrap();
        block_on(store.save(1, &[1, 2, 3])).unwrap();
        assert_eq!(load(&mut store, 1), Some(vec![1, 2, 3]));
    }

    /// C++ 版の残りデータには触らず、領域を何周もしても両方の値が残る
    #[test]
    fn works_next_to_cpp_leftovers() {
        let mut data = vec![0xFF; TOTAL];
        for (i, b) in data[CPP_OFFSET..].iter_mut().enumerate() {
            *b = (i * 31 % 251) as u8;
        }
        let leftovers = data[CPP_OFFSET..].to_vec();
        let mut store = store(data);

        let config = [0x5A; MAX_CONFIG_SIZE];
        block_on(store.save(0, &config)).unwrap();
        for i in 0..1000u32 {
            let bond = [i as u8; 118];
            block_on(store.save(1, &bond)).unwrap();
            assert_eq!(load(&mut store, 1).as_deref(), Some(&bond[..]));
            assert_eq!(load(&mut store, 0).as_deref(), Some(&config[..]));
        }
        assert_eq!(store.map.flash().data[CPP_OFFSET..], leftovers);
    }

    /// 一時的な書き込み失敗では、保存済みのデータを消さない
    #[test]
    fn flash_failure_does_not_erase() {
        let mut store = store(vec![0xFF; TOTAL]);
        block_on(store.save(0, &[1, 2, 3])).unwrap();
        store.map.flash().fail_writes = true;
        assert!(matches!(block_on(store.save(0, &[4, 5, 6])), Err(Error::Storage { .. })));
        assert_eq!(load(&mut store, 0), Some(vec![1, 2, 3]));
    }
}
