//! 録画した生値を `shared` の処理ロジック（ファームウェアと同じコード）で再生する。
//!
//! - ホストでは `cargo test` のスナップショットテスト（`tests/snapshots.rs`）から使う
//! - ブラウザでは `sim-wasm` 経由で sh-config のデバッグページから使う
//!
//! 再生はファームウェアの `input_task` と同じ順番で行う:
//! 1 tick ごとにボタン・スティック・ジャイロを読み、`Controller::tick` を 1 回呼ぶ。

pub mod keyname;
pub mod recording;
pub mod snapshot;

use serde::{Deserialize, Serialize};
use shared::config::{Config, KeypadId};
use shared::controller::{Controller, Inputs, KeyQueue, MotionSample};
use shared::pad::PadState;
use shared::params::Params;

pub use recording::{Recording, RecordingError};

/// 再生のしかた。JSON（sh-config から渡す）では省略した項目は既定値になる
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SimOptions {
    /// 処理ロジックのパラメータの上書き（省略した項目は `Params::DEFAULT`）
    pub params: ParamsOverride,
    pub time_span: TimeSpanMode,
    pub gaps: GapMode,
    /// 録画時と別の設定で再生したいときの設定バイナリ（base64）
    pub config: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ParamsOverride {
    pub stick_center_threshold: Option<f32>,
    pub rotation_hysteresis: Option<f32>,
    pub gyro_dps_per_unit: Option<f32>,
    pub gesture_threshold_deg: Option<f32>,
}

impl ParamsOverride {
    pub fn apply(&self) -> Params {
        let d = Params::DEFAULT;
        Params {
            stick_center_threshold: self.stick_center_threshold.unwrap_or(d.stick_center_threshold),
            rotation_hysteresis: self.rotation_hysteresis.unwrap_or(d.rotation_hysteresis),
            gyro_dps_per_unit: self.gyro_dps_per_unit.unwrap_or(d.gyro_dps_per_unit),
            gesture_threshold_deg: self.gesture_threshold_deg.unwrap_or(d.gesture_threshold_deg),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// ジャイロの積分に使う 1 tick の長さ
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeSpanMode {
    /// 1 / tickHz 固定（今のファームウェアと同じ）
    #[default]
    Fixed,
    /// 録画の tUs の差（実際の間隔）。最初のサンプルは 1 / tickHz
    Measured,
}

/// 取りこぼし（seq の飛び）の扱い
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GapMode {
    /// 抜けた tick は直前の入力のまま処理する（実機で起きたことに近い）
    #[default]
    Hold,
    /// 抜けた tick は無かったものとして詰める
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyEvent {
    pub seq: u16,
    pub t_us: u32,
    pub modifier: u8,
    pub key: u8,
}

impl KeyEvent {
    pub fn is_release(&self) -> bool {
        self.modifier == 0 && self.key == 0
    }
}

/// tick ごとの途中経過。グラフ用に列ごとの配列で持つ
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    pub seq: Vec<u16>,
    pub t_us: Vec<u32>,
    /// 補った tick（取りこぼしを Hold で埋めたもの）なら true
    pub filled: Vec<bool>,
    pub buttons: Vec<u16>,
    /// 換算後のスティック (x, y)。-1.0〜1.0
    pub stick: Vec<[f32; 2]>,
    /// 換算後の角速度（`gyroDpsPerUnit` dps = 1.0）。ジャイロ無しなら null
    pub gyro_units: Vec<Option<[f32; 3]>>,
    pub combination: Vec<u8>,
    /// 有効な通常ボタンの位置 + 1（0 = なし）
    pub button: Vec<u8>,
    pub gyro_rotation_total: Vec<Option<[f32; 3]>>,
    pub gyro_rotation_count: Vec<Option<[i32; 3]>>,
    pub locked_axis: Vec<Option<u8>>,
    /// ジェスチャーボタンを押してからの軸ごとの回転量 [度]
    pub gesture_angle_deg: Vec<Option<[f32; 3]>>,
    /// ジェスチャーで決まった軸
    pub gesture_axis: Vec<Option<u8>>,
    pub stick_angle: Vec<Option<f32>>,
    pub stick_rotation_total: Vec<Option<f32>>,
    pub stick_rotation_count: Vec<Option<i32>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    /// 直前に届いた seq
    pub after_seq: u16,
    pub missing: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceOutputMatch {
    pub matches: bool,
    /// 最初に食い違ったキーの位置（`keys` / `deviceOutput` の添字）
    pub first_difference: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimResult {
    pub params: ParamsJson,
    pub keys: Vec<KeyEvent>,
    pub trace: Trace,
    pub gaps: Vec<Gap>,
    /// 録画に deviceOutput があるときの突き合わせ結果
    pub device_output_match: Option<DeviceOutputMatch>,
}

/// 実際に使ったパラメータ（JSON 用の写し）
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamsJson {
    pub stick_center_threshold: f32,
    pub rotation_hysteresis: f32,
    pub gyro_dps_per_unit: f32,
    pub gesture_threshold_deg: f32,
}

impl From<Params> for ParamsJson {
    fn from(p: Params) -> Self {
        Self {
            stick_center_threshold: p.stick_center_threshold,
            rotation_hysteresis: p.rotation_hysteresis,
            gyro_dps_per_unit: p.gyro_dps_per_unit,
            gesture_threshold_deg: p.gesture_threshold_deg,
        }
    }
}

#[derive(Debug)]
pub enum SimError {
    Recording(RecordingError),
    UnknownKeypad(u16),
    Config(shared::config::ConfigError),
}

impl core::fmt::Display for SimError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Recording(e) => write!(f, "{e}"),
            Self::UnknownKeypad(id) => write!(f, "未知のキーパッド ID {id:#06x}"),
            Self::Config(e) => write!(f, "設定データを解析できない: {e:?}"),
        }
    }
}

impl std::error::Error for SimError {}

impl From<RecordingError> for SimError {
    fn from(e: RecordingError) -> Self {
        Self::Recording(e)
    }
}

/// 1 tick 分の入力
struct TickInputs {
    buttons: u16,
    stick: (f32, f32),
}

impl Inputs for TickInputs {
    fn button(&self, index: u8) -> bool {
        index < 16 && self.buttons & (1 << index) != 0
    }

    fn stick(&self, _index: usize) -> (f32, f32) {
        self.stick
    }
}

/// 全機種を受け付ける（録画の keypadId の機種で解析する）
const ALL_KEYPADS: &[KeypadId] = &[
    KeypadId::ShControllerNrf52,
    KeypadId::ShControllerNrf52XiaoR,
    KeypadId::ShControllerNrf52XiaoL,
    KeypadId::ShControllerNrf52XiaoSenseR,
    KeypadId::ShControllerNrf52XiaoSenseL,
    KeypadId::JoyConL,
    KeypadId::JoyConR,
];

pub fn simulate(rec: &Recording, options: &SimOptions) -> Result<SimResult, SimError> {
    rec.validate()?;
    if KeypadId::from_u16(rec.meta.keypad_id).is_none() {
        return Err(SimError::UnknownKeypad(rec.meta.keypad_id));
    }
    let config_bytes = match &options.config {
        Some(b64) => recording::base64_decode(b64)?,
        None => rec.config_bytes()?,
    };
    let config = Config::parse(&config_bytes, ALL_KEYPADS).map_err(SimError::Config)?;

    let params = options.params.apply();
    let mut controller = Controller::with_params(params);
    let mut queue = KeyQueue::new();
    let mut keys = Vec::new();
    let mut trace = Trace::default();
    let mut gaps = Vec::new();

    let s = &rec.samples;
    let fixed_span = 1.0f32 / rec.meta.tick_hz;
    let tick_us = 1_000_000.0 / rec.meta.tick_hz as f64;
    let dps_per_lsb = rec.meta.gyro.as_ref().map(|g| g.dps_per_lsb).unwrap_or(shared::imu::LSM6DS3_DPS_PER_LSB_2000);

    let mut run_tick = |seq: u16, t_us: u32, filled: bool, i: usize, time_span_s: f32| {
        let pad = PadState { buttons: 0, stick_x: s.stick_x[i], stick_y: s.stick_y[i] };
        let inputs = TickInputs { buttons: s.buttons[i], stick: pad.stick() };
        let gyro = s.gyro.as_ref().map(|g| shared::imu::gyro_raw_to_units(g[i], dps_per_lsb, params.gyro_dps_per_unit));
        let motion = gyro.map(|gyro| MotionSample { time_span_s, gyro });
        controller.tick(&config, &inputs, motion.as_slice(), &mut queue);
        while let Some(k) = queue.pop_front() {
            keys.push(KeyEvent { seq, t_us, modifier: k.modifier, key: k.key_code });
        }

        let d = controller.debug_state();
        trace.seq.push(seq);
        trace.t_us.push(t_us);
        trace.filled.push(filled);
        trace.buttons.push(s.buttons[i]);
        trace.stick.push([inputs.stick.0, inputs.stick.1]);
        trace.gyro_units.push(gyro);
        trace.combination.push(d.combination);
        trace.button.push(d.button);
        trace.gyro_rotation_total.push(d.gyro_rotation.map(|r| r.total));
        trace.gyro_rotation_count.push(d.gyro_rotation.map(|r| r.count));
        trace.locked_axis.push(d.gyro_rotation.and_then(|r| r.locked_axis));
        trace.gesture_angle_deg.push(d.gesture.map(|g| g.angle_deg));
        trace.gesture_axis.push(d.gesture.and_then(|g| g.axis));
        trace.stick_angle.push(d.stick_rotation.map(|r| r.last_angle));
        trace.stick_rotation_total.push(d.stick_rotation.map(|r| r.total));
        trace.stick_rotation_count.push(d.stick_rotation.map(|r| r.count));
    };

    for i in 0..s.seq.len() {
        let mut time_span_s = fixed_span;
        if i > 0 {
            let missing = s.seq[i].wrapping_sub(s.seq[i - 1]).wrapping_sub(1) as u32;
            if missing > 0 {
                gaps.push(Gap { after_seq: s.seq[i - 1], missing });
                if options.gaps == GapMode::Hold {
                    for k in 1..=missing {
                        let t = s.t_us[i - 1].wrapping_add((tick_us * k as f64) as u32);
                        let span = match options.time_span {
                            TimeSpanMode::Fixed => fixed_span,
                            TimeSpanMode::Measured => (tick_us / 1e6) as f32,
                        };
                        run_tick(s.seq[i - 1].wrapping_add(k as u16), t, true, i - 1, span);
                    }
                }
            }
            if options.time_span == TimeSpanMode::Measured {
                let dt_us = s.t_us[i].wrapping_sub(s.t_us[i - 1]) as f64;
                // Hold で埋めた分の時間は、埋めた tick ですでに使っている
                let used = if options.gaps == GapMode::Hold { tick_us * missing as f64 } else { 0.0 };
                time_span_s = ((dt_us - used).max(0.0) / 1e6) as f32;
            }
        }
        run_tick(s.seq[i], s.t_us[i], false, i, time_span_s);
    }

    let device_output_match = rec.device_output.as_ref().map(|expected| {
        let first_difference = (0..keys.len().max(expected.len())).find(|&j| match (keys.get(j), expected.get(j)) {
            (Some(a), Some(b)) => a.seq != b.seq || a.modifier != b.modifier || a.key != b.key,
            _ => true,
        });
        DeviceOutputMatch { matches: first_difference.is_none(), first_difference }
    });

    Ok(SimResult { params: params.into(), keys, trace, gaps, device_output_match })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str) -> Recording {
        let path = format!("{}/../recordings/{name}.shrec.json", env!("CARGO_MANIFEST_DIR"));
        Recording::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn default_options_use_firmware_params() {
        let rec = load("synthetic-gyro-x-lock-steps");
        let r = simulate(&rec, &SimOptions::default()).unwrap();
        assert_eq!(r.params, Params::DEFAULT.into());
        assert_eq!(r.trace.seq.len(), rec.samples.seq.len());
    }

    #[test]
    fn params_override_changes_result() {
        let rec = load("synthetic-gyro-split-point-jitter");
        let base = simulate(&rec, &SimOptions::default()).unwrap();
        // 分割数を半分の感度にすると、出るキーが減る
        let options = SimOptions {
            params: ParamsOverride { gyro_dps_per_unit: Some(600.0), ..Default::default() },
            ..Default::default()
        };
        let slow = simulate(&rec, &options).unwrap();
        assert!(slow.keys.len() < base.keys.len());
    }

    #[test]
    fn gesture_threshold_can_be_changed() {
        let rec = load("synthetic-gyro-gesture");
        let options = SimOptions {
            params: ParamsOverride { gesture_threshold_deg: Some(1000.0), ..Default::default() },
            ..Default::default()
        };
        assert!(!simulate(&rec, &SimOptions::default()).unwrap().keys.is_empty());
        assert!(simulate(&rec, &options).unwrap().keys.is_empty());
    }

    #[test]
    fn gap_modes() {
        let rec = load("synthetic-gyro-gap");
        let hold = simulate(&rec, &SimOptions::default()).unwrap();
        assert_eq!(hold.gaps, [Gap { after_seq: 29, missing: 5 }]);
        assert_eq!(hold.trace.seq.len(), rec.samples.seq.len() + 5);
        assert_eq!(hold.trace.filled.iter().filter(|&&f| f).count(), 5);
        let skip = simulate(&rec, &SimOptions { gaps: GapMode::Skip, ..Default::default() }).unwrap();
        assert_eq!(skip.trace.seq.len(), rec.samples.seq.len());
    }

    #[test]
    fn measured_time_span_is_close_to_fixed() {
        // 合成録画の揺れは ±300µs なので、実測の間隔でも出るキーの数は変わらない
        let rec = load("synthetic-gyro-x-lock-steps");
        let fixed = simulate(&rec, &SimOptions::default()).unwrap();
        let measured = simulate(&rec, &SimOptions { time_span: TimeSpanMode::Measured, ..Default::default() }).unwrap();
        let presses = |r: &SimResult| r.keys.iter().filter(|k| !k.is_release()).count();
        assert_eq!(presses(&fixed), presses(&measured));
    }

    #[test]
    fn device_output_comparison() {
        let mut rec = load("synthetic-stick-four-direction-sweep");
        let r = simulate(&rec, &SimOptions::default()).unwrap();
        rec.device_output =
            Some(r.keys.iter().map(|k| recording::KeyEventRecord { seq: k.seq, modifier: k.modifier, key: k.key }).collect());
        let same = simulate(&rec, &SimOptions::default()).unwrap();
        assert_eq!(same.device_output_match, Some(DeviceOutputMatch { matches: true, first_difference: None }));
        rec.device_output.as_mut().unwrap()[2].key ^= 1;
        let differs = simulate(&rec, &SimOptions::default()).unwrap();
        assert_eq!(differs.device_output_match, Some(DeviceOutputMatch { matches: false, first_difference: Some(2) }));
    }

    #[test]
    fn options_json_defaults() {
        let o: SimOptions = serde_json::from_str(r#"{"params":{"rotationHysteresis":0.5},"gaps":"skip"}"#).unwrap();
        assert_eq!(o.params.rotation_hysteresis, Some(0.5));
        assert_eq!(o.gaps, GapMode::Skip);
        assert_eq!(o.time_span, TimeSpanMode::Fixed);
    }
}
