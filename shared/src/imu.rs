//! IMU の生値から [`crate::controller::MotionSample`] の単位への換算。
//!
//! ファームウェア（実機）と再生ツールで同じ式を使うため、ここに置く。

/// LSM6DS3 / LSM6DS3TR-C を ±2000 dps で使うときの感度 [dps/LSB]
pub const LSM6DS3_DPS_PER_LSB_2000: f32 = 0.07;

/// ジャイロの生値（LSB）を、`dps_per_unit` [dps] を 1.0 とする角速度にする
pub fn gyro_raw_to_units(raw: [i16; 3], dps_per_lsb: f32, dps_per_unit: f32) -> [f32; 3] {
    raw.map(|v| v as f32 * dps_per_lsb / dps_per_unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_like_cpp_version() {
        // C++ 版: imu.readFloatGyroX() / 300（readFloatGyroX は LSB × 0.07）
        let units = gyro_raw_to_units([4286, -4286, 0], LSM6DS3_DPS_PER_LSB_2000, 300.0);
        assert!((units[0] - 1.0).abs() < 1e-3);
        assert!((units[1] + 1.0).abs() < 1e-3);
        assert_eq!(units[2], 0.0);
    }
}
