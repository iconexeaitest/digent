"""Turns the pictures of live.mjs into the ones built into the Help pages.
   python3 tests/e2e/help-images.py <live output folder>   (needs Pillow)"""
import pathlib, sys
from PIL import Image
src, dst = pathlib.Path(sys.argv[1]), pathlib.Path(__file__).parents[2] / "ui" / "help"
dst.mkdir(exist_ok=True)
names = []
for f in sorted(src.glob("help-*.png")):
    im = Image.open(f).convert("RGB")
    im.thumbnail((1500, 1500), Image.LANCZOS)
    im.save(dst / (f.stem[5:] + ".webp"), quality=78, method=6)
    names.append(f.stem[5:] + ".webp")
rs = dst.parents[1] / "src" / "help_images.rs"
text = rs.read_text()
rs.write_text(text[: text.index("\nimages!(")] + "\nimages!(\n" + "".join(f'    "{n}",\n' for n in names) + ");\n")
print(names, sum(p.stat().st_size for p in dst.glob("*.webp")) // 1024, "KB")
