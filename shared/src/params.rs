//! 処理ロジックの調整用パラメータ。
//!
//! ファームウェアは [`Params::DEFAULT`] を使う。スティックの値が小さい個体用のビルド（RP2040 版の
//! `tilt50` フィーチャー）だけは [`Params::TILT50`] を使う。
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
    /// ジェスチャー: ボタンを押してからこの角度 [度] 以上回したら、その軸と向きに決める
    pub gesture_threshold_deg: f32,
}

impl Params {
    pub const DEFAULT: Self = Self {
        stick_center_threshold: 0.6,
        rotation_hysteresis: DEFAULT_HYSTERESIS,
        gyro_dps_per_unit: 300.0,
        // sh-config の Joy-Con テスト画面（0.05 回転）と同じ角度
        gesture_threshold_deg: 18.0,
    };

    /// スティックの値が小さい個体用。全倒しの 50% を超えたら倒したとみなす（既定は約 77%）。
    /// 4 方向 / 8 方向 / 回転のどれにも効く
    ///
    /// Rust メモ: `..Self::DEFAULT` は「残りの項目は DEFAULT と同じ」（TypeScript の `{...DEFAULT, x: 1}` に近い）。
    pub const TILT50: Self = Self { stick_center_threshold: 0.5 * 0.5, ..Self::DEFAULT };
}

impl Default for Params {
    fn default() -> Self {
        Self::DEFAULT
    }
}
