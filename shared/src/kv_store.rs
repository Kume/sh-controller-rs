//! フラッシュ上のキー・値ストア（sequential-storage の薄いラッパー）。
//!
//! ライブラリは、領域が最初は空（全部 0xFF）で、自分しか書き込まないことを前提にしている。
//! 他のファームウェアのデータが残っていると、エラーも出さずにその上へ重ね書きして値を壊すことがある。
//! そこで `open` で全ページを調べ、このストアが書いたものではないページを先に消しておく。
//!
//! それでも `Error::Corrupted` が返ったときは、領域を全部消して使える状態に戻す。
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
    /// ストアを開く。他のファームウェアのデータが残っているページは、ここで消す
    ///
    /// `range` はページ境界に揃った 2 ページ以上の範囲（違反していると panic する）
    pub async fn open(flash: F, range: Range<u32>) -> Self {
        let mut store = Self::new(flash, range);
        if store.erase_foreign_pages().await.is_err() {
            // 消せなかっただけなら、そのまま使ってみる（読み書きのエラーは load / save が返す）
            #[cfg(feature = "defmt")]
            defmt::warn!("storage: failed to check pages");
        }
        store
    }

    fn new(flash: F, range: Range<u32>) -> Self {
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

/// ページの状態を表す目印（先頭と末尾の 1 ワード）と、項目のヘッダーの大きさ
const WORD: u32 = 4;
const HEADER: u32 = 8;

/// このストアが書いたページかどうかの判定。
///
/// sequential-storage のページの形式（item.rs / lib.rs）に合わせている。形式が変わると
/// 正しいページまで消してしまうので、ライブラリを更新したら `healthy_pages_are_kept` のテストで確かめること。
///
/// ```text
/// 目印(4) | 項目 | 項目 | ... | 未使用（全部 0xFF） | 目印(4)
/// 項目 = データの CRC32(4) 長さ(2) 長さの CRC16(2) データ（4 バイト単位に切り上げ）
/// ```
impl<F: MultiwriteNorFlash> KvStore<F> {
    async fn erase_foreign_pages(&mut self) -> Result<(), F::Error> {
        let range = self.map.flash_range();
        for page in range.step_by(F::ERASE_SIZE) {
            if !self.is_own_page(page).await? {
                #[cfg(feature = "defmt")]
                defmt::warn!("storage: erasing foreign page {:#x}", page);
                self.map.flash().erase(page, page + F::ERASE_SIZE as u32).await?;
            }
        }
        Ok(())
    }

    async fn is_own_page(&mut self, page: u32) -> Result<bool, F::Error> {
        let end = page + F::ERASE_SIZE as u32;
        let items_end = end - WORD;
        match self.read_word(page).await? {
            // 未使用のページは全部 0xFF のはず。途中に何かあると、後で重ね書きして壊れる
            0xFFFF_FFFF => return self.is_blank(page, end).await,
            0 => {}
            _ => return Ok(false),
        }
        if !matches!(self.read_word(items_end).await?, 0 | 0xFFFF_FFFF) {
            return Ok(false);
        }

        let mut has_item = false;
        let mut pos = page + WORD;
        while pos + HEADER <= items_end {
            let data_crc = self.read_word(pos).await?;
            let length_word = self.read_word(pos + WORD).await?;
            if data_crc == 0xFFFF_FFFF && length_word == 0xFFFF_FFFF {
                break;
            }
            let [l0, l1, c0, c1] = length_word.to_le_bytes();
            let length = u16::from_le_bytes([l0, l1]) as usize;
            let next = pos + HEADER + (length as u32).next_multiple_of(WORD);
            if crc16(&[l0, l1]) != u16::from_le_bytes([c0, c1]) || next > items_end {
                // 書き込み中の電源断で壊れたヘッダー。ライブラリと同じく 1 ワードずつ読み飛ばす
                pos += WORD;
                continue;
            }
            if let Some(data) = self.buffer.0.get_mut(..length) {
                self.map.flash().read(pos + HEADER, data).await?;
                has_item |= data_crc == crc32(data);
            }
            pos = next;
        }
        // 正しい項目が 1 つもなければ、残す価値がないので自分のページとはみなさない（空のページは除く）
        Ok(self.is_blank(pos, items_end).await? && (has_item || pos == page + WORD))
    }

    async fn is_blank(&mut self, mut from: u32, to: u32) -> Result<bool, F::Error> {
        while from < to {
            if self.read_word(from).await? != 0xFFFF_FFFF {
                return Ok(false);
            }
            from += WORD;
        }
        Ok(true)
    }

    async fn read_word(&mut self, address: u32) -> Result<u32, F::Error> {
        let mut word = [0; WORD as usize];
        self.map.flash().read(address, &mut word).await?;
        Ok(u32::from_le_bytes(word))
    }
}

/// sequential-storage の `crc16` と同じ計算
fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFF;
    for byte in data {
        crc ^= u16::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0x1A2E } else { crc >> 1 };
        }
    }
    match !crc {
        0xFFFF => 0xFFFE,
        crc => crc,
    }
}

/// sequential-storage の `adapted_crc32` と同じ計算（0 は「消去済み」の意味なので避ける）
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xEEEE_EEEE;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0x82F6_3B78 } else { crc >> 1 };
        }
    }
    match !crc {
        0 => 1,
        crc if matches!(crc as u8, 0 | 0xFF) => crc ^ 1,
        crc => crc,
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
    /// XIAO nRF52840 の App Data 領域。LITTLEFS_OFFSET から後ろは、Arduino（Bluefruit）のファームウェアが
    /// ファイルシステム（LittleFS）に使う場所
    const BASE: u32 = 0xE_A000;
    const RANGE: Range<u32> = 0xE_A000..0xF_4000;
    const LITTLEFS_OFFSET: usize = 0x3000;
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
        /// あと何ワード書いたら失敗するか（電源断のまね）
        words_left: usize,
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
            let start = (offset - BASE) as usize;
            for (dst, src) in self.data[start..].chunks_mut(4).zip(bytes.chunks(4)) {
                self.words_left = self.words_left.checked_sub(1).ok_or(FlashFailed)?;
                for (dst, src) in dst.iter_mut().zip(src) {
                    *dst &= src;
                }
            }
            Ok(())
        }
    }

    impl MultiwriteNorFlash for RamFlash {}

    fn store(data: Vec<u8>) -> KvStore<RamFlash> {
        KvStore::new(RamFlash { data, words_left: usize::MAX }, RANGE)
    }

    fn open(data: Vec<u8>) -> KvStore<RamFlash> {
        block_on(KvStore::open(RamFlash { data, words_left: usize::MAX }, RANGE))
    }

    fn load(store: &mut KvStore<RamFlash>, key: u8) -> Option<Vec<u8>> {
        let mut out = [0; MAX_CONFIG_SIZE];
        block_on(store.load(key, &mut out)).unwrap().map(|len| out[..len].to_vec())
    }

    /// 全ページが「満杯」の目印になっている状態。ライブラリ自身では直せず Corrupted を返し続ける
    fn all_pages_closed() -> Vec<u8> {
        let mut data = vec![0xFF; TOTAL];
        for page in data.chunks_mut(PAGE) {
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
        assert!(store.map.flash().data.iter().all(|b| *b == 0xFF));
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

    /// テスト用の擬似乱数（xorshift）
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 16) % n) as usize
        }
    }

    /// 他のファームウェアの残りデータのまね。128 バイト（LittleFS のブロック）ごとに、
    /// 途中まで書いてあるか空き。値は乱数か 0
    fn pollute(data: &mut [u8], rng: &mut Rng) {
        let fill = [5, 20, 50, 100][rng.below(4)];
        data.fill(0xFF);
        for block in data.chunks_mut(128) {
            if rng.below(100) < fill {
                let len = 1 + rng.below(128);
                for b in &mut block[..len] {
                    *b = if rng.below(3) == 0 { 0 } else { rng.below(256) as u8 };
                }
            }
        }
    }

    const CONFIG: [u8; 300] = [0x5A; 300];

    /// 領域を 1 周以上するまでペアリング情報を書き直し、毎回どちらの値も読めることを確かめる
    fn assert_keeps_working(store: &mut KvStore<RamFlash>) {
        for i in 0..400u32 {
            let bond = [i as u8; 116];
            block_on(store.save(1, &bond)).unwrap();
            assert_eq!(load(store, 1).as_deref(), Some(&bond[..]), "bond {i}");
            assert_eq!(load(store, 0).as_deref(), Some(&CONFIG[..]), "config {i}");
        }
    }

    #[test]
    fn works_on_leftovers_of_other_firmware() {
        let mut rng = Rng(0x1234_5678);
        for round in 0..200 {
            let mut data = vec![0xFF; TOTAL];
            // 半分は LittleFS の場所だけ、残りは全体が汚れている
            let start = if round % 2 == 0 { LITTLEFS_OFFSET } else { 0 };
            pollute(&mut data[start..], &mut rng);
            let mut store = open(data);
            assert_eq!(load(&mut store, 0), None);
            block_on(store.save(0, &CONFIG)).unwrap();
            assert_keeps_working(&mut store);
        }
    }

    /// `open` の検査がないと、残りデータの上では値を失う（この検査が必要な理由）
    #[test]
    fn library_alone_loses_data_on_leftovers() {
        let mut rng = Rng(0x1234_5678);
        let lost = (0..100).filter(|_| {
            let mut data = vec![0xFF; TOTAL];
            pollute(&mut data[LITTLEFS_OFFSET..], &mut rng);
            let mut store = store(data);
            block_on(store.save(0, &CONFIG)).is_ok() && load(&mut store, 0).as_deref() != Some(&CONFIG[..])
        });
        assert!(lost.count() > 0);
    }

    /// このファーム → 他のファーム → このファームと書き換えた場合。前に保存した設定がまだ残っていれば使える
    #[test]
    fn works_after_switching_back_and_forth() {
        let mut rng = Rng(0x8765_4321);
        for _ in 0..100 {
            let mut store = open(vec![0xFF; TOTAL]);
            block_on(store.save(0, &CONFIG)).unwrap();
            let mut data = store.map.flash().data.clone();
            pollute(&mut data[LITTLEFS_OFFSET..], &mut rng);
            let mut store = open(data);
            assert_eq!(load(&mut store, 0).as_deref(), Some(&CONFIG[..]));
            assert_keeps_working(&mut store);
        }
    }

    /// 自分で書いたページは、再起動しても 1 バイトも変えない
    #[test]
    fn healthy_pages_are_kept() {
        let mut data = vec![0xFF; TOTAL];
        for i in 0..1000usize {
            let mut store = open(data.clone());
            assert!(store.map.flash().data == data, "changed at {i}");
            let key = (i % 5 == 0) as u8;
            block_on(store.save(key, &vec![i as u8; 1 + i * 37 % MAX_CONFIG_SIZE])).unwrap();
            data = store.map.flash().data.clone();
        }
    }

    /// 保存中のどの時点で電源が切れても、もう一方の値は消えず、その後も保存できる
    #[test]
    fn survives_power_loss_during_save() {
        let mut before = open(vec![0xFF; TOTAL]);
        block_on(before.save(0, &CONFIG)).unwrap();
        // ページの切り替えと古いページの整理を含むよう、1 周分の保存それぞれで試す
        for i in 0..400u32 {
            let data = before.map.flash().data.clone();
            for words in (0..).step_by(if i % 30 == 0 { 1 } else { 7 }) {
                let mut store = open(data.clone());
                store.map.flash().words_left = words;
                let done = block_on(store.save(1, &[i as u8; 116])).is_ok();
                let mut store = open(store.map.flash().data.clone());
                assert_eq!(load(&mut store, 0).as_deref(), Some(&CONFIG[..]), "save {i}, {words} words");
                block_on(store.save(1, &[1, 2, 3])).unwrap();
                assert_eq!(load(&mut store, 1), Some(vec![1, 2, 3]));
                assert_eq!(load(&mut store, 0).as_deref(), Some(&CONFIG[..]));
                if done {
                    break;
                }
            }
            block_on(before.save(1, &[i as u8; 116])).unwrap();
        }
    }

    /// 一時的な書き込み失敗では、保存済みのデータを消さない
    #[test]
    fn flash_failure_does_not_erase() {
        let mut store = store(vec![0xFF; TOTAL]);
        block_on(store.save(0, &[1, 2, 3])).unwrap();
        store.map.flash().words_left = 0;
        assert!(matches!(block_on(store.save(0, &[4, 5, 6])), Err(Error::Storage { .. })));
        assert_eq!(load(&mut store, 0), Some(vec![1, 2, 3]));
    }
}
