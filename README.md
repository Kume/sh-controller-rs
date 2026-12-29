# hid-device

BLE / USB の両対応を目指す HID デバイスのファームウェア（Rust + Embassy）。

現在の状態: XIAO nRF52840 版（**sh-controller-xiao の移植**）を実装中。ビルドは通るが、実機での確認はまだ

- BLE キーボード（HID over GATT）。ペアリングは LE Secure Connections（Just Works）、相手 1 台を記憶
- 設定データの形式・BLE の UUID は sh-controller-xiao と同じなので、今の sh-config から設定を書き込める
- 電池電圧（ADC 生値）を独自サービスで公開（`web/battery-viewer.html` で確認）

XIAO RP2040 版（**sh-controller-xiao-rp2040 の移植**、USB キーボード）も追加した。基本動作（キー入力、sh-config からの設定書き込み）は実機で確認済み。
設定用の HID レポート・設定の保存場所と形式は C++ 版と同じで、C++ 版で書き込んだ設定もそのまま使える。
USB の構成は C++ 版から変えている。詳しくは「[XIAO RP2040 版](#xiao-rp2040-版)」。

nrf-softdevice は LESC と Long Write に対応させた[フォーク](https://github.com/Kume/nrf-softdevice/tree/claude/awesome-tesla-lc00px)を使っている（ルートの `Cargo.toml` の `[patch]`）。

## 起動モード

起動時（リセット直後）に押しているボタンで動作が変わる。

| 起動時に押すボタン | モード | BLE 名 |
|---|---|---|
| なし | 通常: BLE キーボード | `SH-CON2` |
| D6 または D7（ボタン 0 / 1） | 設定: sh-config から設定を書き込む | `SH-CONF` |
| D8（ボタン 2） | ペアリング: 記憶している相手を忘れてから通常モードで起動 | `SH-CON2` |

- ペアリング済みの相手がいる間は、その相手からしか接続を受け付けない。別の PC・スマホにつなぎ替えるときはペアリングモードで起動する
- 設定は保存だけされ、反映は次に通常モードで起動したとき（C++ 版と同じ）
- 設定モードの BLE アドレスは起動ごとにランダム（C++ 版と同じ）。ペアリング済みの PC が `SH-CON2` と同じ機器だと思わないようにするため。通常モードのアドレスは固定
- 設定がない・壊れている場合は、ボタン 0〜2 = `a` / `b` / `c` で動く

## ボタン番号

| 番号 | 入力 |
|---|---|
| 0〜2 | 本体に直接つないだボタン D6 / D7 / D8（押すと GND に落ちる。内蔵プルアップ） |
| 3〜9 | パッド基板（I2C アドレス 0x19、SDA = D4、SCL = D5）のボタン 0〜6 |
| スティック 0 | パッド基板のスティック |

組み合わせボタンを通常ボタンより先に離した場合、押したままの通常ボタンは一度離すまで何も送らない（方向キーのスティックも同じ）。
C++ 版では単独側のキーが入力されていた。組み合わせボタンを後から押した場合の動きは C++ 版と同じ。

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
│   ├── config.rs        設定データ（sh-config の形式）の解析
│   ├── controller.rs    入力 → キー入力の変換（sh-controller-xiao の SHController の移植）
│   ├── params.rs        処理ロジックの調整用パラメータ（ファームウェアは既定値のみ使う）
│   ├── imu.rs           ジャイロ生値の単位換算（実機と再生ツールで共通）
│   ├── rotation.rs      回転入力をキーの回数に変える計算
│   ├── pad.rs           パッド基板の I2C パケットの解析
│   ├── hid_config.rs    USB 版の設定用 HID レポート（ID 0x66）のやり取り
│   ├── config_image.rs  USB 版の設定の保存形式（C++ 版 RP2040 と同じ）
│   ├── config_dump.rs   設定を C++ 版の ToString と同じ形式の文字列にする
│   ├── kv_store.rs      フラッシュのキー・値ストア（sequential-storage）。他のファームの残りデータは起動時に消す
│   ├── uuid.rs          GATT サービスの UUID（Web アプリと共通）
│   └── tests/           C++ 版との比較テスト（期待値は tools/cpp-oracle で作る）
├── fw-xiao-nrf/       XIAO nRF52840 用ファームウェア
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
├── fw-xiao-rp2040/    XIAO RP2040 用ファームウェア（USB キーボード）
│   ├── main.rs          初期化、設定用レポートの処理、入力処理タスク
│   ├── usb.rs           USB の記述子（C++ 版と同じ）、HID レポートの送受信
│   ├── input.rs         ボタンとパッド基板の読み取り
│   ├── storage.rs       設定の保存（C++ 版と同じ 0x1F0000）
│   ├── led.rs           RGB LED（通常は消灯、異常停止時だけ赤の点滅）
│   └── memory.x         フラッシュ配置
├── sim/               録画した入力を shared のロジックで再生する（ホスト用。スナップショットテストつき）
├── sim-wasm/          sim を WebAssembly にして JS から呼べるようにする（sh-config のデバッグページ用）
├── recordings/        入力の録画（*.shrec.json）。形式は recordings/README.md
├── web/
│   └── battery-viewer.html   Web Bluetooth で値を確認するページ
├── vendor/s140_nrf52_7.3.0/   SoftDevice S140 の HEX とライセンス（MIT の対象外）
└── tools/
    ├── elf2uf2.py       ELF (+HEX) → UF2 変換（依存なし）
    ├── third_party_licenses.py   配布物に添えるライセンス一覧を作る
    ├── licenses/        ライセンス文が同梱されていない crate の補い
    └── cpp-oracle/      C++ 版ファームウェアの SHConfig で比較テストの期待値を作る（g++ が要る）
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

CI（GitHub Actions）でも push のたびに UF2 が作られ、Actions の実行結果の Artifacts から取れる。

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

バージョンはファームウェアごとに分けて管理する。

| ファームウェア | バージョンを書く場所 |
|---|---|
| XIAO nRF52840 | ルートの `Cargo.toml` の `[workspace.package] version`（`shared` / `sim` / `sim-wasm` もこの値） |
| XIAO RP2040 | `fw-xiao-rp2040/Cargo.toml` の `version`（1.0.0 で nRF 版から分けた） |

`shared` の変更は両方のファームウェアに入るので、両方をリリースするときは両方のバージョンを上げる。

以下は nRF 版の例。RP2040 版も、UF2 のファイル名と起動時のログには同じ規則でバージョンが入る（BLE はないので Firmware Revision はない）。

- UF2 のファイル名、起動時のログ（`boot: fw-xiao-nrf v0.0.9`）、BLE の Firmware Revision に入る
- 番号だけの `0.0.9` を名乗るのは、main の CI ビルドと、リリース用のタグからのビルドだけ。ほかのビルドは次のように見分けられる

  | ビルド | UF2 のファイル名 | ログと Firmware Revision |
  |---|---|---|
  | main の CI、リリース | `fw-xiao-nrf-v0.0.9.uf2` | `0.0.9` |
  | ほかのブランチの CI | `fw-xiao-nrf-v0.0.9-<ブランチ名>-<ハッシュ>.uf2` | `0.0.9-dev+<ハッシュ>` |
  | 手元 | 自分で付ける | `0.0.9-dev` |

- 上げるタイミング: 当面は更新のたびにパッチバージョン（末尾）を 1 つ上げる
- BLE の Device Information Service（Firmware Revision）でも公開しているので、nRF Connect や Web ページで書き込み済みのバージョンを確認できる

## リリース（利用者への配布）

利用者には GitHub Releases で配布する。タグを push すると、テストとビルドのあとに**下書き**のリリースができる。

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

タグの番号が `Cargo.toml` のバージョンと違うときや、main に入っていないコミットに付けたときは、リリースを作らずに失敗する。
説明文のひな形は `.github/release-notes/` にある。

## LED の点滅パターン

| 状態 | パターン |
|---|---|
| 起動直後 | 赤 → 緑 → 青 を順に 1 回ずつ点灯 |
| 接続待ち（ペアリング済みの相手を待つ） | 青を短く 1 回点滅、1 秒周期 |
| ペアリング待ち（相手を記憶していない） | 青を短く 2 回点滅、1 秒周期 |
| 接続中 | 緑を短く 2 回点滅、3 秒周期 |
| 設定モードで接続待ち | 紫を短く 1 回点滅、1 秒周期 |
| 設定モードで接続中 | 紫を長めに 1 回点灯、2 秒周期 |
| 異常停止（panic） | 赤が速く点滅し続ける |

充電 LED（赤、USB 端子の横）は充電 IC が直接点灯させるもので、ファームウェアとは関係ない。

## 値の確認

- `web/battery-viewer.html` を Chrome / Edge で開いて「接続」を押す
  （ファイルを直接開いて動かない場合は `python3 -m http.server` で localhost から開く）
- またはスマホの **nRF Connect** アプリで `SH-CON2`（設定モードなら `SH-CONF`）に接続

| サービス | キャラクタリスティック | 形式 |
|---|---|---|
| Device Information (0x180A) | Model Number (0x2A24) | 文字列（`SH-CONTROLLER-NRF52 (XIAO nRF52840)`） |
| 〃 | Firmware Revision (0x2A26) | 文字列（例: `0.0.9`） |
| Device Status `bf1d0100-…` | ADC 電圧 `bf1d0101-…` | u16 LE [mV]（測定端子の電圧） |
| 〃 | ADC 生値 `bf1d0102-…` | i16 LE（12bit、フルスケール 3.6V） |

測定端子は A0（P0.02）。

## 入力の録画と再生（ロジック検討用）

ジャイロやスティックの処理を変えたときの影響を、録画した入力で確かめるための仕組み。
ファームウェアと同じ `shared` のコードを、ホスト（`cargo test`）とブラウザ（WASM）で動かす。

- `cargo test` で `recordings/*.shrec.json` をすべて再生し、出たキーを `sim/tests/snapshots/` と比べる。
  ロジックを変えて結果が変わるとテストが失敗するので、`cargo insta review` で録画ごとの差分を見て承認する
  （`cargo install cargo-insta` が必要）
- 合成録画は `cargo run -p sim --example make_synthetic_recordings` で作り直せる
- WASM: `wasm-pack build sim-wasm --target web --release` → `sim-wasm/pkg/`。CI の Artifacts にもある

実機からの録画（設定モードの Debug Stream、自分用ビルドのみ）と sh-config のデバッグページはまだ無い。

## XIAO RP2040 版

ビルド:

```sh
rustup target add thumbv6m-none-eabi
cd fw-xiao-rp2040
cargo build --release
cd ..
python3 tools/elf2uf2.py target/thumbv6m-none-eabi/release/fw-xiao-rp2040 fw-xiao-rp2040.uf2 --family rp2040
```

CI でも push のたびに次の 2 つが作られる。

| UF2 | 用途 |
|---|---|
| `fw-xiao-rp2040-v<バージョン>.uf2` | 通常版。スティックは全倒しの約 77% で「倒した」とみなす（C++ 版と同じ） |
| `fw-xiao-rp2040-tilt50-v<バージョン>.uf2` | スティックの値が小さい個体用。50% で「倒した」とみなす（4 方向 / 8 方向 / 回転とも）。手元では `cargo build --release --features tilt50` |

書き込み: BOOT ボタンを押しながら RESET を押す（または BOOT を押しながら USB をつなぐ）と `RPI-RP2` ドライブが現れるので、
UF2 をコピーする。C++ 版の UF2 に戻すのも同じ手順でできる。

C++ 版と同じにしているもの（既存の sh-config と利用者の設定をそのまま使うため。変えない）:

| 項目 | 値 |
|---|---|
| VID / PID | 0xCAFE / 0x4004 |
| 製造者 / 製品 / シリアル番号 | `SH-Con` / `SH-Controller v2` / フラッシュの固有 ID（16 進 16 文字） |
| 設定用の HID レポート | レポート ID 0x66、入出力 20 バイト。中身とやり取りの手順も同じ |
| 設定の保存場所 | フラッシュ先頭から 0x1F0000（固定パターン 16 バイト + 設定バイナリ） |
| 受け付ける機種 | v2 右手用（0x0003）/ 左手用（0x0004）。ジャイロ付きは受け付けない |
| ピン | ボタン D6 / D7 / D8（GPIO0 / 1 / 2）、パッド基板 I2C1（SDA GPIO6、SCL GPIO7、400kHz） |

C++ 版から変えたもの:

- USB の HID インターフェースを 2 つに分けた（0: Boot キーボード、1: 設定用）。C++ 版は 1 つに同居していた。
  1 つに同居した構成では iPad でキーボードとして使えなかった（実機で確認）。分けた構成は iPad と Windows で入力でき、
  sh-config からの書き込みもできる（実機で確認）。bcdDevice は 0x0100 → 0x0200
- 240 バイトを超える設定も保存できる（C++ 版は 256 バイトのページ 1 枚しか書いていなかった）
- 壊れた設定データ（知らないブロック、途中で切れたデータ）は書き込みを断る（InvalidSetting とエラーコードを返す）

LED: C++ 版と同じく、本体の RGB LED は起動時に消してそのまま点けない（電源が入っていることは電源 LED で分かる）。
異常停止（panic）したときだけ、赤が速く点滅し続ける。

## ライセンス

このリポジトリのコードは [MIT License](LICENSE)。ただし次のものは対象外で、それぞれのライセンスに従う。

- `vendor/s140_nrf52_7.3.0/`: Nordic の SoftDevice S140（[ライセンス](vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_license-agreement.txt)）。
  Nordic の IC 上でのみ使用でき、改変・逆アセンブルは不可。nRF 版の UF2 にも含まれる
- `tools/licenses/`: 依存ライブラリのライセンス文

### UF2 / WASM を配布するとき

依存ライブラリのライセンスは、配布物に著作権表示とライセンス文を添えることを求めている。
CI の Artifacts には、次の 3 つを入れた `licenses/` フォルダが付く。**配布するときは UF2 だけを渡さず、このフォルダも一緒に渡す**
（GitHub Releases に添付される zip には最初から入っている）。

| ファイル | 内容 |
|---|---|
| `LICENSE` | このリポジトリのライセンス |
| `THIRD-PARTY-LICENSES.txt` | 依存ライブラリの一覧とライセンス文（nRF 版は S140 を含む） |
| `RUST-STD-COPYRIGHT.html` | Rust の標準ライブラリの著作権表示 |

手元で作る場合（リポジトリのルートで）:

```sh
python3 tools/third_party_licenses.py fw-xiao-rp2040 thumbv6m-none-eabi licenses
```

依存を増やしたときに「ライセンス文が見つからない」と出たら、その crate の配布元で確認し、`tools/licenses/<crate 名>.txt` を足す。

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
2. sh-controller-xiao の移植（ビルドのみ確認、実機確認待ち）
   - ✅ 設定データの解析・キー変換ロジック（`shared`、ホストでテスト済み）
   - ✅ 設定の保存と設定モード（sh-config から書き込み）
   - ✅ BLE HID キーボード、LESC ペアリング、ペアリング情報の保存
   - ✅ XIAO nRF52840 Sense の IMU（ジャイロ）による回転入力（回転ボタン）。ジェスチャーは C++ 版でも未実装
3. sh-config と合わせた機能追加
4. Pico W（cyw43 + TrouBLE）対応。BLE 部分は別実装、`shared` のロジックとプロトコル定義を共有
5. USB HID（XIAO RP2040、sh-controller-xiao-rp2040 の移植）+ 設定用の Vendor レポート + WebHID（基本動作は実機で確認済み）
