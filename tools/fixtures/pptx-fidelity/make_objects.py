from pathlib import Path
import re, zipfile, io
from lxml import etree as E
from pptx import Presentation
from pptx.util import Inches, Pt
from pptx.enum.chart import XL_CHART_TYPE
from pptx.chart.data import CategoryChartData
base=Path(__file__).parent
repo=base.resolve().parents[2]
t=(repo/'src-tauri/src/engine/docview/ppt_objects.rs').read_text()
get=lambda name:re.search('const '+name+r': &str = r#"(.*?)"#;',t,re.S).group(1)
ns={'p':'http://schemas.openxmlformats.org/presentationml/2006/main','a':'http://schemas.openxmlformats.org/drawingml/2006/main','dgm':'http://schemas.openxmlformats.org/drawingml/2006/diagram','dsp':'http://schemas.microsoft.com/office/drawing/2008/diagram','r':'http://schemas.openxmlformats.org/officeDocument/2006/relationships','c':'http://schemas.openxmlformats.org/drawingml/2006/chart'}
attrs=' '.join(f'xmlns:{k}="{v}"' for k,v in ns.items())
p=Presentation();p.slide_width=Inches(12);p.slide_height=Inches(6.75)
p.core_properties.author="Синтетический тест"
for idx in range(2):
 s=p.slides.add_slide(p.slide_layouts[6])
 ttl=s.shapes.add_textbox(Inches(.55), Inches(.3), Inches(11), Inches(.65))
 ttl.text_frame.text=['График и схема из файла','Те же узлы без сохранённого рисунка'][idx];ttl.text_frame.paragraphs[0].font.size=Pt(28)
 data=CategoryChartData();data.categories=['Сценарий А','Сценарий Б'];data.add_series('Стоимость',(73,41))
 s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED,Inches(.5),Inches(1.7),Inches(5.3),Inches(3.9),data)
buf=io.BytesIO(); p.save(buf)
with zipfile.ZipFile(buf) as src:
 parts={n:src.read(n) for n in src.namelist()}
ct=E.fromstring(parts['[Content_Types].xml'])
for i in [1,2]:
 path=f'ppt/slides/slide{i}.xml'
 root=E.fromstring(parts[path])
 frame=f'<p:graphicFrame {attrs}><p:nvGraphicFramePr><p:cNvPr id="12" name="Пример SmartArt"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="5800000" y="1850000"/><a:ext cx="4550000" cy="2750000"/></p:xfrm><a:graphic><a:graphicData uri="{ns["dgm"]}"><dgm:relIds r:dm="rIdScheme"/></a:graphicData></a:graphic></p:graphicFrame>'
 root.find('.//p:spTree',ns).append(E.fromstring(frame.encode()));parts[path]=E.tostring(root, encoding='utf-8')
 rpath=f'ppt/slides/_rels/slide{i}.xml.rels'
 rs=E.fromstring(parts[rpath]); E.SubElement(rs,f'{{{rs.nsmap[None]}}}Relationship',Id='rIdScheme',Type=ns['r']+'/diagramData',Target=f'../diagrams/data{i}.xml');parts[rpath]=E.tostring(rs)
 data=get('DIAGRAM').replace('<dgm:dataModel>',f'<dgm:dataModel {attrs}>')
 path=f'/ppt/diagrams/data{i}.xml';parts[path[1:]]=data.encode()
 E.SubElement(ct,f'{{{ct.nsmap[None]}}}Override',PartName=path,ContentType='application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml')
 if i==1:
  w=get('DRAW').replace('<dsp:drawing>',f'<dsp:drawing {attrs}>')
  w=w.replace('cx="22500"','cx="73000"').replace('cy="15000"','cy="15000"').replace('<a:bodyPr/>','<a:bodyPr anchor="ctr"/><a:lstStyle/>')
  first=w[w.index('<dsp:sp>'):w.index('</dsp:sp>')+len('</dsp:sp>')]
  first=first.replace('Исходные данные','Результат').replace('y="10012"','y="31012"').replace('val="00AAAA"','val="E8BC59"')
  w=w.replace('</dsp:spTree>',first+'</dsp:spTree>')
  path='/ppt/diagrams/drawing1.xml';parts[path[1:]]=w.encode()
  parts['ppt/diagrams/_rels/data1.xml.rels']=f'<Relationships xmlns="{rs.nsmap[None]}"><Relationship Id="layout" Target="drawing1.xml" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing"/></Relationships>'.encode()
  E.SubElement(ct,f'{{{ct.nsmap[None]}}}Override',PartName=path,ContentType='application/vnd.ms-office.drawingml.diagramDrawing+xml')
parts['[Content_Types].xml']=E.tostring(ct)
with zipfile.ZipFile(base/'objects.pptx','w',zipfile.ZIP_DEFLATED) as z:
 for k,v in parts.items():z.writestr(k,v)
