# XIAO nRF52840 版

BLE キーボード（HID over GATT）として動くファームウェアです。まだ開発中で、実機での確認が終わっていない機能があります。
XIAO nRF52840 と XIAO nRF52840 Sense で同じ UF2 を使います。
両方のファームウェアに共通の内容は [README](../README.md) に書いています。

## UF2 の種類

| UF2 | 用途 |
|---|---|
| `fw-xiao-nrf-v<バージョン>.uf2` | 通常版。スティックは全倒しの約 77% で「倒した」とみなす |
| `fw-xiao-nrf-tilt50-v<バージョン>.uf2` | スティックの値が小さい個体用。50% で「倒した」とみなす（4 方向 / 8 方向 / 回転とも）。手元では `cargo build --release --features tilt50` |

## 書き込み

リセットボタンを素早く 2 回押すと USB ドライブが現れるので、UF2 をコピーします。コピーが終わると自動で再起動します。

- UF2 には BLE スタックの SoftDevice S140 も入っている（ビルド時の `--hex`）。S140 が消えたボード（ほかの BLE スタックのファームを書いた後など）にも、これ 1 回で書き戻せる
- S140 が入ったままのボードでは、同じ内容のページは書き換えがスキップされる
- 開発中に毎回 S140 を送るのが面倒なら `--hex` を外す（アプリだけで約 23KB、S140 込みで約 170KB）
- 出荷時の構成と同じなので、Arduino（Bluefruit）のスケッチもそのまま書き戻せる

### SWD デバッガで書き込むとき

probe-rs はアプリの領域（0x27000〜）だけを書き換えます。S140 が入っていない場合は、先に一度リポジトリのルートで次を実行して書いておきます。

```sh
probe-rs download --chip nRF52840_xxAA --binary-format hex vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_softdevice.hex
```

起動直後に SoftDevice の RAM 不足で止まった場合は、ログに出る推奨アドレスに `memory.x` の RAM ORIGIN を合わせてください。

## 設定の書き込み

起動時（リセット直後）に押しているボタンでモードが変わります。設定は、設定モードで起動して sh-config から書き込みます。

| 起動時に押すボタン | モード | BLE 名 |
|---|---|---|
| なし | 通常: BLE キーボード | `SH-CON2` |
| D6 または D7（ボタン 0 / 1） | 設定: sh-config から設定を書き込む | `SH-CONF` |
| D8（ボタン 2） | ペアリング: 記憶している相手を忘れてから通常モードで起動 | `SH-CON2` |

- ペアリング済みの相手がいる間は、その相手からしか接続を受け付けない。別の PC・スマホにつなぎ替えるときはペアリングモードで起動する
- 設定は保存だけされ、反映は次に通常モードで起動したとき
- 設定モードの BLE アドレスは起動ごとにランダム。ペアリング済みの PC が `SH-CON2` と同じ機器だと思わないようにするため。通常モードのアドレスは固定
- 設定は最大 512 バイトまで保存できる
- 設定がない・壊れている場合は、本体のボタン D6 / D7 / D8 = `a` / `b` / `c` で動く
- 壊れた設定データは保存しない（今までの設定が残る）

## ジェスチャー（XIAO nRF52840 Sense のみ）

ジェスチャーボタンを押したまま本体を約 18 度回すと、最初に回した軸と向きのキーが入力され、ボタンを離すまで押したままになります。
別の向きを入力するには、ボタンを押し直します。

## LED

点滅の図は、実際と同じ時間で動きます（起動直後の合図だけは、実際には 1 回で終わります）。

| 状態 | 点滅 | パターン |
|---|---|---|
| 起動直後 | <img src="images/led-startup.gif" width="48" height="48" alt=""> | 赤 → 緑 → 青 を順に 1 回ずつ点灯 |
| 接続待ち（ペアリング済みの相手を待つ） | <img src="images/led-advertising.gif" width="48" height="48" alt=""> | 青を短く 1 回点滅、1 秒周期 |
| ペアリング待ち（相手を記憶していない） | <img src="images/led-pairing.gif" width="48" height="48" alt=""> | 青を短く 2 回点滅、1 秒周期 |
| 接続中 | <img src="images/led-connected.gif" width="48" height="48" alt=""> | 緑を短く 2 回点滅、3 秒周期 |
| 設定モードで接続待ち | <img src="images/led-config-advertising.gif" width="48" height="48" alt=""> | 紫を短く 1 回点滅、1 秒周期 |
| 設定モードで接続中 | <img src="images/led-config-connected.gif" width="48" height="48" alt=""> | 紫を長めに 1 回点灯、2 秒周期 |
| 異常停止（panic） | <img src="images/led-panic.gif" width="48" height="48" alt=""> | 赤が速く点滅し続ける |

## 仕様

| 項目 | 値 |
|---|---|
| BLE スタック | Nordic SoftDevice S140 v7.3.0（nrf-softdevice 経由）。Bluetooth SIG 認証済み（QDID 138767、Controller + Host） |
| ペアリング | LE Secure Connections（Just Works）、相手 1 台を記憶 |
| 設定・ペアリング情報の保存場所 | フラッシュの 0xEA000〜0xF4000 |
| 受け付ける機種 | v2 右手用（0x0003）/ 左手用（0x0004）、ジャイロ付きの右手用（0x0005）/ 左手用（0x0006） |
| ピン | 本体のボタン D6 / D7 / D8（押すと GND に落ちる、内蔵プルアップ）、パッド基板 I2C（SDA D4、SCL D5、アドレス 0x19）、電池電圧の測定 A0（P0.02） |

nrf-softdevice は、LESC と Long Write に対応させた[フォーク](https://github.com/Kume/nrf-softdevice/tree/claude/awesome-tesla-lc00px)を使っています（ルートの `Cargo.toml` の `[patch]`）。

### BLE で読める値

- `web/battery-viewer.html` を Chrome / Edge で開いて「接続」を押す
  （ファイルを直接開いて動かない場合は `python3 -m http.server` で localhost から開く）
- またはスマホの **nRF Connect** アプリで `SH-CON2`（設定モードなら `SH-CONF`）に接続

| サービス | キャラクタリスティック | 形式 |
|---|---|---|
| Device Information (0x180A) | Model Number (0x2A24) | 文字列（`SH-CONTROLLER-NRF52 (XIAO nRF52840)`） |
| 〃 | Firmware Revision (0x2A26) | 文字列（書き込んだファームウェアのバージョン） |
| Device Status `bf1d0100-…` | ADC 電圧 `bf1d0101-…` | u16 LE [mV]（測定端子の電圧） |
| 〃 | ADC 生値 `bf1d0102-…` | i16 LE（12bit、フルスケール 3.6V） |

測定端子は A0（P0.02）です。

## 電源と電池電圧の測定

電源は **乾電池 + 昇圧** の想定です。電池の種類に応じた換算（残量 %）は電源構成が決まってから入れます。

- 測定端子: **A0（P0.02 / AIN0）**。**昇圧前**の乾電池の電圧（+ 側）をつなぐ。GND は共通にする
- 端子に入れてよいのは VDD（3.3V）まで。乾電池 2 本（新品で最大約 3.2V）なら直結、3 本以上なら分圧が必要
- 何もつながないと A0 は浮いた状態なので、値は不定になる
- **乾電池を BAT パッドにつながないこと**。BAT パッドは LiPo 用の充電 IC につながっていて、USB 給電中に充電しようとする
- P0.14 は **常に LOW**。HIGH にすると P0.31 に約 3.6V かかり、端子の定格を超えるおそれがある
