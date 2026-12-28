//! RP2040 版でフラッシュに保存する設定の形式（C++ 版 RP2040 ファームウェアの `Flash.cpp` と同じ）。
//!
//! nRF 版は sequential-storage（[`crate::kv_store`]）を使うが、RP2040 版は C++ 版と同じ形式で保存する。
//!
//! ```text
//! [固定パターン 16 バイト][設定バイナリ（最大 512 バイト）][残りは 0xFF]
//! ```
//!
//! 固定パターンが一致しなければ「保存されていない」とみなす。どのアドレスに書くかはボード側で決める
//! （XIAO RP2040 はフラッシュ先頭から 0x1F0000）。C++ 版と同じ形式なので、ファームウェアを C++ 版と
//! 入れ替えても設定が残る。
//!
//! C++ 版は 1 ページ (256 バイト) しか書いていなかったため、240 バイトを超える設定が保存できなかった。
//! Rust 版は [`IMAGE_SIZE`] バイト全部を書く。

use crate::config::MAX_CONFIG_SIZE;

/// このファームウェアが保存したデータであることを示す固定パターン（C++ 版と同じ値）。**変えない。**
pub const MAGIC: [u8; 16] = [0x94, 0x2c, 0x21, 0x63, 0x76, 0x68, 0x47, 0x5d, 0xb7, 0xc6, 0x44, 0x3d, 0x64, 0xde, 0x55, 0x5b];

/// 書き込むデータの大きさ（256 バイトのページ 3 枚分。固定パターン + 設定の最大 512 バイトが収まる）。
pub const IMAGE_SIZE: usize = 768;

const _: () = assert!(MAGIC.len() + MAX_CONFIG_SIZE <= IMAGE_SIZE);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TooLarge;

/// 保存用のデータを作る。
pub fn build_image(config: &[u8]) -> Result<[u8; IMAGE_SIZE], TooLarge> {
    if config.len() > MAX_CONFIG_SIZE {
        return Err(TooLarge);
    }
    let mut image = [0xffu8; IMAGE_SIZE];
    image[..MAGIC.len()].copy_from_slice(&MAGIC);
    image[MAGIC.len()..MAGIC.len() + config.len()].copy_from_slice(config);
    Ok(image)
}

/// フラッシュから読んだデータから設定バイナリの部分を取り出す。保存されていなければ `None`。
///
/// 設定の長さは保存していないので、固定パターンの後ろを全部返す（設定の解釈側が必要な分だけ読む）。
pub fn config_bytes(stored: &[u8]) -> Option<&[u8]> {
    // Rust メモ: `strip_prefix` は先頭が一致すれば残りの部分を `Some` で返す
    stored.strip_prefix(&MAGIC[..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let image = build_image(&[1, 0, 4, 0]).unwrap();
        let bytes = config_bytes(&image).unwrap();
        assert_eq!(&bytes[..4], &[1, 0, 4, 0]);
        assert_eq!(bytes[4], 0xff);
        assert_eq!(bytes.len(), IMAGE_SIZE - 16);
    }

    #[test]
    fn erased_flash_is_not_config() {
        assert_eq!(config_bytes(&[0xff; 64]), None);
    }

    #[test]
    fn too_large() {
        assert!(build_image(&[0; 512]).is_ok());
        assert_eq!(build_image(&[0; 513]), Err(TooLarge));
    }
}
