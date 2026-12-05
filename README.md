# hid-device

BLE / USB の両対応を目指す HID デバイスのファームウェア（Rust + Embassy）。

現在の状態: **ステップ 1**（XIAO nRF52840 のバッテリー電圧を BLE で公開）

BLE スタックはボードごとに別実装にする方針:

| ボード | BLE スタック | Bluetooth SIG 認証 |
|---|---|---|
| XIAO nRF52840 | Nordic SoftDevice S140 v7.3.0（nrf-softdevice 経由） | 認証済み（QDID 138767、Controller + Host） |
| Pico W（予定） | cyw43 + TrouBLE | Host（TrouBLE）は未認証 |

## 構成

```
hid-device/
├── shared/            ボード非依存のロジック（no_std、ホストで cargo test 可）
│   ├── battery.rs       分圧の逆算、LiPo 電圧→残量%
│   └── uuid.rs          独自 GATT サービスの UUID（Web アプリと共通）
├── fw-xiao-nrf/       XIAO nRF52840 用ファームウェア
│   ├── main.rs          初期化、SoftDevice の起動
│   ├── battery.rs       SAADC による電圧測定（XIAO 固有）
│   ├── ble.rs           GATT 定義とアドバタイズ（nrf-softdevice）
│   └── memory.x         フラッシュ配置（出荷時のブートローダー + S140 構成のまま、設定保存領域つき）
├── web/
│   └── battery-viewer.html   Web Bluetooth で値を確認するページ
├── vendor/s140_nrf52_7.3.0/   SoftDevice S140 の HEX とライセンス
└── tools/
    └── elf2uf2.py       ELF (+HEX) → UF2 変換（依存なし）
```

## ビルドと書き込み

準備（初回のみ）:

```sh
rustup target add thumbv7em-none-eabihf
```

ビルド:

```sh
cd fw-xiao-nrf
cargo build --release
```

### A. デバッガなし（UF2 をドラッグ＆ドロップ）

```sh
cd ..   # リポジトリのルート
python3 tools/elf2uf2.py target/thumbv7em-none-eabihf/release/fw-xiao-nrf fw-xiao-nrf.uf2 \
    --hex vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_softdevice.hex
```

XIAO のリセットボタンを素早く 2 回押すと USB ドライブが現れるので、`fw-xiao-nrf.uf2` をコピーする。
コピーが終わると自動で再起動する。

- `--hex` で S140 を同梱している。S140 が消えたボード（TrouBLE 版などを書いた後）にもこれ 1 回で書き戻せる
- S140 が入ったままのボードでは、同じ内容のページは書き換えがスキップされる
- 開発中に毎回 S140 を送るのが面倒なら `--hex` を外す（アプリだけで約 23KB、S140 込みで約 170KB）
- 出荷時の構成と同じなので、Arduino（Bluefruit）のスケッチもそのまま書き戻せる

### B. SWD デバッガあり（おすすめ）

```sh
cargo install probe-rs-tools
cd fw-xiao-nrf
cargo run --release      # 書き込み + defmt ログ表示
```

probe-rs はアプリの領域（0x27000〜）だけを書き換える。S140 が入っていない場合は先に一度書いておく:

```sh
probe-rs download --chip nRF52840_xxAA --binary-format hex vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_softdevice.hex
```

ログ（`battery: raw=... BatteryState { millivolts: ..., ... }`）が見えるので、開発中はこちらが快適。
起動直後に SoftDevice の RAM 不足で止まった場合は、ログに出る推奨アドレスに `memory.x` の RAM ORIGIN を合わせる。

## 値の確認

- `web/battery-viewer.html` を Chrome / Edge で開いて「接続」を押す
  （ファイルを直接開いて動かない場合は `python3 -m http.server` で localhost から開く）
- またはスマホの **nRF Connect** アプリで `XIAO-HID` に接続

| サービス | キャラクタリスティック | 形式 |
|---|---|---|
| Battery (0x180F) | Battery Level (0x2A19) | u8 [%] |
| Device Status `bf1d0100-…` | Voltage `bf1d0101-…` | u16 LE [mV] |
| 〃 | Charging `bf1d0102-…` | u8（1 = 充電中） |

## ハードウェアメモ（XIAO nRF52840）

- バッテリー電圧: VBAT ─ 1MΩ ─ **P0.31 (AIN7)** ─ 510kΩ ─ **P0.14**
- P0.14 は **常に LOW**。HIGH にすると P0.31 に約 3.6V かかり、端子の定格を超えるおそれがある
- 充電状態: **P0.17**（充電中 LOW、赤 LED と同じ線）
- 残量% は `shared/src/battery.rs` の折れ線テーブルによる目安。実機の放電カーブに合わせて調整する

## ロードマップ

1. ✅ XIAO nRF52840: バッテリー電圧を BLE で公開
2. 設定の保存（`sequential-storage` で memory.x の `__config_storage_*` 領域に書く。
   nRF では SoftDevice 経由で書く `nrf_softdevice::Flash` を使う）
3. BLE の Config サービス（Write で設定を受け取る）+ Web アプリ
4. BLE HID（HID over GATT）。ペアリング / ボンディング情報の保存
   （nrf-softdevice の `ble_keyboard_peripheral_builder` サンプルが参考になる）
5. Pico W（cyw43 + TrouBLE）対応。BLE 部分は別実装、`shared` のロジックとプロトコル定義を共有
6. USB HID（XIAO RP2040 / Pico）+ 設定用の Vendor レポート + WebHID
