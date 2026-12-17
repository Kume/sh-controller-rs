//! 全ボード共通のロジック。
//!
//! - HAL（embassy-nrf / embassy-rp など）には依存しない
//! - `no_std` だが、`cargo test` ではホスト PC 上で std 付きでテストできる
//!
//! - `config` … sh-config の設定バイナリ（format version 1）の解釈
//! - `keyboard` … キー入力 1 つ分の値
//! - `pad_board` … 入力基板（I2C）のパケットの解釈
//! - `storage` … フラッシュに保存する設定の形式（C++ 版と互換）
#![cfg_attr(not(test), no_std)]

pub mod adc;
pub mod config;
pub mod keyboard;
pub mod pad_board;
pub mod storage;
pub mod uuid;
