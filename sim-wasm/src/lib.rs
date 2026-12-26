//! `sim` を JavaScript から呼べるようにする薄い層。
//!
//! やりとりはすべて JSON 文字列にしている（型の変換を wasm-bindgen に任せず、
//! 録画ファイルと同じ形をそのまま渡せるようにするため）。
//!
//! ビルド: `wasm-pack build sim-wasm --target web --release`
//! → `sim-wasm/pkg/` に `.wasm` と JS / TypeScript の型定義ができる。
//!
//! ```ts
//! import init, {simulate, snapshot} from './pkg/sim_wasm.js';
//! await init();
//! const result = JSON.parse(simulate(recordingJson, JSON.stringify({params: {rotationHysteresis: 0.3}})));
//! ```

use wasm_bindgen::prelude::*;

fn parse(recording_json: &str, options_json: &str) -> Result<(sim::Recording, sim::SimOptions), String> {
    let rec = sim::Recording::from_json(recording_json).map_err(|e| e.to_string())?;
    let options = if options_json.trim().is_empty() {
        sim::SimOptions::default()
    } else {
        serde_json::from_str(options_json).map_err(|e| format!("options を読めない: {e}"))?
    };
    Ok((rec, options))
}

/// 録画を再生し、結果（`sim::SimResult`）を JSON で返す。`options_json` は空文字列なら既定値
pub fn simulate_json(recording_json: &str, options_json: &str) -> Result<String, String> {
    let (rec, options) = parse(recording_json, options_json)?;
    let result = sim::simulate(&rec, &options).map_err(|e| e.to_string())?;
    serde_json::to_string(&result).map_err(|e| e.to_string())
}

/// 録画を再生し、スナップショットのテキスト（`cargo test` の .snap と同じ中身）を返す
pub fn snapshot_text(recording_json: &str, options_json: &str) -> Result<String, String> {
    let (rec, options) = parse(recording_json, options_json)?;
    let result = sim::simulate(&rec, &options).map_err(|e| e.to_string())?;
    Ok(sim::snapshot::render(&rec, &options, &result))
}

#[wasm_bindgen]
pub fn simulate(recording_json: &str, options_json: &str) -> Result<String, JsError> {
    simulate_json(recording_json, options_json).map_err(|e| JsError::new(&e))
}

#[wasm_bindgen]
pub fn snapshot(recording_json: &str, options_json: &str) -> Result<String, JsError> {
    snapshot_text(recording_json, options_json).map_err(|e| JsError::new(&e))
}

/// 処理ロジックのパラメータの既定値（ファームウェアが使う値）を JSON で返す
#[wasm_bindgen(js_name = defaultParams)]
pub fn default_params() -> String {
    let p: sim::ParamsJson = shared_params_default();
    serde_json::to_string(&p).unwrap_or_default()
}

/// この WASM を作った sh-controller-rs のバージョン
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").into()
}

fn shared_params_default() -> sim::ParamsJson {
    sim::ParamsOverride::default().apply().into()
}
