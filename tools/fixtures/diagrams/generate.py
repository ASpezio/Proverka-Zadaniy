"""Rebuild the tiny synthetic ODF, OPC and two XMind generation fixtures with stdlib.
SVG is exported separately by Graphviz from algorithm.dot (dot -Tsvg algorithm.dot).
No real student names, documents, macros or external assets.
"""
import json
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_STORED, ZIP_DEFLATED
D=Path(__file__).parent
def bundle(name, entries):
 with ZipFile(D/name,"w") as z:
  for key, text in entries.items():
   entry=ZipInfo(key,(2020,1,1,0,0,0)); entry.compress_type=ZIP_STORED if key=="mimetype" else ZIP_DEFLATED
   z.writestr(entry,text.encode("utf-8"))
def xmllist(root, subtype, entries):
 return '<'+root+' xmlns="'+subtype+'">'+''.join(entries)+'</'+root+'>'
NS='urn:oasis:names:tc:opendocument:xmlns:'
mime="application/vnd.oasis.opendocument.graphics"
names={'office':'office','draw':'drawing','svg':'svg-compatible','text':'text','style':'style'}
decl=' '.join(f'xmlns:{k}="{NS}{v}:1.0"' for k,v in names.items())
odg=f"""<office:document-content {decl} office:version="1.3"><office:automatic-styles><style:style style:name="blue" style:family="graphic"><style:graphic-properties draw:fill-color="#57728b"/></style:style></office:automatic-styles><office:body><office:drawing><draw:page draw:name="Приём"><draw:rect draw:style-name="blue" xml:id="step1" svg:x="1cm" svg:y="2cm" svg:width="3cm" svg:height="1cm"><text:p>Принять <text:span>заявку</text:span> снова</text:p></draw:rect><draw:ellipse xml:id="step2" svg:x="7cm" svg:y="2cm" svg:width="3cm" svg:height="1cm"><text:p>В архив</text:p></draw:ellipse><draw:connector draw:start-shape="step1" draw:end-shape="step2" svg:x1="4cm" svg:y1="2.5cm" svg:x2="7cm" svg:y2="2.5cm"><text:p>Записать</text:p></draw:connector></draw:page></office:drawing></office:body></office:document-content>"""
bundle("sample.odg",{"mimetype":mime,"content.xml":odg,"META-INF/manifest.xml":f'<manifest:manifest xmlns:manifest="{NS}manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="{mime}"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>'})
office="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
ms="http://schemas.microsoft.com/office/visio/2012/"
opc="http://schemas.openxmlformats.org/package/2006/"
def rels(**names):
 return xmllist("Relationships",opc+"relationships",[f'<Relationship Id="{k}" Target="{v[0]}" Type="{ms}relationships/{v[1]}"/>' for k,v in names.items()])
def vroot(tag,data):
 return f'<{tag} xmlns="{ms}main" xmlns:r="{office}">{data}</{tag}>'
def shape(ID,name,pos,label):
 cells={"PinX":pos,"PinY":"2","LocPinX":0.5,"LocPinY":0.25,"Width":1,"Height":0.5}
 return f'<Shape ID="{ID}" NameU="{name}" Type="Shape">'+''.join(f'<Cell N="{k}" V="{v}"/>' for k,v in cells.items())+f'<Text>{label}</Text></Shape>'
bundle("sample.vsdx",{"[Content_Types].xml":xmllist("Types",opc+"content-types",['<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>',*[f'<Override PartName="/{part}" ContentType="application/vnd.ms-visio.{mime}+xml"/>' for part,mime in [('visio/document.xml','drawing.main'),('visio/pages/pages.xml','pages'),('visio/pages/page9.xml','page'),('visio/pages/page4.xml','page')]]]),
"_rels/.rels":rels(rId1=('visio/document.xml','document')),
"visio/document.xml":vroot('VisioDocument','<DocumentSettings/>'),
"visio/_rels/document.xml.rels":rels(rId1=('pages/pages.xml','pages')),
"visio/pages/pages.xml":vroot("Pages",'<Page ID="4" Name="Ввод"><Rel r:id="rId3"/></Page><Page ID="9" Name="Финиш"><Rel r:id="rId8"/></Page>'),
"visio/pages/_rels/pages.xml.rels":rels(rId8=('page4.xml','page'),rId3=('page9.xml','page')),
"visio/pages/page9.xml":vroot('PageContents','<Shapes>'+shape(1,'Process',2,'Принять <cp IX="0"/>заявку снова')+shape(2,'Decision',6,'В архив')+'<Shape ID="3" NameU="Connector" Type="Shape"><Cell N="EndArrow" V="4"/><Text>Записать</Text></Shape></Shapes><Connects><Connect FromSheet="3" FromCell="BeginX" ToSheet="1" ToCell="PinX"/><Connect FromSheet="3" FromCell="EndX" ToSheet="2" ToCell="PinX"/></Connects>'),
"visio/pages/page4.xml":vroot('PageContents','<Shapes>'+shape(1,'Process',3,'Результат принят')+'</Shapes>')})
modern=[{"id":"s","class":"sheet","title":"План","rootTopic":{"class":"topic","id":"a","title":"Принять заявку снова","children":{"attached":[{"class":"topic","id":"b","title":"В архив"}]}},"relationships":[{"id":"c","class":"relationship","end1Id":"a","end2Id":"b","title":"Записать"}]}]
bundle("modern.xmind",{"content.json":json.dumps(modern,ensure_ascii=False),"metadata.json":'{"dataStructureVersion":"2"}',"manifest.json":'{"file-entries":{"content.json":{},"metadata.json":{}}}'})
legacy='<xmap-content xmlns="urn:xmind:xmap:xmlns:content:2.0" version="2.0"><sheet id="s"><topic id="a"><title>Принять заявку снова</title><children><topics type="attached"><topic id="b"><title>В архив</title></topic></topics></children></topic><title>План</title><relationships><relationship id="c" end1="a" end2="b"><title>Записать</title></relationship></relationships></sheet></xmap-content>'
bundle("classic.xmind",{"content.xml":legacy,"META-INF/manifest.xml":'<manifest xmlns="urn:xmind:xmap:xmlns:manifest:1.0"><file-entry full-path="content.xml" media-type="text/xml"/></manifest>'})
