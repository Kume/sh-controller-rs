//! 処理ロジックの調整用パラメータ。
//!
//! ファームウェアは常に [`Params::DEFAULT`]（C++ 版と同じ値）を使う。
//! 再生ツール（`sim` / `sim-wasm`）では値を変えて、ロジックを作り直さずに影響を試せる。

use crate::rotation::DEFAULT_HYSTERESIS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// スティックの倒し量（x² + y²）がこれ以下なら中央とみなす
    pub stick_center_threshold: f32,
    /// 回転（スティック・ジャイロ共通）で、向きが変わった直後に分割点を余分に越えなければならない量
    pub rotation_hysteresis: f32,
    /// ジャイロの角速度の単位換算 [dps / 単位]。sh-config の分割数はこの値（300）を前提に作られている
    pub gyro_dps_per_unit: f32,
}

impl Params {
    pub const DEFAULT: Self =
        Self { stick_center_threshold: 0.6, rotation_hysteresis: DEFAULT_HYSTERESIS, gyro_dps_per_unit: 300.0 };
}

impl Default for Params {
    fn default() -> Self {
        Self::DEFAULT
    }
}
