from pptx import Presentation
from pptx.dml.color import RGBColor
from pptx.enum.shapes import MSO_SHAPE, MSO_CONNECTOR
from pptx.enum.chart import XL_CHART_TYPE
from pptx.chart.data import CategoryChartData
from pptx.util import Inches, Pt
from pptx.oxml.xmlchemy import OxmlElement
from pptx.oxml.ns import qn
from pathlib import Path
out=Path(__file__).parent
p=Presentation()
p.core_properties.author="Synthetic fixture"
p.slide_width=Inches(13.33333); p.slide_height=Inches(7.5)
s=p.slides.add_slide(p.slide_layouts[6])
# White text on gradient background; native PowerPoint style inheritance.
s.background.fill.gradient()
st=s.background.fill.gradient_stops
st[0].color.rgb=RGBColor.from_string("9DBDDD");st[1].color.rgb=RGBColor.from_string("173E69")
s.background.fill.gradient_angle=90
title=s.shapes.add_textbox(Inches(.8),Inches(1.7),Inches(11.9),Inches(1.4))
title.text_frame.text="Синтетический аналитический отчёт"
for par in title.text_frame.paragraphs:
    par.font.size=Pt(36);par.font.bold=True;par.font.color.rgb=RGBColor.from_string("FFFFFF")
shape=s.shapes.add_shape(MSO_SHAPE.HEXAGON,Inches(10.8),Inches(.4),Inches(1.7),Inches(1.3))
shape.fill.solid();shape.fill.fore_color.rgb=RGBColor.from_string("268D90")
shape.text_frame.text="+"
shape.text_frame.paragraphs[0].font.color.rgb=RGBColor.from_string("FFFFFF")
shape.text_frame.paragraphs[0].font.size=Pt(32)
s2=p.slides.add_slide(p.slide_layouts[6])
s2.background.fill.solid();s2.background.fill.fore_color.rgb=RGBColor.from_string("F1F4F7")
title=s2.shapes.add_textbox(Inches(.7),Inches(.4),Inches(11),Inches(.7));title.text="Распределение по категориям"
title.text_frame.paragraphs[0].font.size=Pt(28)
d=CategoryChartData();d.categories=["А","Б","В"];d.add_series("Цена",[12,29,17]);d.add_series("Объём",[23,31,9])
s2.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED,Inches(.8),Inches(1.5),Inches(8.5),Inches(5.1),d)
for i,(y,label) in enumerate([(2.0,"Исходные данные"),(3.1,"Проверка"),(4.2,"Итог")]):
    sh=s2.shapes.add_shape([MSO_SHAPE.DIAMOND,MSO_SHAPE.ROUNDED_RECTANGLE,MSO_SHAPE.RIGHT_ARROW][i],Inches(9.5),Inches(y),Inches(3),Inches(.8))
    sh.text_frame.text=label;sh.fill.solid();sh.fill.fore_color.rgb=RGBColor.from_string("1C6572")
    sh.text_frame.paragraphs[0].font.color.rgb=RGBColor.from_string("FFFFFF")
p.save(out/"design.pptx")
