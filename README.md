# hid-device

BLE / USB の両対応を目指す HID デバイスのファームウェア（Rust + Embassy）。

現在の状態: **ステップ 1**（XIAO nRF52840 で測った電池電圧の生の値を BLE で公開）

BLE スタックはボードごとに別実装にする方針:

| ボード | BLE スタック | Bluetooth SIG 認証 |
|---|---|---|
| XIAO nRF52840 | Nordic SoftDevice S140 v7.3.0（nrf-softdevice 経由） | 認証済み（QDID 138767、Controller + Host） |
| Pico W（予定） | cyw43 + TrouBLE | Host（TrouBLE）は未認証 |

## 構成

```
hid-device/
├── shared/            ボード非依存のロジック（no_std、ホストで cargo test 可）
│   ├── adc.rs           ADC 生値 → 電圧 [mV] の変換
│   ├── config.rs        sh-config の設定バイナリ（format version 1）の解釈
│   ├── keyboard.rs      キー入力 1 つ分の値（修飾キー + HID キーコード）
│   ├── pad_board.rs     入力基板（I2C 0x19）のパケットの解釈
│   ├── storage.rs       フラッシュに保存する設定の形式（C++ 版 RP2040 と互換）
│   ├── uuid.rs          独自 GATT サービスの UUID（Web アプリと共通）
│   └── tests/           C++ 版との比較テスト（期待値は tools/cpp-oracle で作る）
├── fw-xiao-nrf/       XIAO nRF52840 用ファームウェア
│   ├── main.rs          初期化、SoftDevice の起動
│   ├── battery.rs       SAADC による電池電圧の測定（XIAO 固有）
│   ├── ble.rs           GATT 定義とアドバタイズ（nrf-softdevice）
│   ├── led.rs           RGB LED による状態表示
│   └── memory.x         フラッシュ配置（出荷時のブートローダー + S140 構成のまま、設定保存領域つき）
├── web/
│   └── battery-viewer.html   Web Bluetooth で値を確認するページ
├── vendor/s140_nrf52_7.3.0/   SoftDevice S140 の HEX とライセンス
└── tools/
    ├── elf2uf2.py       ELF (+HEX) → UF2 変換（依存なし）
    └── cpp-oracle/      C++ 版ファームウェアの SHConfig で期待値を作る（g++ が要る）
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
python3 tools/elf2uf2.py target/thumbv7em-none-eabihf/release/fw-xiao-nrf fw-xiao-nrf-v<バージョン>.uf2 \
    --hex vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_softdevice.hex
```

CI（GitHub Actions）でも push のたびに同じ UF2 が作られ、Actions の実行結果の Artifacts から取れる。

XIAO のリセットボタンを素早く 2 回押すと USB ドライブが現れるので、`fw-xiao-nrf-v<バージョン>.uf2` をコピーする。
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

ログ（`adc: Reading { raw: ..., millivolts: ... }`）が見えるので、開発中はこちらが快適。
起動直後に SoftDevice の RAM 不足で止まった場合は、ログに出る推奨アドレスに `memory.x` の RAM ORIGIN を合わせる。

## バージョン

バージョンはルートの `Cargo.toml` の `[workspace.package] version` で一元管理する（0.0.1 から開始）。

- CI が作る UF2 のファイル名に入る（`fw-xiao-nrf-v0.0.2.uf2`）
- 起動時のログにも出る（`boot: fw-xiao-nrf v0.0.2`）
- 上げるタイミング: 当面は更新のたびにパッチバージョン（末尾）を 1 つ上げる
- BLE の Device Information Service（Firmware Revision）でも公開しているので、nRF Connect や Web ページで書き込み済みのバージョンを確認できる

## LED の点滅パターン

| 状態 | パターン |
|---|---|
| 起動直後 | 赤 → 緑 → 青 を順に 1 回ずつ点灯 |
| 接続待ち（アドバタイズ中） | 青を短く 1 回点滅、1 秒周期 |
| 接続中 | 緑を短く 2 回点滅、3 秒周期 |
| 異常停止（panic） | 赤が速く点滅し続ける |

充電 LED（赤、USB 端子の横）は充電 IC が直接点灯させるもので、ファームウェアとは関係ない。

## 値の確認

- `web/battery-viewer.html` を Chrome / Edge で開いて「接続」を押す
  （ファイルを直接開いて動かない場合は `python3 -m http.server` で localhost から開く）
- またはスマホの **nRF Connect** アプリで `XIAO-HID` に接続

| サービス | キャラクタリスティック | 形式 |
|---|---|---|
| Device Information (0x180A) | Model Number (0x2A24) | 文字列（`XIAO nRF52840`） |
| 〃 | Firmware Revision (0x2A26) | 文字列（例: `0.0.2`） |
| Device Status `bf1d0100-…` | ADC 電圧 `bf1d0101-…` | u16 LE [mV]（測定端子の電圧） |
| 〃 | ADC 生値 `bf1d0102-…` | i16 LE（12bit、フルスケール 3.6V） |

測定端子は A0（P0.02）。

## ハードウェアメモ（XIAO nRF52840）

電源は **乾電池 + 昇圧** の想定。電池の種類に応じた換算（残量 %）は電源構成が決まってから入れる。

- 測定端子: **A0（P0.02 / AIN0）**。**昇圧前**の乾電池の電圧（+ 側）をつなぐ。GND は共通にする
- 端子に入れてよいのは VDD（3.3V）まで。乾電池 2 本（新品で最大約 3.2V）なら直結、3 本以上なら分圧が必要
- 何もつながないと A0 は浮いた状態なので、値は不定になる
- **乾電池を BAT パッドにつながないこと**。BAT パッドは LiPo 用の充電 IC につながっていて、USB 給電中に充電しようとする
- P0.14 は **常に LOW**。HIGH にすると P0.31 に約 3.6V かかり、端子の定格を超えるおそれがある

## ロードマップ

1. ✅ XIAO nRF52840: 電池電圧（ADC 生値）を BLE で公開
   - 電源構成が決まったら、乾電池用の残量換算と標準 Battery Service を追加
2. 設定の保存（`sequential-storage` で memory.x の `__config_storage_*` 領域に書く。
   nRF では SoftDevice 経由で書く `nrf_softdevice::Flash` を使う）
3. BLE の Config サービス（Write で設定を受け取る）+ Web アプリ
4. BLE HID（HID over GATT）。ペアリング / ボンディング情報の保存
   （nrf-softdevice の `ble_keyboard_peripheral_builder` サンプルが参考になる）
5. Pico W（cyw43 + TrouBLE）対応。BLE 部分は別実装、`shared` のロジックとプロトコル定義を共有
6. USB HID（XIAO RP2040 / Pico）+ 設定用の Vendor レポート + WebHID
