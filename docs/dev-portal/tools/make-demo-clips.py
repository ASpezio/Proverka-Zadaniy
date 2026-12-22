#!/usr/bin/env python3
"""Build the three slide sequences from the actual application PNGs.

Each native screenshot stays on screen for three seconds. Small captures sit
on a matte at 1:1; do not resize type to fill the canvas. The regular site
build copies the finished files and does not require Pillow or FFmpeg.
"""
from pathlib import Path
import subprocess
import tempfile

from PIL import Image

DOCS = Path(__file__).resolve().parents[2]
SOURCE = DOCS / "screenshots"
DEST = DOCS / "dev-portal/assets/media"
SIZE = (1480, 1040)
CLIPS = {
    "task-creation": ("tasks", "generator", "task-photo"),
    "work-intake": ("works", "docview", "check"),
    "model-diagnostics": ("model", "passport", "mcplog"),
}


def native_frame(name):
    with Image.open(SOURCE / (name + ".png")) as image:
        frame = image.convert("RGB")
    if frame.width > SIZE[0] or frame.height > SIZE[1]:
        raise ValueError(f"{name}: larger source than canvas; revise SIZE and HTML dimensions")
    if frame.size == SIZE:
        return frame
    canvas = Image.new("RGB", SIZE, "#e1e6f4")
    canvas.paste(frame, ((SIZE[0] - frame.width) // 2, (SIZE[1] - frame.height) // 2))
    return canvas


def build(name, names):
    frames = [native_frame(source) for source in names]
    frames[0].save(DEST / (name + "-poster.webp"), lossless=True, quality=100, method=4)
    palettes = [f.quantize(colors=256, method=Image.Quantize.MEDIANCUT,
                           dither=Image.Dither.FLOYDSTEINBERG) for f in frames]
    palettes[0].save(DEST / (name + ".gif"), save_all=True, append_images=palettes[1:],
                     duration=[3000] * len(palettes), loop=0, optimize=True, disposal=2)

    with tempfile.TemporaryDirectory() as work:
        for index, frame in enumerate(frames):
            frame.save(Path(work) / f"{index:02}.png", compress_level=2)
        # VP9 profile 0 stays broadly playable; no extra quantization of the
        # converted YUV frames. The original RGB PNG remains the pixel reference.
        subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                        "-threads", "2", "-framerate", "1/3", "-i", str(Path(work) / "%02d.png"),
                        "-t", str(3 * len(frames)), "-vf", "fps=10,format=yuv420p",
                        "-c:v", "libvpx-vp9", "-lossless", "1", "-b:v", "0",
                        "-cpu-used", "4", "-row-mt", "1", "-threads", "2", "-an",
                        str(DEST / (name + ".webm"))], check=True)
    for suffix in (".gif", ".webm", "-poster.webp"):
        asset = DEST / (name + suffix)
        print(f"{asset.name}: {asset.stat().st_size} bytes")


if __name__ == "__main__":
    for clip, sources in CLIPS.items():
        build(clip, sources)
