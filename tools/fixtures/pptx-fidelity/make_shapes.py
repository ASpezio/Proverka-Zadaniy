"""Rebuild the synthetic DrawingML regression using only the standard library."""
from pathlib import Path
from re import sub
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

here = Path(__file__).parent
shape_id = 1

def nv(kind):
    global shape_id
    shape_id += 1
    return (f'<p:nv{kind}Pr><p:cNvPr id="{shape_id}" name="Synthetic {shape_id}"/>'
            f'<p:cNv{kind}Pr/><p:nvPr/></p:nv{kind}Pr>')

def xf(x,y,w,h,attrs="",child=""):
    return (f'<a:xfrm {attrs}><a:off x="{x*10000}" y="{y*10000}"/>'
            f'<a:ext cx="{w*10000}" cy="{h*10000}"/>{child}</a:xfrm>')

def solid(c, mod=""):
    return f'<a:solidFill><a:srgbClr val="{c}">{mod}</a:srgbClr></a:solidFill>'

def sp(x,y,w,h,geom,paint,attrs="",line='<a:ln><a:noFill/></a:ln>',style=""):
    geometry = geom if geom.startswith('<') else f'<a:prstGeom prst="{geom}"><a:avLst/></a:prstGeom>'
    return f'<p:sp>{nv("Sp")}<p:spPr>{xf(x,y,w,h,attrs)}{geometry}{paint}{line}</p:spPr>{style}</p:sp>'

def group(x,y,w,h,cw,ch,paint,items,attrs=""):
    child = f'<a:chOff x="0" y="0"/><a:chExt cx="{cw*10000}" cy="{ch*10000}"/>'
    return f'<p:grpSp>{nv("GrpSp")}<p:grpSpPr>{xf(x,y,w,h,attrs,child)}{paint}</p:grpSpPr>{items}</p:grpSp>'

def connector(x,y,w,h,geom,attrs=""):
    line=('<a:ln><a:solidFill><a:srgbClr val="003956"/></a:solidFill>'
          '<a:headEnd type="diamond" w="sm" len="sm"/><a:tailEnd type="stealth" w="lg" len="lg"/></a:ln>')
    # Explicit ends and paint override the matrix, width is still inherited.
    style='<p:style><a:lnRef idx="3"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="0"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></p:style>'
    return (f'<p:cxnSp>{nv("CxnSp")}<p:spPr>{xf(x,y,w,h,attrs)}<a:prstGeom prst="{geom}"><a:avLst/></a:prstGeom>{line}</p:spPr>{style}</p:cxnSp>')

transparent = '<a:alpha val="40000"/><a:alphaMod val="50000"/><a:alphaOff val="5000"/>'
stops = '<a:gsLst><a:gs pos="0"><a:srgbClr val="0050C8"><a:alpha val="15000"/></a:srgbClr></a:gs><a:gs pos="100000"><a:srgbClr val="0050C8"/></a:gs></a:gsLst>'
triangle='<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="l" t="t" r="r" b="b"/><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="0"/></a:lnTo><a:lnTo><a:pt x="0" y="100"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>'
items = sp(40,40,180,180,'rect',solid('F00000',transparent))
items += sp(260,40,280,180,'hexagon',f'<a:gradFill>{stops}<a:lin ang="0" scaled="0"/></a:gradFill>')
items += group(600,40,200,180,200,180,solid('009688'),
    group(20,20,160,140,80,70,'<a:grpFill/>',sp(0,0,80,70,'diamond','<a:grpFill/>'),'flipH="1"'))
items += sp(830,40,140,180,triangle,solid('7F38BB'),'flipH="1"')
items += connector(80,320,500,0,'line')
items += connector(680,270,0,245,'line')
items += connector(90,420,420,115,'bentConnector3','flipV="1"')
items += group(790,370,160,140,160,140,solid('EE9955'),
                sp(30,40,100,60,'rightArrow','<a:grpFill/>'),'rot="5400000"')
sp_tree = '<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'+items+'</p:spTree>'
slide=(f'<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:bg><p:bgPr>{solid("FFFFFF")}<a:effectLst/></p:bgPr></p:bg>{sp_tree}</p:cSld></p:sld>')
with ZipFile(here/'design.pptx') as source, ZipFile(here/'shapes.pptx','w',compression=ZIP_DEFLATED) as out:
    for name in sorted(source.namelist()):
        data=source.read(name)
        if name=='ppt/slides/slide1.xml': data=slide.encode()
        if name=='ppt/presentation.xml':
            data=sub(rb'<p:sldSz[^>]*/>',b'<p:sldSz cx="10000000" cy="6000000"/>',data)
        info=ZipInfo(name,(2020,1,1,0,0,0));info.compress_type=ZIP_DEFLATED
        out.writestr(info,data)
