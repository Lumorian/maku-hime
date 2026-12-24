#!/usr/bin/env python3
"""从矢量母版生成全站图标。

标记：**巾**——「幕」的语义底部，一块垂着的布。方框是布面，中间的竖笔既是布褶
也是「巾」的竖笔，并穿出布的下沿（这是它区别于「中」的那一笔）。
底色只有樱花粉 `#FB7299`，图形是纸白 `#FFF7F4`：**没有渐变、没有四角星、没有光**。

母版是 SVG，几何只在这个文件里定义一次：

* `docs/logo/mark.svg`        1024 图标母版（透明圆角）
* `docs/logo/mark-mono.svg`   单色版（只有图形，透明底，OBS 水印 / 单色印刷）
* `docs/logo/icon-1024.png`   栅格母版，喂给 `npx tauri icon`

**光学尺寸**：小尺寸不是把 1024 缩下去，而是加粗笔画、略微放大字形，
否则 16px 会糊成灰点。见 `RAMP`。

用法：`python3 scripts/gen-icons.py`（需要 `rsvg-convert`、Pillow；可选 @tauri-apps/cli）
输出（除 src-tauri/icons 外都会被 git 跟踪）：

  docs/logo/mark.svg / mark-mono.svg / icon-1024.png / icon-mono-1024.png
  src/assets/logo.png          侧栏 28px 品牌标
  public/favicon.png / favicon.ico / apple-touch-icon.png
  src-tauri/icons/*            桌面壳、托盘、AppImage、安装包
"""

from __future__ import annotations

import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
LOGO_DIR = ROOT / "docs" / "logo"

PINK = "#FB7299"
PAPER = "#FFF7F4"

# 圆角半径 / 边长。沿用成稿实测的 19.2%，和系统里其它图标对齐。
RADIUS_RATIO = 0.192

# 目标像素 → (笔画宽, 布面宽, 布面高, 上沿 y, 竖笔下端 y)
# 尺寸越大笔画越细；≤32px 明显加粗，保证小尺寸下三条竖笔不糊。
RAMP: dict[int, tuple[float, float, float, float, float]] = {
    1024: (72, 400, 450, 240, 880),
    512: (72, 400, 450, 240, 880),
    256: (74, 404, 452, 238, 884),
    180: (78, 410, 456, 234, 888),
    128: (84, 416, 458, 230, 890),
    96: (92, 424, 462, 226, 894),
    64: (98, 430, 464, 224, 898),
    48: (110, 440, 468, 220, 904),
    32: (132, 450, 472, 214, 916),
    24: (152, 460, 476, 210, 926),
    16: (176, 470, 480, 204, 940),
}


def geometry(size: int) -> tuple[float, float, float, float, float]:
    """取最接近目标尺寸的那一档光学参数。"""
    return RAMP[min(RAMP, key=lambda k: abs(k - size))]


def glyph_paths(stroke: float, box_w: float, box_h: float, top: float, tail: float,
                cx: float) -> str:
    """巾：方框 + 穿出下沿的竖笔。"""
    x1, x2 = cx - box_w / 2, cx + box_w / 2
    y2 = top + box_h
    return (
        f'<path d="M{x1:g} {top:g} H{x2:g} V{y2:g} H{x1:g} Z" fill="none" stroke="{{ink}}" '
        f'stroke-width="{stroke:g}" stroke-linejoin="round"/>'
        f'<path d="M{cx:g} {top:g} V{tail:g}" fill="none" stroke="{{ink}}" '
        f'stroke-width="{stroke:g}" stroke-linecap="round"/>'
    )


def svg(size: int, *, tile: bool = True, ink: str = PAPER, fill: str = PINK) -> tuple[str, int]:
    """返回 (svg 文本, 画布边长)。小尺寸按画布放大，保证 viewBox 与像素 1:1。"""
    stroke, box_w, box_h, top, tail = geometry(size)
    radius = round(size * RADIUS_RATIO, 2)
    body = f'<rect width="{size}" height="{size}" rx="{radius}" fill="{fill}"/>' if tile else ""
    scale = size / 1024
    body += glyph_paths(stroke * scale, box_w * scale, box_h * scale, top * scale,
                        tail * scale, size / 2).replace("{ink}", ink)
    text = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" '
            f'width="{size}" height="{size}">{body}</svg>')
    return text, size


def render(size: int, out: Path, *, tile: bool = True, ink: str = PAPER) -> Path:
    """用 rsvg 直接渲染到目标像素，避免二次缩放。"""
    text, canvas = svg(size, tile=tile, ink=ink)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", suffix=".svg", delete=False) as handle:
        handle.write(text)
        tmp = Path(handle.name)
    try:
        subprocess.run(["rsvg-convert", "-w", str(canvas), "-h", str(canvas), str(tmp),
                        "-o", str(out)], check=True)
    finally:
        tmp.unlink(missing_ok=True)
    return out


def write_ico(path: Path, sizes: list[int]) -> None:
    """手写 ICO：每个尺寸都是单独渲染的 PNG，而不是把一张大图往下缩。"""
    payloads: list[tuple[int, bytes]] = []
    with tempfile.TemporaryDirectory() as tmp:
        for size in sizes:
            png = render(size, Path(tmp) / f"{size}.png")
            payloads.append((size, png.read_bytes()))
    header = struct.pack("<HHH", 0, 1, len(payloads))
    offset = 6 + 16 * len(payloads)
    entries, blobs = b"", b""
    for size, data in payloads:
        edge = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", edge, edge, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    path.write_bytes(header + entries + blobs)


def main() -> int:
    if not shutil.which("rsvg-convert"):
        print("缺少 rsvg-convert（librsvg2）。Arch: pacman -S librsvg", file=sys.stderr)
        return 1

    LOGO_DIR.mkdir(parents=True, exist_ok=True)

    # 1. 矢量母版（提交进仓库，改标只改这里）
    (LOGO_DIR / "mark.svg").write_text(svg(1024)[0] + "\n")
    (LOGO_DIR / "mark-mono.svg").write_text(svg(1024, tile=False, ink=PINK)[0] + "\n")
    print("写出 docs/logo/mark.svg、mark-mono.svg")

    # 2. 栅格母版 + 单色版
    render(1024, LOGO_DIR / "icon-1024.png")
    render(1024, LOGO_DIR / "icon-mono-1024.png", tile=False, ink=PINK)
    print("写出 docs/logo/icon-1024.png、icon-mono-1024.png")

    # 3. 侧栏 / 浏览器
    render(128, ROOT / "src" / "assets" / "logo.png")
    print("写出 src/assets/logo.png（128px，侧栏 28px 的 4.5×，按小尺寸加粗）")

    public = ROOT / "public"
    public.mkdir(exist_ok=True)
    render(32, public / "favicon.png")
    write_ico(public / "favicon.ico", [16, 32, 48])
    render(180, public / "apple-touch-icon.png")
    print("写出 public/favicon.png、favicon.ico（16/32/48 分别出图）、apple-touch-icon.png")

    # 4. 桌面壳：先让 tauri 生成全套，再用光学尺寸覆盖小的那几张
    tauri = ROOT / "node_modules" / ".bin" / "tauri"
    icons = ROOT / "src-tauri" / "icons"
    if tauri.is_file() and shutil.which("node"):
        print("调用 npx tauri icon 生成 src-tauri/icons …")
        subprocess.run(["npx", "tauri", "icon", str(LOGO_DIR / "icon-1024.png")],
                       cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
        for mobile in ("android", "ios"):
            target = icons / mobile
            if target.is_dir():
                shutil.rmtree(target)
        # tauri 的小图是从 1024 硬缩的，笔画会发虚；这里换成本脚本的光学尺寸。
        for size, name in ((16, "16x16.png"), (24, "24x24.png"), (32, "32x32.png"),
                           (48, "48x48.png"), (64, "64x64.png"), (128, "128x128.png")):
            render(size, icons / name)
        write_ico(icons / "icon.ico", [16, 24, 32, 48, 64, 128, 256])
        print("已覆盖 src-tauri/icons 的 16/24/32/48/64/128 与 icon.ico（光学尺寸）")
        print("已清理 src-tauri/icons/{android,ios}（桌面版用不到）")
    else:
        print("没装 @tauri-apps/cli，跳过桌面图标；需要时手动跑：")
        print("  npx tauri icon docs/logo/icon-1024.png")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
