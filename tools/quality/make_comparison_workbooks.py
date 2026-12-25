"""Small synthetic pair: Excel shared formulas with cached results and optional prose."""
import sys
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape


def make(path, offset, narrative):
    ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    doc = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pkg = "http://schemas.openxmlformats.org/package/2006/relationships"
    xml = []
    for i in range(1, 45):
        n = i + offset
        f = '<f t="shared" si="0"/>' if i != 1 else '<f t="shared" si="0" ref="C1:C44">B1*2</f>'
        xml.append(f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>Учебная партия</t></is></c><c r="B{i}"><v>{n}</v></c><c r="C{i}">{f}<v>{2*n}</v></c></row>')
    if narrative:
        xml.append(f'<row r="45"><c r="A45" t="inlineStr"><is><t>{escape(narrative)}</t></is></c></row>')
    with zipfile.ZipFile(path, 'w', compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr('[Content_Types].xml', '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>')
        z.writestr('_rels/.rels', f'<Relationships xmlns="{pkg}"><Relationship Id="rId1" Type="{doc}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
        z.writestr('xl/workbook.xml', f'<workbook xmlns="{ns}" xmlns:r="{doc}"><sheets><sheet name="Расчёты" sheetId="1" r:id="rId1"/></sheets></workbook>')
        z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{pkg}"><Relationship Id="rId1" Type="{doc}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
        z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{ns}"><sheetData>{"".join(xml)}</sheetData></worksheet>')


if __name__ == '__main__':
    root = Path(sys.argv[1])
    paragraph = ("В пробной серии мы измерили время обработки каждого набора и сравнили медианы двух способов. "
                 "Первая таблица сохраняет исходные наблюдения без округления, вторая группирует значения "
                 "по периодам. В отчёте объясняется, почему крайние значения меняют среднее сильнее, "
                 "чем медиану, и как проверить результат повторным независимым расчётом.")
    for label, amount, description in [('A', 1, None), ('B', 5, None), ('C', 9, paragraph), ('D', 12, paragraph)]:
        make(root / (label + '.xlsx'), amount, description)
