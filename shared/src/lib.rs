//! 全ボード共通のロジック。
//!
//! - HAL（embassy-nrf / embassy-rp など）には依存しない
//! - `no_std` だが、`cargo test` ではホスト PC 上で std 付きでテストできる
//!
//! 今後ここに「設定データの構造とシリアライズ」「設定コマンドのプロトコル」などを足していく。
#![cfg_attr(not(test), no_std)]

pub mod battery;
pub mod uuid;
