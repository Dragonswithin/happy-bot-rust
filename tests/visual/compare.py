#!/usr/bin/env python3
"""Compare the original and Rust snapshots page by page.

Reads OUT/kde/*.png and OUT/rust/*.png, writes OUT/diff/<page>.png with
changed pixels in magenta over a faded copy of the original, and prints one
line per page with the share of pixels whose channels differ by more than a
small tolerance. Exit status 1 when any page exceeds the limit or is missing
on one side. Needs Pillow.
"""
import sys
from pathlib import Path

from PIL import Image, ImageChops

TOLERANCE = 24  # per channel, absorbs antialiasing and font hinting
LIMIT = 0.5  # percent of pixels


def main(out: Path) -> int:
    (out / "diff").mkdir(exist_ok=True)
    pages = sorted({p.name for p in (out / "kde").glob("*.png")} | {p.name for p in (out / "rust").glob("*.png")})
    worst = 0
    for name in pages:
        a, b = out / "kde" / name, out / "rust" / name
        if not a.exists() or not b.exists():
            print(f"MISSING {name}")
            worst = 1
            continue
        left, right = Image.open(a).convert("RGB"), Image.open(b).convert("RGB")
        if left.size != right.size:
            print(f"SIZE    {name}: {left.size} vs {right.size}")
            width, height = max(left.width, right.width), max(left.height, right.height)
            left = left.crop((0, 0, width, height))
            right = right.crop((0, 0, width, height))
            worst = 1
        delta = ImageChops.difference(left, right).convert("L").point(lambda v: 255 if v > TOLERANCE else 0)
        changed = delta.histogram()[255] * 100 / (delta.width * delta.height)
        overlay = Image.blend(left, Image.new("RGB", left.size, "white"), 0.7)
        overlay.paste(Image.new("RGB", left.size, (255, 0, 255)), mask=delta)
        overlay.save(out / "diff" / name)
        status = "ok     " if changed <= LIMIT else "DIFFERS"
        worst = worst or int(changed > LIMIT)
        print(f"{status} {name}: {changed:.2f}% of pixels")
    return worst


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
