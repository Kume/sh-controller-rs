# 入力の録画（`*.shrec.json`）

ここに置いた録画は `cargo test` ですべて再生され、結果が `sim/tests/snapshots/` と比べられます。
処理ロジックの回帰テストにしたい録画は、ここにコミットします。

今あるのは `cargo run -p sim --example make_synthetic_recordings` で作った合成録画（`synthetic-*`）だけです。

## 形式 v1

1 つの録画 = 1 つの JSON です。生値は整数のまま、列ごとの配列で持ちます（換算は再生側で行います）。
定義は `sim/src/recording.rs` です。

```json
{
  "format": "sh-input-recording",
  "version": 1,
  "meta": {
    "title": "右手 Z 軸を 90° ずつ 4 回",
    "recordedAt": "2026-12-13T09:30:00+09:00",
    "source": "ble-debug-stream",
    "firmware": { "name": "sh-controller-rs", "version": "0.0.3", "git": "cc9b3f2" },
    "keypadId": 5,
    "tickHz": 60,
    "gyro": { "sensor": "LSM6DS3TR-C", "rangeDps": 2000, "dpsPerLsb": 0.07, "odrHz": 416 },
    "tags": ["gyro", "lock-axis"]
  },
  "config": "AQAEAP///wMRHSABBDChBQIQQFJPUVA=",
  "samples": {
    "seq":     [0, 1, 2],
    "tUs":     [0, 16667, 33334],
    "buttons": [0, 8, 8],
    "stickX":  [512, 512, 513],
    "stickY":  [512, 511, 512],
    "gyro":    [[0, 0, 0], [12, -3, 410], [10, -2, 455]],
    "accel":   null
  },
  "deviceOutput": [{ "seq": 2, "modifier": 0, "key": 79 }],
  "marks": [{ "seq": 40, "label": "ここで 1 段目" }]
}
```

| 項目 | 内容 |
|---|---|
| `meta.keypadId` | sh-config の `keypads.ts` の `id`（0x0003〜0x0006 など）。設定の解析に使う |
| `meta.tickHz` | 入力処理の周期。ファームウェアは 60 |
| `meta.gyro.dpsPerLsb` | ジャイロ生値の感度。省略時は LSM6DS3 ±2000 dps の 0.07 |
| `config` | 設定バイナリ（sh-config の `encodeSHConfig` の出力、format version 1）の base64 |
| `samples.seq` | tick の連番（u16 で一周）。飛んでいれば取りこぼし |
| `samples.tUs` | 起動からの時刻 [µs]（u32 で一周） |
| `samples.buttons` | bit i = 設定データのボタン番号 i |
| `samples.stickX/Y` | パッド基板のスティック生値（中心 0x200） |
| `samples.gyro` | ジャイロ生値 [LSB]（x, y, z）。ジャイロの無い機種は `null` |
| `samples.accel` | 加速度生値。今の再生では使わない |
| `deviceOutput` | デバイスが実際に作ったキー（離す = `modifier` も `key` も 0）。あれば再生結果と突き合わせる |
| `marks` | 録画中に付けた目印。スナップショットにも出る |

## 再生のオプション

`sim::SimOptions` で指定します（WASM では JSON 文字列で渡します。省略した項目は既定値になります）。

```json
{
  "params": { "stickCenterThreshold": 0.6, "rotationHysteresis": 0.25, "gyroDpsPerUnit": 300, "gestureThresholdDeg": 18 },
  "timeSpan": "fixed",
  "gaps": "hold",
  "config": null
}
```

- `params`: 処理ロジックのパラメータの上書き。既定値はファームウェアと同じ
- `timeSpan`: `fixed` = 1 / tickHz（今のファームウェアと同じ）、`measured` = 録画の tUs の差
- `gaps`: 取りこぼした tick を `hold`（直前の入力で埋める）か `skip`（詰める）か
- `config`: 録画時と別の設定で再生するときの設定バイナリ（base64）
