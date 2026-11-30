from pathlib import Path
import sys

from PIL import Image


source = Path("native/macos/AppIcon-preview.png")
out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
image = Image.open(source).convert("RGBA")
if "--dev" in sys.argv:
    hsv = image.convert("RGB").convert("HSV")
    hue, sat, val = hsv.split()
    # Rotate the original green gradients towards orange and retain alpha.
    hue = hue.point([(level - 77) % 256 for level in range(256)])
    color = Image.merge("HSV", (hue, sat, val)).convert("RGBA")
    color.putalpha(image.getchannel("A"))
    color.save(out / "AppIcon.png")
    image = color
else:
    (out / "AppIcon.png").write_bytes(source.read_bytes())
image.save(out / "AppIcon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
