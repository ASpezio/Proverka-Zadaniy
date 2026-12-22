"""Rebuild synthetic Office 97-2003 QA inputs. Not used at runtime or in CI.
Requires python-docx, python-pptx, openpyxl, LibreOffice (with Writer/Calc/Impress).
"""
from pathlib import Path
import subprocess
import tempfile
from docx import Document
from pptx import Presentation
from openpyxl import Workbook

OUT = Path(__file__).resolve().parent
with tempfile.TemporaryDirectory() as d:
    t = Path(d)
    doc = Document()
    doc.core_properties.author = "Fixture"
    doc.core_properties.last_modified_by = "Fixture"
    doc.add_paragraph("Рассчитайте стоимость партии.")
    doc.add_paragraph("Укажите количество, цену и итог.")
    table = doc.add_table(rows=2, cols=2)
    for row, texts in zip(table.rows, [("Материал", "Партия"), ("Фанера", "Опытная")]):
        for cell, text in zip(row.cells, texts):
            cell.text = text
    # Deliberately long enough to use the DOC viewer's text-fragment navigator.
    for i in range(1, 62):
        doc.add_paragraph(f"Пункт {i:02} · сверка")
    doc.add_paragraph("Конец инструкции.")
    doc.save(t / "assignment.docx")

    wb = Workbook()
    wb.properties.creator = "Fixture"
    prices = wb.active
    prices.title = "Расчёт"
    prices.append(["Количество", "Цена", "Итого"])
    prices.append([7, 12.5, "=A2*B2"])
    wb.create_sheet("Сверка").append(["Контрольная партия"])
    wb.save(t / "calculation.xlsx")

    deck = Presentation()
    deck.core_properties.author = "Fixture"
    deck.core_properties.last_modified_by = "Fixture"
    for title, lines in [
        ("Ход вычисления", ["Сначала берём количество.", "Затем умножаем на цену."]),
        ("Вывод по партии", ["Стоимость проверена.", "Единица измерения: рубли."]),
    ]:
        slide = deck.slides.add_slide(deck.slide_layouts[1])
        slide.shapes.title.text = title
        box = slide.placeholders[1].text_frame
        box.text = lines[0]
        for line in lines[1:]:
            box.add_paragraph().text = line
    deck.save(t / "conclusion.pptx")
    for f, ext, filtr in (("assignment.docx","doc","MS Word 97"), ("calculation.xlsx","xls","MS Excel 97"),
                          ("conclusion.pptx","ppt","MS PowerPoint 97")):
        subprocess.run(["soffice", "-env:UserInstallation=" + (t / "profile").as_uri(),
                        "--headless", "--convert-to", ext + ":" + filtr,
                        "--outdir", str(OUT), str(t / f)], check=True)
        dst = OUT / (Path(f).stem + "." + ext)
        assert dst.read_bytes()[:8] == bytes.fromhex("D0CF11E0A1B11AE1")
