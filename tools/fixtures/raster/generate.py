"""Rebuild small, entirely synthetic pixel fixtures (Pillow with libtiff/AVIF)."""
from pathlib import Path
from PIL import Image, ImageDraw
dest = Path(__file__).parent
pages = []
for number, color in [(1,"#e62424"),(2,"#224cd0")]:
    im = Image.new("RGB",(120,80),color)
    d = ImageDraw.Draw(im)
    d.rectangle((15,22,105,58), fill="white")
    d.text((24,32),"PAGE %d" % number,fill="black")
    pages.append(im)
pages[0].save(dest/"two-pages.tiff",save_all=True,append_images=pages[1:],compression="tiff_lzw")
pages[1].save(dest/"still.avif",quality=82)
