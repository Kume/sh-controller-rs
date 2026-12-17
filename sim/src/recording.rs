//! 録画ファイル（`*.shrec.json`）の形式 v1。
//!
//! 生値は整数のまま、列ごとの配列で持つ。換算はすべて再生側で行う。
//! 形式の説明は `recordings/README.md`。

use base64::Engine;
use serde::{Deserialize, Serialize};

pub const FORMAT_NAME: &str = "sh-input-recording";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub format: String,
    pub version: u32,
    pub meta: Meta,
    /// 設定バイナリ（sh-config の encodeSHConfig の出力、format version 1）の base64
    pub config: String,
    pub samples: Samples,
    /// デバイスが実際に作ったキー。再生結果との突き合わせ用（無ければ突き合わせない）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_output: Option<Vec<KeyEventRecord>>,
    /// 録画中に付けた目印
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_at: Option<String>,
    /// `ble-debug-stream`、`webhid-joycon`、`synthetic` など
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<Firmware>,
    pub keypad_id: u16,
    /// 入力処理の周期 [Hz]。ファームウェアは 60
    pub tick_hz: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gyro: Option<GyroMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Firmware {
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GyroMeta {
    pub sensor: String,
    pub range_dps: f32,
    /// 生値 1 あたりの角速度 [dps]
    pub dps_per_lsb: f32,
    pub odr_hz: f32,
}

/// 1 tick ごとの生値。どの配列も同じ長さ
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Samples {
    /// tick の連番（u16 で一周する）。飛んでいれば取りこぼし
    pub seq: Vec<u16>,
    /// 起動からの時刻 [µs]（u32 で一周する）
    pub t_us: Vec<u32>,
    /// bit i = 設定データのボタン番号 i
    pub buttons: Vec<u16>,
    /// パッド基板のスティック生値（中心 0x200）
    pub stick_x: Vec<u16>,
    pub stick_y: Vec<u16>,
    /// ジャイロ生値 [LSB]（x, y, z）。ジャイロの無い機種は null
    #[serde(default)]
    pub gyro: Option<Vec<[i16; 3]>>,
    /// 加速度生値 [LSB]。読んでいなければ null（今の再生では使わない）
    #[serde(default)]
    pub accel: Option<Vec<[i16; 3]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyEventRecord {
    pub seq: u16,
    pub modifier: u8,
    pub key: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub seq: u16,
    pub label: String,
}

#[derive(Debug)]
pub enum RecordingError {
    Json(serde_json::Error),
    UnknownFormat(String),
    UnsupportedVersion(u32),
    /// 列の長さがそろっていない（列名）
    LengthMismatch(&'static str),
    InvalidConfigBase64,
}

impl core::fmt::Display for RecordingError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "JSON として読めない: {e}"),
            Self::UnknownFormat(name) => write!(f, "録画ファイルではない (format = {name:?})"),
            Self::UnsupportedVersion(v) => write!(f, "未対応の録画形式バージョン {v}"),
            Self::LengthMismatch(column) => write!(f, "samples.{column} の長さが seq と違う"),
            Self::InvalidConfigBase64 => write!(f, "config が base64 として読めない"),
        }
    }
}

impl std::error::Error for RecordingError {}

impl Recording {
    pub fn from_json(text: &str) -> Result<Self, RecordingError> {
        let rec: Self = serde_json::from_str(text).map_err(RecordingError::Json)?;
        rec.validate()?;
        Ok(rec)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("Recording は必ず JSON にできる")
    }

    pub fn validate(&self) -> Result<(), RecordingError> {
        if self.format != FORMAT_NAME {
            return Err(RecordingError::UnknownFormat(self.format.clone()));
        }
        if self.version != FORMAT_VERSION {
            return Err(RecordingError::UnsupportedVersion(self.version));
        }
        let s = &self.samples;
        let n = s.seq.len();
        let check = |len: usize, name: &'static str| if len == n { Ok(()) } else { Err(RecordingError::LengthMismatch(name)) };
        check(s.t_us.len(), "tUs")?;
        check(s.buttons.len(), "buttons")?;
        check(s.stick_x.len(), "stickX")?;
        check(s.stick_y.len(), "stickY")?;
        if let Some(g) = &s.gyro {
            check(g.len(), "gyro")?;
        }
        if let Some(a) = &s.accel {
            check(a.len(), "accel")?;
        }
        self.config_bytes()?;
        Ok(())
    }

    pub fn config_bytes(&self) -> Result<Vec<u8>, RecordingError> {
        base64_decode(&self.config)
    }

    pub fn encode_config(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }
}

pub(crate) fn base64_decode(text: &str) -> Result<Vec<u8>, RecordingError> {
    base64::engine::general_purpose::STANDARD.decode(text).map_err(|_| RecordingError::InvalidConfigBase64)
}
