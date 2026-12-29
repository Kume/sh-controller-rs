#!/usr/bin/env python3
"""docs/images/led-*.gif（LED の点滅パターンの図）を作る。

点滅の時間は fw-xiao-nrf/src/led.rs の定数から読むので、パターンを変えたら作り直す。

実行（リポジトリのルートで。Pillow が必要）: python3 tools/led_gifs.py
"""

import re
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/images"
SIZE = 96  # 文書では半分の大きさで表示する
BACKGROUND = (32, 34, 38)
OFF = (70, 73, 80)
COLORS = {"Red": (255, 60, 50), "Green": (50, 225, 90), "Blue": (60, 130, 255), "Magenta": (205, 85, 255)}

# led.rs の定数名 → ファイル名
PATTERNS = {
    "ADVERTISING": "advertising",
    "PAIRING": "pairing",
    "CONNECTED": "connected",
    "CONFIG_ADVERTISING": "config-advertising",
    "CONFIG_CONNECTED": "config-connected",
}


def frame(color):
    """LED 1 個の絵。color が None なら消灯"""
    scale = 4  # 大きく描いて縮め、輪郭をなめらかにする
    n = SIZE * scale
    image = Image.new("RGB", (n, n), BACKGROUND)
    box = [n * 0.32, n * 0.32, n * 0.68, n * 0.68]
    if color is None:
        ImageDraw.Draw(image).ellipse(box, fill=OFF)
    else:
        glow = Image.new("RGB", (n, n))
        ImageDraw.Draw(glow).ellipse([n * 0.24, n * 0.24, n * 0.76, n * 0.76], fill=COLORS[color])
        image = ImageChops.screen(image, glow.filter(ImageFilter.GaussianBlur(n * 0.09)))
        draw = ImageDraw.Draw(image)
        draw.ellipse(box, fill=COLORS[color])
        core = tuple((c + 255 * 2) // 3 for c in COLORS[color])
        draw.ellipse([n * 0.41, n * 0.41, n * 0.59, n * 0.59], fill=core)
    return image.resize((SIZE, SIZE), Image.LANCZOS)


def save(name, steps):
    """steps: (色または None, 時間 ms) の列。GIF の時間の単位は 10ms"""
    assert all(ms % 10 == 0 for _, ms in steps), name
    frames = [frame(color) for color, _ in steps]
    # 全フレームで同じ色の表を使い、消灯中の色が揺れないようにする
    strip = Image.new("RGB", (SIZE * len(frames), SIZE))
    for i, f in enumerate(frames):
        strip.paste(f, (SIZE * i, 0))
    palette = strip.quantize(256)
    frames = [f.quantize(palette=palette, dither=Image.Dither.NONE) for f in frames]
    path = OUT / f"led-{name}.gif"
    frames[0].save(path, save_all=True, append_images=frames[1:], duration=[ms for _, ms in steps], loop=0)
    print(f"{path.relative_to(ROOT)}: {path.stat().st_size} bytes, {sum(ms for _, ms in steps)} ms")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    source = (ROOT / "fw-xiao-nrf/src/led.rs").read_text(encoding="utf-8")
    for const, name in PATTERNS.items():
        body = re.search(rf"^const {const}: &\[Step\] = &\[(.*?)\];", source, re.M | re.S)[1]
        steps = []
        for color, on, off in re.findall(r"Color::(\w+), (\d+), (\d+)", body):
            steps += [(color, int(on)), (None, int(off))]
        save(name, steps)
    # 起動の合図は 1 回だけ流れる。図では間を空けて繰り返す
    save("startup", [("Red", 150), ("Green", 150), ("Blue", 150), (None, 1550)])
    # 異常停止は led.rs の panic_blink（100ms ごとに点灯と消灯。RP2040 版も同じ）
    save("panic", [("Red", 100), (None, 100)])


if __name__ == "__main__":
    main()
