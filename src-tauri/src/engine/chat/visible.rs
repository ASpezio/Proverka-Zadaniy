//! Minimal off-device projection. This is intentionally not the forensic grading extractor.
//! No ZIP entry is written out. Never walk relationships to arbitrary content or embedded files.
use super::super::{docview::cell_pos, zip::ZipArchive};
// Same strict, bounded, non-resolving XML reader used by the diagram importer.
#[path = "../drawio/xml.rs"]
mod xml;
use std::collections::{HashMap, HashSet};
use xml::El;
const BAD: &str =
    "Не удалось выделить видимую часть документа; оригинал и прежний разбор не отправлены.";
const LIMIT: &str = "Документ слишком сложен для безопасной передачи. Прикрепите текстовую выписку или используйте локальную модель.";
const PART: usize = 3 << 20;
const TOTAL: usize = 12 << 20;
const OUTPUT: usize = 120_000;
fn ext(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}
pub(super) fn sensitive_format(name: &str) -> bool {
    matches!(
        ext(name).as_str(),
        "xlsx"
            | "xlsm"
            | "xltx"
            | "xls"
            | "ods"
            | "pptx"
            | "pptm"
            | "ppsx"
            | "ppsm"
            | "potx"
            | "ppt"
            | "odp"
            | "docx"
            | "docm"
            | "dotx"
            | "dotm"
            | "doc"
            | "odt"
            | "mdb"
            | "accdb"
            | "odg"
            | "vsdx"
            | "svg"
            | "xmind"
            | "drawio"
            | "html"
            | "htm"
    )
}
struct Book<'a> {
    zip: ZipArchive<'a>,
    left: usize,
}
impl Book<'_> {
    fn xml(&mut self, path: &str) -> Result<El, String> {
        let b = self
            .zip
            .read_exact_bounded(path, PART.min(self.left))
            .ok_or(LIMIT)?;
        self.left -= b.len();
        let s = std::str::from_utf8(&b).map_err(|_| BAD)?;
        xml::parse(s).map_err(|_| BAD.into())
    }
    fn has(&self, path: &str) -> bool {
        self.zip.raw(path).is_some()
    }
}
fn children<'a>(e: &'a El, k: &'a str) -> impl Iterator<Item = &'a El> {
    e.kids.iter().filter(move |e| e.name == k)
}
fn on(v: &str) -> bool {
    !matches!(v, "" | "0" | "false" | "off")
}
fn put(out: &mut String, label: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Ok(());
    }
    if out.len() + label.len() + value.len() + 4 > OUTPUT {
        return Err(LIMIT.into());
    }
    out.push_str(label);
    out.push_str(value);
    out.push('\n');
    Ok(())
}
fn positive(v: &str) -> bool {
    v.is_empty() || v.parse::<f64>().is_ok_and(|n| n.is_finite() && n > 0.0)
}
fn relation_map(
    b: &mut Book<'_>,
    path: &str,
    kind: &str,
) -> Result<HashMap<String, String>, String> {
    let x = b.xml(path)?;
    if x.name != "Relationships" {
        return Err(BAD.into());
    }
    let mut m = HashMap::new();
    for r in children(&x, "Relationship") {
        let t = r.a("Type");
        if !t.ends_with(&format!("/{kind}")) || !matches!(r.a("TargetMode"), "" | "Internal") {
            continue;
        }
        let id = r.a("Id");
        if id.is_empty() || m.insert(id.into(), r.a("Target").into()).is_some() {
            return Err(BAD.into());
        }
    }
    Ok(m)
}
fn part_path(target: &str, dir: &str, stem: &str) -> Result<String, String> {
    let prefix = format!("{dir}/{stem}");
    let rel = target.trim_start_matches('/');
    let full = if rel.starts_with(&prefix) {
        rel.to_owned()
    } else {
        format!("{dir}/{rel}")
    };
    let n = full
        .strip_prefix(&prefix)
        .and_then(|v| v.strip_suffix(".xml"))
        .ok_or(BAD)?;
    if n.is_empty() || !n.bytes().all(|v| v.is_ascii_digit()) {
        return Err(BAD.into());
    }
    Ok(full)
}
fn scalar(e: &El) -> Option<&str> {
    e.kids.is_empty().then_some(e.text.as_str())
}
fn string_value(si: &El) -> String {
    let mut result = String::new();
    for e in &si.kids {
        if e.name == "t" {
            if let Some(v) = scalar(e) {
                result.push_str(v)
            }
        } else if e.name == "r" && e.kid("rPr").is_none() {
            if let Some(v) = e.kid("t").and_then(scalar) {
                result.push_str(v)
            }
        }
    }
    result
}
// Do not transmit stored values underneath custom concealment/display formats, colored
// fonts, inherited styles, or conditional formatting that we cannot safely interpret.
fn safe_styles(b: &mut Book<'_>) -> Result<Vec<bool>, String> {
    if !b.has("xl/styles.xml") {
        return Ok(vec![true]);
    }
    let x = b.xml("xl/styles.xml")?;
    if x.name != "styleSheet" {
        return Err(BAD.into());
    }
    let Some(xfs) = x.kid("cellXfs") else {
        return Ok(vec![true]);
    };
    let mut safe = vec![];
    let fonts: Vec<bool> = x
        .kid("fonts")
        .into_iter()
        .flat_map(|f| children(f, "font"))
        .map(|f| {
            f.kid("color").is_none_or(|c| {
                (c.a("rgb").eq_ignore_ascii_case("FF000000")
                    || c.a("theme") == "1"
                    || c.a("indexed") == "64")
                    && c.a("tint").is_empty()
            }) && f
                .kid("sz")
                .is_none_or(|s| s.a("val").parse::<f64>().is_ok_and(|v| v >= 3.0))
        })
        .collect();
    let fills: Vec<bool> = x
        .kid("fills")
        .into_iter()
        .flat_map(|f| children(f, "fill"))
        .map(|f| {
            f.kid("patternFill")
                .is_some_and(|p| matches!(p.a("patternType"), "none" | ""))
                && f.kid("gradientFill").is_none()
        })
        .collect();
    let number = |s: &str| {
        if s.is_empty() {
            0
        } else {
            s.parse::<usize>().unwrap_or(usize::MAX)
        }
    };
    for xf in children(xfs, "xf") {
        let n = number(xf.a("numFmtId"));
        let font = number(xf.a("fontId"));
        let fill = number(xf.a("fillId"));
        safe.push(
            n < 164
                && fonts
                    .get(font)
                    .copied()
                    .unwrap_or(fonts.is_empty() && font == 0)
                && fills
                    .get(fill)
                    .copied()
                    .unwrap_or(fills.is_empty() && fill == 0)
                && matches!(xf.a("xfId"), "" | "0"),
        );
    }
    Ok(safe)
}
fn workbook(b: &mut Book<'_>) -> Result<String, String> {
    let w = b.xml("xl/workbook.xml")?;
    if w.name != "workbook" {
        return Err(BAD.into());
    }
    let list = w.kid("sheets").ok_or(BAD)?;
    if list.kids.len() > 64 {
        return Err(LIMIT.into());
    }
    let rels = relation_map(b, "xl/_rels/workbook.xml.rels", "worksheet")?;
    let strings = if b.has("xl/sharedStrings.xml") {
        let x = b.xml("xl/sharedStrings.xml")?;
        if x.name != "sst" {
            return Err(BAD.into());
        }
        children(&x, "si").map(string_value).collect::<Vec<_>>()
    } else {
        vec![]
    };
    let styles = safe_styles(b)?;
    let mut out = String::new();
    let mut count = 0;
    for sh in children(list, "sheet") {
        if !matches!(sh.a("state"), "" | "visible") {
            continue;
        }
        let Some(target) = rels.get(sh.a("r:id")) else {
            continue;
        };
        let p = part_path(target, "xl", "worksheets/sheet")?;
        let ws = b.xml(&p)?;
        if ws.name != "worksheet" {
            return Err(BAD.into());
        }
        if ws.kid("conditionalFormatting").is_some()
            || ws.kid("customSheetViews").is_some()
            || ws.kid("extLst").is_some()
        {
            continue;
        }
        let fmt = ws.kid("sheetFormatPr");
        if fmt.is_some_and(|f| {
            on(f.a("zeroHeight"))
                || !positive(f.a("defaultRowHeight"))
                || !positive(f.a("defaultColWidth"))
        }) {
            continue;
        }
        // Fixed column bound; never allocate using a coordinate from the file. A merged cell can
        // keep a value that the application does not show; only its top left may leave the device.
        let mut excluded = vec![false; 16384];
        let mut writes = 0;
        for cs in children(&ws, "cols") {
            for c in children(cs, "col") {
                if on(c.a("hidden")) || !positive(c.a("width")) || !matches!(c.a("style"), "" | "0")
                {
                    let min = c.a("min").parse::<usize>().map_err(|_| BAD)?;
                    let max = c.a("max").parse::<usize>().map_err(|_| BAD)?;
                    if min == 0 || max < min || max > 16384 {
                        return Err(BAD.into());
                    }
                    writes += max - min + 1;
                    if writes > 131072 {
                        return Err(LIMIT.into());
                    }
                    excluded[min - 1..max].fill(true)
                }
            }
        }
        let mut merges = Vec::new();
        if let Some(m) = ws.kid("mergeCells") {
            for c in children(m, "mergeCell") {
                if merges.len() >= 64 {
                    return Err(LIMIT.into());
                }
                let (a, z) = c.a("ref").split_once(':').ok_or(BAD)?;
                merges.push((cell_pos(a).ok_or(BAD)?, cell_pos(z).ok_or(BAD)?));
            }
        }
        let mut named = false;
        for row in ws
            .kid("sheetData")
            .into_iter()
            .flat_map(|d| children(d, "row"))
        {
            if on(row.a("hidden")) || !positive(row.a("ht")) || !matches!(row.a("s"), "" | "0") {
                continue;
            }
            let Ok(rn) = row.a("r").parse::<usize>() else {
                continue;
            };
            for cell in children(row, "c") {
                let address = cell.a("r");
                let Some((col, r)) = cell_pos(address) else {
                    continue;
                };
                if rn != r
                    || excluded[col]
                    || merges.iter().any(|&((x, y), (x2, y2))| {
                        col >= x && col <= x2 && r >= y && r <= y2 && (col, r) != (x, y)
                    })
                {
                    continue;
                }
                let style = if cell.a("s").is_empty() {
                    0
                } else {
                    cell.a("s").parse().unwrap_or(usize::MAX)
                };
                if styles.get(style) != Some(&true) {
                    continue;
                }
                let v = cell.kid("v").and_then(scalar).unwrap_or("");
                let value = match cell.a("t") {
                    "s" => v
                        .parse::<usize>()
                        .ok()
                        .and_then(|idx| strings.get(idx))
                        .cloned()
                        .unwrap_or_default(),
                    "inlineStr" => cell.kid("is").map(string_value).unwrap_or_default(),
                    "" | "n" if v.parse::<f64>().is_ok_and(|n| n.is_finite()) => v.to_owned(),
                    "str" | "d" | "b" | "e" => v.to_owned(),
                    _ => String::new(),
                };
                if value.trim().is_empty() {
                    continue;
                }
                if !named {
                    put(&mut out, "Лист: ", sh.a("name"))?;
                    named = true
                }
                put(&mut out, &format!("{address}: "), &value)?;
                count += 1;
                if count > 10000 {
                    return Err(LIMIT.into());
                }
            }
        }
    }
    if count == 0 {
        return Err("Нет видимых ячеек, которые можно безопасно передать. Скройте лишнее в отдельной выписке.".into());
    }
    Ok(format!(
        "Видимые ячейки: сохранённые значения, без формул, примечаний и скрытых данных.\n{out}"
    ))
}
// Only text of standard slide shapes, never notes/master/hidden-slide/graph relationship
// data. Timing, shape groups and unsupported presentation structures are not flattened.
fn slides(b: &mut Book<'_>) -> Result<String, String> {
    let x = b.xml("ppt/presentation.xml")?;
    let list = x
        .kid("p:sldIdLst")
        .filter(|_| x.name == "p:presentation")
        .ok_or(BAD)?;
    if list.kids.len() > 128 {
        return Err(LIMIT.into());
    }
    let rels = relation_map(b, "ppt/_rels/presentation.xml.rels", "slide")?;
    let mut out = String::new();
    for (i, link) in children(list, "p:sldId").enumerate() {
        let target = rels.get(link.a("r:id")).ok_or(BAD)?;
        let slide = b.xml(&part_path(target, "ppt", "slides/slide")?)?;
        if slide.name != "p:sld" {
            return Err(BAD.into());
        }
        if !matches!(slide.a("show"), "" | "true" | "1") || slide.kid("p:timing").is_some() {
            continue;
        }
        let Some(tree) = slide.kid("p:cSld").and_then(|c| c.kid("p:spTree")) else {
            continue;
        };
        let mut named = false;
        for sp in children(tree, "p:sp") {
            let Some(nv) = sp.kid("p:nvSpPr").and_then(|v| v.kid("p:cNvPr")) else {
                continue;
            };
            if on(nv.a("hidden")) {
                continue;
            }
            let Some(tx) = sp.kid("p:txBody") else {
                continue;
            };
            for p in children(tx, "a:p") {
                let mut line = String::new();
                for r in children(p, "a:r") {
                    if let Some(t) = r.kid("a:t").and_then(scalar) {
                        line.push_str(t)
                    }
                }
                if !line.trim().is_empty() {
                    if !named {
                        put(&mut out, "Слайд ", &(i + 1).to_string())?;
                        named = true
                    }
                    put(&mut out, "", &line)?
                }
            }
        }
    }
    if out.is_empty() {
        return Err("Нет поддерживаемого текста на открытых слайдах. Заметки, скрытые слайды и анимированные сцены не отправляются.".into());
    }
    Ok(format!("Текст обычных фигур на открытых слайдах; без заметок, графики и анимированных сцен.\n{out}"))
}
// Document body only. Do not copy headers, drawing text, comments, tracked changes,
// fields, document properties or Office packages embedded in a Word document.
fn hidden_word(e: &El) -> bool {
    if matches!(e.name.as_str(), "w:vanish" | "w:specVanish" | "w:webHidden") {
        return true;
    }
    if e.name == "w:color" {
        let c = e.a("w:val");
        if c.len() == 6
            && u32::from_str_radix(c, 16)
                .is_ok_and(|v| [16, 8, 0].iter().all(|i| (v >> i) & 255 > 230))
        {
            return true;
        }
    }
    if matches!(e.name.as_str(), "w:sz" | "w:szCs")
        && e.a("w:val").parse::<u32>().is_ok_and(|v| v <= 4)
    {
        return true;
    }
    e.kids.iter().any(hidden_word)
}
fn doc_body(b: &mut Book<'_>) -> Result<String, String> {
    let doc = b.xml("word/document.xml")?;
    let body = doc
        .kid("w:body")
        .filter(|_| doc.name == "w:document")
        .ok_or(BAD)?;
    let mut blocked = HashSet::new();
    if b.has("word/styles.xml") {
        let styles = b.xml("word/styles.xml")?;
        if styles.kid("w:docDefaults").is_some_and(hidden_word) {
            return Err(BAD.into());
        }
        let mut parents = HashMap::new();
        for s in children(&styles, "w:style") {
            let id = s.a("w:styleId");
            if id.is_empty() {
                return Err(BAD.into());
            }
            if hidden_word(s) {
                blocked.insert(id.to_owned());
            }
            if let Some(p) = s.kid("w:basedOn") {
                parents.insert(id.to_owned(), p.a("w:val").to_owned());
            }
        }
        for (id, mut cur) in parents.iter().map(|(i, p)| (i, p)) {
            for n in 0..64 {
                if blocked.contains(cur) {
                    blocked.insert(id.clone());
                    break;
                }
                let Some(p) = parents.get(cur) else { break };
                if n == 63 {
                    return Err(BAD.into());
                }
                cur = p;
            }
        }
        for st in children(&styles, "w:style") {
            if on(st.a("w:default")) && blocked.contains(st.a("w:styleId")) {
                return Err(BAD.into());
            }
        }
    }
    fn walk(e: &El, blocked: &HashSet<String>, out: &mut String) -> Result<(), String> {
        for x in &e.kids {
            match x.name.as_str() {
                "w:p" => {
                    let prop = x.kid("w:pPr");
                    if prop.is_some_and(|p| {
                        hidden_word(p)
                            || p.kid("w:pStyle")
                                .is_some_and(|s| blocked.contains(s.a("w:val")))
                    }) {
                        continue;
                    }
                    let mut line = String::new();
                    for r in children(x, "w:r") {
                        if r.kid("w:rPr").is_some_and(|p| {
                            hidden_word(p)
                                || p.kid("w:rStyle")
                                    .is_some_and(|s| blocked.contains(s.a("w:val")))
                        }) {
                            continue;
                        }
                        for t in children(r, "w:t") {
                            if let Some(v) = scalar(t) {
                                line.push_str(v)
                            }
                        }
                    }
                    put(out, "", &line)?
                }
                "w:tbl" | "w:tr" | "w:tc" => {
                    let prop = match x.name.as_str() {
                        "w:tbl" => "w:tblPr",
                        "w:tr" => "w:trPr",
                        _ => "w:tcPr",
                    };
                    if x.kid(prop).is_some_and(|p| {
                        hidden_word(p)
                            || p.kid("w:hidden").is_some()
                            || p.kid("w:del").is_some()
                            || p.kid("w:vMerge").is_some_and(|m| m.a("w:val") != "restart")
                            || p.kid("w:tblStyle")
                                .is_some_and(|s| blocked.contains(s.a("w:val")))
                    }) {
                        continue;
                    }
                    walk(x, blocked, out)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
    // Complex fields may have hidden instructions and unrelated cached runs. Exclude
    // rather than risk interpreting a field closing marker as document text.
    fn has_field(e: &El) -> bool {
        matches!(e.name.as_str(), "w:fldChar" | "w:instrText" | "w:fldSimple")
            || e.kids.iter().any(has_field)
    }
    if has_field(body) {
        return Err("Этот Word-документ содержит поля; для внешней модели приложите видимую текстовую выписку.".into());
    }
    let mut out = String::new();
    walk(body, &blocked, &mut out)?;
    if out.trim().is_empty() {
        return Err(BAD.into());
    }
    Ok(out)
}
// The grading extractor may recursively open embedded Office files. Chat
// attachments are untrusted input and must not enter that recursive route.
pub(super) fn reject_nested_office(name: &str, bytes: &[u8]) -> Result<(), String> {
    if !matches!(
        ext(name).as_str(),
        "docx"
            | "docm"
            | "xlsx"
            | "xlsm"
            | "pptx"
            | "pptm"
            | "ppsx"
            | "dotx"
            | "dotm"
            | "xltx"
            | "potx"
            | "ppsm"
    ) {
        return Ok(());
    }
    let zip = ZipArchive::open(bytes).map_err(|_| BAD)?;
    if zip.names().iter().any(|name| {
        name.to_ascii_lowercase()
            .split('/')
            .any(|part| part == "embeddings")
    }) {
        return Err("Документ содержит встроенный Office/OLE-объект. Для безопасного разбора сохраните документ без вложенных объектов и прикрепите их отдельно.".into());
    }
    Ok(())
}
pub(super) fn project(name: &str, bytes: &[u8]) -> Result<Option<String>, String> {
    if !sensitive_format(name) {
        return Ok(None);
    }
    let ext = ext(name);
    if !matches!(
        ext.as_str(),
        "xlsx"
            | "xlsm"
            | "xltx"
            | "ppsx"
            | "ppsm"
            | "potx"
            | "pptm"
            | "pptx"
            | "docm"
            | "docx"
            | "dotx"
            | "dotm"
    ) {
        return Err(format!("Для .{ext} видимое содержимое нельзя надёжно отделить от скрытого. Используйте локальную модель или отдельную текстовую выписку."));
    }
    if bytes.len() > 20 << 20 {
        return Err(LIMIT.into());
    }
    let zip = ZipArchive::open(bytes).map_err(|_| BAD)?;
    if zip.names().len() > 2048 {
        return Err(LIMIT.into());
    }
    let mut b = Book { zip, left: TOTAL };
    let result = match ext.as_str() {
        "xlsx" | "xlsm" | "xltx" => workbook(&mut b)?,
        "ppsx" | "ppsm" | "potx" | "pptm" | "pptx" => slides(&mut b)?,
        _ => doc_body(&mut b)?,
    };
    Ok(Some(result))
}
#[cfg(test)]
mod tests {
    use super::super::super::zip::ZipWriter;
    use super::*;
    fn pack(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut z = ZipWriter::new();
        for (p, s) in parts {
            z.add_str(p, s)
        }
        z.finish()
    }
    #[test]
    fn visible_cells_only_no_hidden_markers() {
        let b = pack(&[
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="Visible" r:id="r1"/><sheet name="SECRET_sheet_name" state="veryHidden" r:id="r2"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="r1" Type="x/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="r2" Type="x/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet2.xml",
                "<worksheet><sheetData>SECRET_sheet</sheetData></worksheet>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><cols><col min="2" max="2" hidden="1"/></cols><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>SECRET_col</t></is></c><c r="C1"><f>SECRET_formula</f><v>42</v></c><c r="D1" s="1" t="str"><v>SECRET_custom_style</v></c></row><row r="2" hidden="1"><c r="A2" t="inlineStr"><is><t>SECRET_row</t></is></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>top-left</t></is></c><c r="C3" t="str"><v>SECRET_merged</v></c></row></sheetData><mergeCells><mergeCell ref="A3:C3"/></mergeCells></worksheet>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<sst><si><t>VISIBLE_VALUE</t></si><si><t>SECRET_unused</t></si></sst>"#,
            ),
            (
                "xl/styles.xml",
                r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode=";;;"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="164"/></cellXfs></styleSheet>"#,
            ),
            ("xl/comments1.xml", "SECRET_comment"),
            ("xl/charts/chart1.xml", "SECRET_chart"),
        ]);
        let s = project("table.XLSX", &b).unwrap().unwrap();
        assert!(s.contains("A1: VISIBLE_VALUE") && s.contains("C1: 42") && s.contains("top-left"));
        assert!(!s.contains("SECRET"));
    }
    #[test]
    fn only_unhidden_primary_slide_text() {
        let b = pack(&[
            (
                "ppt/presentation.xml",
                r#"<p:presentation><p:sldIdLst><p:sldId r:id="a"/><p:sldId r:id="b"/></p:sldIdLst></p:presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<Relationships><Relationship Id="a" Type="x/slide" Target="slides/slide2.xml"/><Relationship Id="b" Type="x/slide" Target="slides/slide1.xml"/></Relationships>"#,
            ),
            (
                "ppt/slides/slide2.xml",
                r#"<p:sld show="0"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr/></p:nvSpPr><p:txBody><a:p><a:r><a:t>SECRET_slide</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            ),
            (
                "ppt/slides/slide1.xml",
                r#"<p:sld><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr/></p:nvSpPr><p:txBody><a:p><a:r><a:t>VISIBLE_SLIDE</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr hidden="1"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>SECRET_shape</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            ),
            ("ppt/notesSlides/notesSlide1.xml", "SECRET_notes"),
        ]);
        let s = project("pptx", &b).unwrap().unwrap();
        assert!(s.contains("VISIBLE_SLIDE"));
        assert!(!s.contains("SECRET"));
    }
    #[test]
    fn primary_word_body_excludes_embeds_and_changes() {
        let b = pack(&[
            (
                "word/document.xml",
                r#"<w:document><w:body><w:p><w:r><w:t>VISIBLE_DOC</w:t></w:r><w:del><w:r><w:t>SECRET_deleted</w:t></w:r></w:del><w:r><w:rPr><w:vanish/></w:rPr><w:t>SECRET_hidden</w:t></w:r></w:p></w:body></w:document>"#,
            ),
            ("word/comments.xml", "SECRET_comment"),
            ("word/embeddings/file.xlsx", "SECRET_embedded"),
        ]);
        let s = project("docx", &b).unwrap().unwrap();
        assert_eq!(s.trim(), "VISIBLE_DOC");
        assert!(project("legacy.xls", &[]).is_err());
        assert!(project("markup.HTML", &[]).is_err());
        assert_eq!(project("safe.txt", b"test").unwrap(), None);
    }
    #[test]
    fn chat_attachment_rejects_embedded_office_archive_before_general_extraction() {
        let mut nested = super::super::super::zip::ZipWriter::new();
        nested.add("word/embeddings/second.docx", b"untrusted nested archive");
        let bytes = nested.finish();
        assert!(reject_nested_office("task.docx", &bytes).is_err());
        let mut plain = super::super::super::zip::ZipWriter::new();
        plain.add("word/document.xml", b"<w:document/>");
        assert!(reject_nested_office("task.docx", &plain.finish()).is_ok());
        assert!(reject_nested_office("text.txt", b"plain").is_ok());
    }
}
