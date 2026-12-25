/*
 * XIAO nRF52840 のフラッシュ配置（出荷時の構成そのまま: Adafruit ブートローダー + SoftDevice S140 v7.3.0）
 *
 *  0x00000000 - 0x00001000  MBR
 *  0x00001000 - 0x00027000  SoftDevice S140 v7.3.0（BLE スタック本体。Nordic 提供のバイナリ）
 *  0x00027000 - 0x000EA000  アプリ（このファームウェア）
 *  0x000EA000 - 0x000F4000  App Data（40KB）… ブートローダーが書き換えない領域
 *    0x000EA000 - 0x000ED000  このファームウェアの設定保存（12KB）
 *    0x000ED000 - 0x000F4000  C++ 版（Bluefruit の InternalFS）の設定保存。残りデータがあるので使わない
 *  0x000F4000 - 0x00100000  Adafruit ブートローダー + その設定
 *
 * RAM の先頭は SoftDevice が使う。必要量は BLE の設定（接続数・MTU など）で変わり、
 * 足りないと起動時に「必要な RAM 開始アドレス」をログに出して停止する。その値に合わせて調整する。
 */
MEMORY
{
  FLASH : ORIGIN = 0x00027000, LENGTH = 0xEA000 - 0x27000
  RAM   : ORIGIN = 0x20008000, LENGTH = 256K - 32K
}

__config_storage_start = 0x000EA000;
__config_storage_end   = 0x000ED000;
