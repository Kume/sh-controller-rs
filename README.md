# sh-controller-rs

ボタンとスティックのキー入力デバイス SH-CONTROLLER 用のファームウェア（Rust + Embassy）です。
キーの割り当ては、ブラウザの設定ツール [sh-config](https://github.com/fuzzilia/sh-config) から書き込みます。

## ファームウェアの種類

| | XIAO RP2040 版 | XIAO nRF52840 版 |
|---|---|---|
| PC などとの接続 | USB | Bluetooth（BLE） |
| sh-config との接続 | WebHID（USB） | Web Bluetooth |
| 設定の書き込み | いつでも書き込める。すぐに反映 | 設定モードで起動して書き込む。次に通常モードで起動したときに反映 |
| ジャイロの回転入力 | なし | XIAO nRF52840 **Sense** のみ。ジェスチャーは未実装 |
| 電池電圧の公開 | なし | あり |
| 実機での確認 | キー入力（iPad / Windows / Mac）と設定の書き込み（Windows / Mac）を確認済み | 起動と Bluetooth 接続を確認済み（v0.0.3）。設定の保存、ジャイロなどは確認待ち |
| ソースコード | `fw-xiao-rp2040/` | `fw-xiao-nrf/` |
| 詳しい説明 | **[docs/xiao-rp2040.md](docs/xiao-rp2040.md)** | **[docs/xiao-nrf.md](docs/xiao-nrf.md)** |

入力の処理（`shared/`）と設定データの形式は共通です。この README には共通の内容を書き、
LED の見方、書き込み方、仕様など、ボードごとの内容は上の「詳しい説明」に書いています。

前身の C++ 版との違いと、入れ替えるときの注意は [docs/cpp-differences.md](docs/cpp-differences.md) にまとめています。

## ボタンとスティック

| 設定データの番号 | 入力 |
|---|---|
| ボタン 0〜2 | 本体に直接つないだボタン D6 / D7 / D8（押すと GND に落ちる。内蔵プルアップ） |
| ボタン 3〜9 | パッド基板（I2C アドレス 0x19、SDA = D4、SCL = D5）のボタン 0〜6 |
| スティック 0 | パッド基板のスティック |

- 設定がない・壊れている場合は、ボタン 0〜2 = `a` / `b` / `c` で動く
- 組み合わせボタンを通常ボタンより先に離した場合、押したままの通常ボタンは一度離すまで何も送らない（方向キーのスティックも同じ）
- 組み合わせボタンを後から押した場合は、押したままの通常ボタンを新しい組み合わせで解釈し直す

## ビルド

CI（GitHub Actions）が push のたびに両方の UF2 を作るので、Actions の実行結果の Artifacts から取れます。手元で作る場合は、次のようにします。

**XIAO RP2040**

```sh
rustup target add thumbv6m-none-eabi   # 初回のみ
cd fw-xiao-rp2040
cargo build --release
cd ..
python3 tools/elf2uf2.py target/thumbv6m-none-eabi/release/fw-xiao-rp2040 fw-xiao-rp2040.uf2 --family rp2040
```

**XIAO nRF52840**

```sh
rustup target add thumbv7em-none-eabihf   # 初回のみ
cd fw-xiao-nrf
cargo build --release
cd ..
python3 tools/elf2uf2.py target/thumbv7em-none-eabihf/release/fw-xiao-nrf fw-xiao-nrf.uf2 \
    --hex vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_softdevice.hex
```

ボードへの書き込み方は [XIAO RP2040](docs/xiao-rp2040.md#書き込み) / [XIAO nRF52840](docs/xiao-nrf.md#書き込み) を参照してください。

SWD デバッガ（Raspberry Pi Debug Probe、J-Link など）があれば、どちらも次の手順で書き込みとログ表示ができます。
nRF 版は、先に SoftDevice が必要なことがあります（[手順](docs/xiao-nrf.md#swd-デバッガで書き込むとき)）。

```sh
cargo install probe-rs-tools   # 初回のみ
cd fw-xiao-rp2040              # または fw-xiao-nrf
cargo run --release
```

テストはリポジトリのルートで `cargo test` を実行します（ボードは不要です）。

## バージョン

バージョンはファームウェアごとに分けて管理しています。

| ファームウェア | バージョンを書く場所 |
|---|---|
| XIAO RP2040 | `fw-xiao-rp2040/Cargo.toml` の `version` |
| XIAO nRF52840 | ルートの `Cargo.toml` の `[workspace.package] version`（`shared` / `sim` / `sim-wasm` もこの値） |

- 当面は更新のたびにパッチバージョン（末尾）を 1 つ上げる
- `shared` の変更は両方のファームウェアに入るので、両方をリリースするときは両方のバージョンを上げる
- バージョンは UF2 のファイル名と起動時のログ（`boot: <ファーム名> v<バージョン>`）に入る。nRF 版は BLE でも読める
- 番号だけのバージョンを名乗るのは、main の CI ビルドと、リリース用のタグからのビルドだけ。ほかのビルドは次のように見分けられる

  | ビルド | UF2 のファイル名 | ファームウェアが名乗るバージョン |
  |---|---|---|
  | main の CI、リリース | `<ファーム名>-v<バージョン>.uf2` | `<バージョン>` |
  | ほかのブランチの CI | `<ファーム名>-v<バージョン>-<ブランチ名>-<ハッシュ>.uf2` | `<バージョン>-dev+<ハッシュ>` |
  | 手元 | 自分で付ける | `<バージョン>-dev` |

  `<ファーム名>` は `fw-xiao-rp2040`、`fw-xiao-rp2040-tilt50`、`fw-xiao-nrf` のどれかです。
  tilt50 版のログでは、ファーム名は `fw-xiao-rp2040` のままで、CI のビルドならバージョンの末尾に `-tilt50` が付きます。

## リリース（利用者への配布）

利用者には GitHub Releases で配布します。タグを push すると、テストとビルドのあとに**下書き**のリリースができます。

1. リリースするファームウェアのバージョンを上げて main にマージする
2. main のコミットにタグを付けて push する

   | ファームウェア | タグ | 添付されるもの |
   |---|---|---|
   | XIAO RP2040 | `rp2040-v<バージョン>` | 通常版と tilt50 の zip |
   | XIAO nRF52840 | `nrf-v<バージョン>` | zip 1 つ |

   ```sh
   git switch main && git pull
   git tag rp2040-v1.0.0
   git push origin rp2040-v1.0.0
   ```

3. GitHub の Releases に下書きができるので、説明を直して「Publish release」を押す。押すまで利用者には見えない

タグの番号が `Cargo.toml` のバージョンと違うときや、main に入っていないコミットに付けたときは、リリースを作らずに失敗します。
説明文のひな形は `.github/release-notes/` にあります。

## リポジトリの構成

```
sh-controller-rs/
├── shared/            ボード非依存のロジック（no_std、ホストで cargo test 可）
│   ├── adc.rs           ADC 生値 → 電圧 [mV] の変換
│   ├── config.rs        設定データ（sh-config の形式）の解析
│   ├── controller.rs    入力 → キー入力の変換
│   ├── params.rs        処理ロジックの調整用パラメータ（ファームウェアは既定値のみ使う）
│   ├── imu.rs           ジャイロ生値の単位換算（実機と再生ツールで共通）
│   ├── rotation.rs      回転入力をキーの回数に変える計算
│   ├── pad.rs           パッド基板の I2C パケットの解析
│   ├── hid_config.rs    USB 版の設定用 HID レポート（ID 0x66）のやり取り
│   ├── config_image.rs  USB 版の設定の保存形式
│   ├── config_dump.rs   設定を人が読むための文字列にする（ShowSettings の応答）
│   ├── kv_store.rs      フラッシュのキー・値ストア（sequential-storage）。他のファームの残りデータは起動時に消す
│   ├── uuid.rs          GATT サービスの UUID（Web アプリと共通）
│   └── tests/           C++ 版との比較テスト（期待値は tools/cpp-oracle で作る）
├── fw-xiao-rp2040/    XIAO RP2040 用ファームウェア（USB キーボード）
│   ├── main.rs          初期化、設定用レポートの処理、入力処理タスク
│   ├── usb.rs           USB の記述子、HID レポートの送受信
│   ├── input.rs         ボタンとパッド基板の読み取り
│   ├── storage.rs       設定の保存（フラッシュの 0x1F0000）
│   ├── led.rs           RGB LED（通常は消灯、異常停止時だけ赤の点滅）
│   └── memory.x         フラッシュ配置
├── fw-xiao-nrf/       XIAO nRF52840 用ファームウェア（BLE キーボード）
│   ├── main.rs          初期化、起動モードの判定
│   ├── battery.rs       SAADC による電池電圧の測定（XIAO 固有）
│   ├── ble.rs           SoftDevice の設定、共通の GATT サービス
│   ├── hid.rs           HID over GATT（キーボード）
│   ├── keyboard.rs      通常モード: 入力処理タスク、アドバタイズと接続
│   ├── bond.rs          ペアリング（LESC の鍵交換）とペアリング情報の保存
│   ├── config_mode.rs   設定モード: 設定の受信（Long Write の組み立て）と保存
│   ├── storage.rs       設定とペアリング情報の保存（保存場所とキーの定義）
│   ├── input.rs         ボタンとパッド基板の読み取り
│   ├── imu.rs           Sense の IMU（LSM6DS3TR-C）のジャイロ読み取り
│   ├── led.rs           RGB LED による状態表示
│   └── memory.x         フラッシュ配置（出荷時のブートローダー + S140 構成のまま、設定保存領域つき）
├── sim/               録画した入力を shared のロジックで再生する（ホスト用。スナップショットテストつき）
├── sim-wasm/          sim を WebAssembly にして JS から呼べるようにする（sh-config のデバッグページ用）
├── docs/
│   ├── xiao-rp2040.md   XIAO RP2040 版の説明
│   ├── xiao-nrf.md      XIAO nRF52840 版の説明
│   └── cpp-differences.md   前身の C++ 版との違い
├── recordings/        入力の録画（*.shrec.json）。形式は recordings/README.md
├── web/
│   └── battery-viewer.html   Web Bluetooth で電池電圧などを確認するページ（nRF 版用）
├── vendor/s140_nrf52_7.3.0/   SoftDevice S140 の HEX とライセンス（MIT の対象外）
└── tools/
    ├── elf2uf2.py       ELF (+HEX) → UF2 変換（依存なし）
    ├── third_party_licenses.py   配布物に添えるライセンス一覧を作る
    ├── licenses/        ライセンス文が同梱されていない crate の補い
    └── cpp-oracle/      C++ 版ファームウェアの SHConfig で比較テストの期待値を作る（g++ が要る）
```

## 入力の録画と再生（ロジック検討用）

ジャイロやスティックの処理を変えたときの影響を、録画した入力で確かめるための仕組みです。
ファームウェアと同じ `shared` のコードを、ホスト（`cargo test`）とブラウザ（WASM）で動かします。

- `cargo test` で `recordings/*.shrec.json` をすべて再生し、出たキーを `sim/tests/snapshots/` と比べる。
  ロジックを変えて結果が変わるとテストが失敗するので、`cargo insta review` で録画ごとの差分を見て承認する
  （`cargo install cargo-insta` が必要）
- 合成録画は `cargo run -p sim --example make_synthetic_recordings` で作り直せる
- WASM: `wasm-pack build sim-wasm --target web --release` → `sim-wasm/pkg/`。CI の Artifacts にもある

実機からの録画（設定モードの Debug Stream、自分用ビルドのみ）と sh-config のデバッグページはまだありません。

## ライセンス

このリポジトリのコードは [MIT License](LICENSE) です。ただし次のものは対象外で、それぞれのライセンスに従います。

- `vendor/s140_nrf52_7.3.0/`: Nordic の SoftDevice S140（[ライセンス](vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_license-agreement.txt)）。
  Nordic の IC 上でのみ使用でき、改変・逆アセンブルは不可。nRF 版の UF2 にも含まれる
- `tools/licenses/`: 依存ライブラリのライセンス文

### UF2 / WASM を配布するとき

依存ライブラリのライセンスは、配布物に著作権表示とライセンス文を添えることを求めています。
CI の Artifacts には、次の 3 つを入れた `licenses/` フォルダが付きます。**配布するときは UF2 だけを渡さず、このフォルダも一緒に渡してください**
（GitHub Releases に添付される zip には最初から入っています）。

| ファイル | 内容 |
|---|---|
| `LICENSE` | このリポジトリのライセンス |
| `THIRD-PARTY-LICENSES.txt` | 依存ライブラリの一覧とライセンス文（nRF 版は S140 を含む） |
| `RUST-STD-COPYRIGHT.html` | Rust の標準ライブラリの著作権表示 |

手元で作る場合は、リポジトリのルートで次を実行します。

```sh
# XIAO RP2040
python3 tools/third_party_licenses.py fw-xiao-rp2040 thumbv6m-none-eabi licenses
# XIAO nRF52840
python3 tools/third_party_licenses.py fw-xiao-nrf thumbv7em-none-eabihf licenses
```

依存を増やしたときに「ライセンス文が見つからない」と出たら、その crate の配布元で確認し、`tools/licenses/<crate 名>.txt` を足してください。

## 今後の予定

- 共通: sh-config と合わせた機能追加
- XIAO nRF52840: 実機での確認、ジェスチャー、乾電池用の残量換算と標準 Battery Service（電源構成が決まってから）
- Pico W（cyw43 + TrouBLE）対応。BLE 部分は別実装にし、`shared` のロジックとプロトコル定義を共有する。
  Host（TrouBLE）は Bluetooth SIG 未認証
