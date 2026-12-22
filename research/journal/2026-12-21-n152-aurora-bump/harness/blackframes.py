"""N152: mean brightness and dark-pixel share of each loopNNNNN.png in a folder (frame capture of the board load)."""
import sys
from pathlib import Path

from PIL import Image, ImageStat

for folder in sys.argv[1:]:
    rows = []
    for p in sorted(Path(folder).glob("loop*.png")):
        im = Image.open(p).convert("L")
        mean = ImageStat.Stat(im).mean[0]
        hist = im.histogram()
        dark = sum(hist[:8]) / (im.width * im.height)
        rows.append((p.stem[4:], mean, dark))
    black = [r for r in rows if r[2] > 0.98]
    print(f"{folder}: {len(rows)} frames, {len(black)} black (>98% pixels under 8)")
    print("  " + " ".join(f"{int(n)}:{m:.0f}" for n, m, d in rows))
