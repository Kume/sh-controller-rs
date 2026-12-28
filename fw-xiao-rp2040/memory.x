/*
 * XIAO RP2040 のフラッシュ配置（2MB）
 *
 *  0x10000000 - 0x10000100  boot2（フラッシュを読むための 2 段目ブートローダー。embassy-rp が入れる）
 *  0x10000100 - 0x101F0000  アプリ（このファームウェア）
 *  0x101F0000 - 0x10200000  設定の保存領域（64KB）。C++ 版と同じ場所で、先頭の 4KB だけを使う
 *
 * 設定の場所は src/storage.rs の CONFIG_OFFSET と同じにすること。
 */
MEMORY
{
  BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
  FLASH : ORIGIN = 0x10000100, LENGTH = 0x1F0000 - 0x100
  RAM   : ORIGIN = 0x20000000, LENGTH = 264K
}
