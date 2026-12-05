# SoftDevice S140 v7.3.0

Nordic Semiconductor の BLE スタック（バイナリ）。XIAO nRF52840 の出荷時に書き込まれているものと同じバージョン。

- 出典: Adafruit_nRF52_Bootloader リポジトリ（`lib/softdevice/s140_nrf52_7.3.0/`）。元は Nordic の配布物
- ライセンス: `s140_nrf52_7.3.0_license-agreement.txt`（Nordic の IC 上でのみ使用可、改変・逆アセンブル不可）
- Bluetooth SIG 認証: QDID 138767

`tools/elf2uf2.py --hex` でアプリと一緒に UF2 に入れられる。
すでに S140 が入っているボードに書いても同じ内容で上書きされるだけなので害はない。
