//! XIAO nRF52840 Sense の IMU（LSM6DS3TR-C）からジャイロの値を読む。
//!
//! 基板内部の I2C（SDA = P0.07、SCL = P0.27）につながっていて、電源は P1.08 から供給する
//! （Seeed の Arduino コアの variant.h より。実機では未確認）。
//!
//! 設定値は C++ 版が使っていた SparkFun ライブラリの既定値に合わせている:
//! 測定範囲 ±2000 dps、出力レート 416Hz。

use defmt::{info, warn};
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::twim::{self, Twim};
use embassy_nrf::{Peri, bind_interrupts, peripherals};
use embassy_time::{Duration, Timer, with_timeout};
use static_cell::StaticCell;

bind_interrupts!(struct Irqs {
    TWISPI1 => twim::InterruptHandler<peripherals::TWISPI1>;
});

const ADDRESS: u8 = 0x6a;
const REG_WHO_AM_I: u8 = 0x0f;
const REG_CTRL2_G: u8 = 0x11;
const REG_OUTX_L_G: u8 = 0x22;
/// LSM6DS3TR-C の WHO_AM_I の値（無印の LSM6DS3 は 0x69）
const WHO_AM_I_VALUES: [u8; 2] = [0x6a, 0x69];
/// ODR 416Hz（0110）+ ±2000 dps（11）
const CTRL2_G_VALUE: u8 = 0b0110_1100;
/// ±2000 dps のときの感度 [dps/LSB]
const DPS_PER_LSB: f32 = shared::imu::LSM6DS3_DPS_PER_LSB_2000;

const TIMEOUT: Duration = Duration::from_millis(5);

pub struct Imu {
    twim: Twim<'static>,
    _power: Output<'static>,
}

impl Imu {
    /// IMU の電源を入れて初期化する。応答がなければ None（Sense ではない XIAO など）
    pub async fn new(
        twim: Peri<'static, peripherals::TWISPI1>,
        sda: Peri<'static, peripherals::P0_07>,
        scl: Peri<'static, peripherals::P0_27>,
        power: Peri<'static, peripherals::P1_08>,
    ) -> Option<Self> {
        let power = Output::new(power, Level::High, OutputDrive::HighDrive);
        Timer::after_millis(10).await;

        static TX_BUF: StaticCell<[u8; 4]> = StaticCell::new();
        let mut config = twim::Config::default();
        config.frequency = twim::Frequency::K400;
        let twim = Twim::new(twim, Irqs, sda, scl, config, TX_BUF.init([0; 4]));
        let mut imu = Self { twim, _power: power };

        let mut who = [0u8];
        match with_timeout(TIMEOUT, imu.twim.write_read(ADDRESS, &[REG_WHO_AM_I], &mut who)).await {
            Ok(Ok(())) if WHO_AM_I_VALUES.contains(&who[0]) => {}
            Ok(Ok(())) => {
                warn!("imu: unexpected WHO_AM_I {=u8:x}", who[0]);
                return None;
            }
            _ => {
                warn!("imu: not found");
                return None;
            }
        }
        if !matches!(with_timeout(TIMEOUT, imu.twim.write(ADDRESS, &[REG_CTRL2_G, CTRL2_G_VALUE])).await, Ok(Ok(()))) {
            warn!("imu: init failed");
            return None;
        }
        info!("imu: ready");
        Some(imu)
    }

    /// 角速度 (x, y, z) を `MotionSample::gyro` の単位で返す。読めなければ None
    pub async fn read_gyro(&mut self) -> Option<[f32; 3]> {
        let mut raw = [0u8; 6];
        match with_timeout(TIMEOUT, self.twim.write_read(ADDRESS, &[REG_OUTX_L_G], &mut raw)).await {
            Ok(Ok(())) => {
                let axis = |i: usize| i16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
                // 換算式は再生ツールと共通（C++ 版と同じ dps / 300）
                Some(shared::imu::gyro_raw_to_units(
                    [axis(0), axis(1), axis(2)],
                    DPS_PER_LSB,
                    shared::params::Params::DEFAULT.gyro_dps_per_unit,
                ))
            }
            _ => None,
        }
    }
}
