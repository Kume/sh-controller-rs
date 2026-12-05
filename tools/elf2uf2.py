#!/usr/bin/env python3
"""ELF（と任意の Intel HEX）を UF2 に変換する（依存ライブラリなし）。

使い方:
    python3 tools/elf2uf2.py <入力.elf> <出力.uf2> [--family nrf52840|rp2040|rp2350] [--hex 追加.hex ...]

ELF の物理アドレス（LMA）どおりにフラッシュへ書かれる。

XIAO nRF52840（SoftDevice 版）の例:
    python3 tools/elf2uf2.py target/thumbv7em-none-eabihf/release/fw-xiao-nrf fw-xiao-nrf.uf2 \\
        --hex vendor/s140_nrf52_7.3.0/s140_nrf52_7.3.0_softdevice.hex

--hex で SoftDevice を同梱すると、SoftDevice が消えているボードにも 1 回のコピーで書き戻せる。
（Adafruit ブートローダーは SoftDevice を「アプリの一部」として UF2 で受け付ける）
"""
import argparse
import struct
import sys

FAMILIES = {
    "nrf52840": 0xADA52840,
    "rp2040": 0xE48BFF56,
    "rp2350": 0xE48BFF59,  # RP2350 Arm Secure
}
PAYLOAD = 256
NRF_MBR_END = 0x1000  # MBR はブートローダーが使うので絶対に書かない


def load_elf(path):
    data = open(path, "rb").read()
    if data[:4] != b"\x7fELF" or data[4] != 1:
        sys.exit(f"{path}: 32bit ELF ではありません")
    phoff, = struct.unpack_from("<I", data, 0x1C)
    phentsize, phnum = struct.unpack_from("<HH", data, 0x2A)
    segs = []
    for i in range(phnum):
        p_type, off, _vaddr, paddr, filesz, _memsz, _flags, _align = struct.unpack_from(
            "<8I", data, phoff + i * phentsize)
        if p_type == 1 and filesz > 0:  # PT_LOAD
            segs.append((paddr, data[off:off + filesz]))
    return segs


def load_hex(path):
    segs, base = [], 0
    for lineno, line in enumerate(open(path), 1):
        line = line.strip()
        if not line.startswith(":"):
            continue
        raw = bytes.fromhex(line[1:])
        if sum(raw) & 0xFF:
            sys.exit(f"{path}:{lineno}: チェックサム不一致")
        n, addr, rtype, payload = raw[0], (raw[1] << 8) | raw[2], raw[3], raw[4:4 + raw[0]]
        if rtype == 0x00:
            segs.append((base + addr, payload))
        elif rtype == 0x01:
            break
        elif rtype == 0x02:
            base = int.from_bytes(payload, "big") << 4
        elif rtype == 0x04:
            base = int.from_bytes(payload, "big") << 16
    return segs


def to_pages(segs, min_addr):
    pages = {}
    for addr, blob in segs:
        for i, b in enumerate(blob):
            a = addr + i
            if a < min_addr:
                continue
            page = pages.setdefault(a - a % PAYLOAD, bytearray(b"\xff" * PAYLOAD))
            page[a % PAYLOAD] = b
    return sorted(pages.items())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("elf")
    ap.add_argument("uf2")
    ap.add_argument("--family", default="nrf52840", choices=FAMILIES)
    ap.add_argument("--hex", action="append", default=[], help="一緒に書き込む Intel HEX（SoftDevice など）")
    args = ap.parse_args()

    segs = load_elf(args.elf)
    for h in args.hex:
        segs += load_hex(h)

    min_addr = NRF_MBR_END if args.family == "nrf52840" else 0
    pages = to_pages(segs, min_addr)
    family = FAMILIES[args.family]
    out = bytearray()
    for n, (addr, payload) in enumerate(pages):
        header = struct.pack("<8I", 0x0A324655, 0x9E5D5157, 0x00002000, addr, PAYLOAD, n, len(pages), family)
        block = header + payload + b"\x00" * (476 - PAYLOAD) + struct.pack("<I", 0x0AB16F30)
        assert len(block) == 512
        out += block
    open(args.uf2, "wb").write(out)
    print(f"{args.uf2}: {len(pages)} blocks, 0x{pages[0][0]:08x} - 0x{pages[-1][0] + PAYLOAD:08x}")


if __name__ == "__main__":
    main()
