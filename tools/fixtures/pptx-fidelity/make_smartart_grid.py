from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED
from lxml import etree as E
folder=Path(__file__).parent
sample=folder/'objects.pptx'
ns={'p':'http://schemas.openxmlformats.org/presentationml/2006/main','a':'http://schemas.openxmlformats.org/drawingml/2006/main','dgm':'http://schemas.openxmlformats.org/drawingml/2006/diagram','dsp':'http://schemas.microsoft.com/office/drawing/2008/diagram','r':'http://schemas.openxmlformats.org/officeDocument/2006/relationships','c':'http://schemas.openxmlformats.org/drawingml/2006/chart'}
attrs=' '.join(f'xmlns:{k}="{v}"' for k,v in ns.items())
with ZipFile(sample) as z: parts={p:z.read(p) for p in z.namelist()}
labels=['Обзор рынка','Финансовые показатели','Угрозы','Выбор стратегии']
for i in [1,2]:
    p=f'ppt/slides/slide{i}.xml'
    doc=E.fromstring(parts[p]); tree=doc.find('.//p:spTree',ns)
    for f in tree.findall('p:graphicFrame',ns):
        if f.find('.//dgm:relIds',ns) is None:tree.remove(f)
        else:
            f.find('p:xfrm/a:off',ns).attrib.update({'x':"853000",'y':"1050000"})
            f.find('p:xfrm/a:ext',ns).attrib.update({'cx':"9240000",'cy':"4320000"})
    tree.find('p:sp/p:txBody/a:p/a:r/a:t',ns).text='Повестка дня' if i==1 else 'Та же схема без чертежа'
    parts[p]=E.tostring(doc,encoding='utf-8')
    data=''.join(f'<dgm:pt modelId="p{j}"><dgm:t><a:p><a:r><a:t>{l}</a:t></a:r></a:p></dgm:t></dgm:pt>' for j,l in enumerate(labels))
    parts[f'ppt/diagrams/data{i}.xml']=f'<dgm:dataModel {attrs}><dgm:ptLst>{data}</dgm:ptLst><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt relId="grid-cache"/></a:ext></dgm:extLst></dgm:dataModel>'.encode()
    if i==1:
        rel='ppt/slides/_rels/slide1.xml.rels';rs=E.fromstring(parts[rel]);
        E.SubElement(rs,f'{{{rs.nsmap[None]}}}Relationship',Id='grid-cache',Type='http://schemas.microsoft.com/office/2007/relationships/diagramDrawing',Target='../diagrams/drawing1.xml')
        parts[rel]=E.tostring(rs)
        parts.pop('ppt/diagrams/_rels/data1.xml.rels',None)
        cells=''
        for j,l in enumerate(labels):
            x=(j%2)*4800000;y=(j//2)*2260000
            cells+=f'<dsp:sp modelId="p{j}"><dsp:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="4440000" cy="2060000"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="BC3310"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="2600"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:rPr><a:t>{l}</a:t></a:r></a:p></dsp:txBody></dsp:sp>'
        parts['ppt/diagrams/drawing1.xml']=f'<dsp:drawing {attrs}><dsp:spTree><dsp:grpSpPr><a:xfrm><a:chOff x="0" y="0"/><a:chExt cx="9240000" cy="4320000"/></a:xfrm></dsp:grpSpPr>{cells}</dsp:spTree></dsp:drawing>'.encode()
with ZipFile(folder/'smartart-grid.pptx','w',ZIP_DEFLATED) as z:
    for k,v in parts.items():z.writestr(k,v)
