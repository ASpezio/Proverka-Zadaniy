"""Rebuild paired, original synthetic slides; LibreOffice is only a fixture authoring tool."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import subprocess
from PIL import Image, ImageDraw
from pptx import Presentation
from pptx.dml.color import RGBColor
from pptx.enum.shapes import MSO_SHAPE
from pptx.util import Inches, Pt
out = Path(__file__).resolve().parent
with TemporaryDirectory() as tmp:
    tmp = Path(tmp)
    im = Image.new("RGB", (192, 96), "#fbfaf6")
    pen = ImageDraw.Draw(im)
    pen.rectangle((12, 12, 75, 82), fill="#153d63")
    pen.ellipse((106, 20, 167, 80), fill="#e99a46")
    im.save(tmp/"figure.png")
    p = Presentation()
    p.core_properties.author = "Fixture"
    p.core_properties.last_modified_by = "Fixture"
    s = p.slides.add_slide(p.slide_layouts[6])
    box = s.shapes.add_textbox(Inches(.55), Inches(.4), Inches(8), Inches(.8))
    box.text_frame.text = "Две фигуры"
    box.text_frame.paragraphs[0].font.size = Pt(32)
    rect = s.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(.5), Inches(1.7), Inches(2), Inches(1))
    rect.fill.solid()
    rect.fill.fore_color.rgb = RGBColor.from_string("24638A")
    circle = s.shapes.add_shape(MSO_SHAPE.OVAL, Inches(3.2), Inches(1.7), Inches(1), Inches(1))
    circle.fill.solid()
    circle.fill.fore_color.rgb = RGBColor.from_string("E99644")
    s.shapes.add_picture(str(tmp/"figure.png"), Inches(1), Inches(3.1), Inches(4), Inches(2))
    s = p.slides.add_slide(p.slide_layouts[6])
    s.shapes.add_textbox(Inches(1), Inches(1.2), Inches(7), Inches(.8)).text = "Второй слайд"
    s.shapes.add_picture(str(tmp/"figure.png"), Inches(1.5), Inches(2.5), Inches(2), Inches(1))
    file = out/"layout.pptx"
    p.save(file)
    subprocess.run([os.environ.get("SOFFICE", "soffice"), "-env:UserInstallation="+(tmp/"profile").as_uri(),
                    "--headless","--convert-to","ppt:MS PowerPoint 97","--outdir",str(out),str(file)], check=True)
