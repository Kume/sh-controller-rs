//! 全ボード共通のロジック。
//!
//! - HAL（embassy-nrf / embassy-rp など）には依存しない
//! - `no_std` だが、`cargo test` ではホスト PC 上で std 付きでテストできる
#![cfg_attr(not(test), no_std)]

pub mod adc;
pub mod bond_record;
pub mod config;
pub mod config_dump;
pub mod config_image;
pub mod controller;
pub mod hid_config;
pub mod imu;
pub mod kv_store;
pub mod pad;
pub mod params;
pub mod rotation;
pub mod uuid;
