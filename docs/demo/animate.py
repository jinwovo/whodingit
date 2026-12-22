"""Puts the frames from make.mjs together as docs/img/demo.webp."""
import json, pathlib
from PIL import Image

root = pathlib.Path(__file__).resolve().parents[2]
shots = root / "target" / "demo"
info = json.loads((shots / "frames.json").read_text())
images = [Image.open(shots / f["file"]).convert("RGBA") for f in info["frames"]]
times = [round(f["ticks"] * 1000 / info["fps"]) for f in info["frames"]]
out = root / "docs" / "img" / "demo.webp"
images[0].save(out, save_all=True, append_images=images[1:], duration=times, loop=0, quality=88, method=4, minimize_size=False)
print(out.name, images[0].size, len(images), "frames,", round(sum(times) / 1000, 1), "s,", out.stat().st_size // 1024, "KB")
