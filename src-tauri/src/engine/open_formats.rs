//! OpenDocument content reader. Processes only content.xml with a bounded,
//! namespace-aware event reader; no style scripts, links or external objects are opened.
use super::{
    docx::{decode_entities, Extracted},
    json::Json,
    zip::ZipArchive,
};
use std::{collections::HashSet, fmt::Write};

const BAD: &str = "Некорректная структура OpenDocument";
const LARGE: &str = "Документ OpenDocument превышает лимит встроенного чтения";
const MAX_TEXT: usize = 4 << 20;
const SHEET_NOTE:&str="Листы и содержимое ячеек доступны для чтения. Формулы показаны вместе с сохранённым значением, без пересчёта. Скрытые строки и столбцы исключены; скрытые листы не отправляются на проверку. Стили, объединения, диаграммы и вложения не воспроизводятся.";
const SLIDE_NOTE:&str="Показан текст по слайдам, а не точная копия оформления. Фон, изображения, заметки, анимация и вложения не воспроизводятся.";
fn ns_name(uri: &str) -> &'static str {
    match uri {
        "urn:oasis:names:tc:opendocument:xmlns:office:1.0" => "office",
        "urn:oasis:names:tc:opendocument:xmlns:table:1.0" => "table",
        "urn:oasis:names:tc:opendocument:xmlns:style:1.0" => "style",
        "urn:oasis:names:tc:opendocument:xmlns:text:1.0" => "text",
        "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" => "draw",
        "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" => "presentation",
        "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" => "manifest",
        _ => "other",
    }
}
type Attrs = Vec<(String, String)>;
fn attr<'a>(a: &'a Attrs, k: &str) -> &'a str {
    a.iter()
        .find(|x| x.0 == k)
        .map(|p| p.1.as_str())
        .unwrap_or("")
}
enum Event<'a> {
    Start(&'a Attrs),
    Text(&'a str),
    End,
}
fn name(s: &str) -> (&str, &str) {
    let n = s
        .bytes()
        .take_while(|c| {
            c.is_ascii_alphanumeric() || matches!(c, b'.' | b':' | b'_' | b'-') || *c >= 128
        })
        .count();
    s.split_at(n)
}
fn canon(q: &str, ns: &[(&str, &str)], attribute: bool) -> String {
    let (p, l) = q.split_once(':').unwrap_or(("", q));
    let uri = if p.is_empty() && attribute {
        ""
    } else {
        ns.iter()
            .rev()
            .find(|(k, _)| *k == p)
            .map(|x| x.1)
            .unwrap_or("")
    };
    format!("{}:{}", ns_name(uri), l)
}
fn scan(
    xml: &str,
    mut visit: impl FnMut(&[String], Event<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let mut s = xml.trim_start_matches('\u{feff}');
    let mut scopes = Vec::new();
    let mut path = Vec::new();
    let mut ns = Vec::new();
    let mut root = false;
    let mut nodes = 0;
    while !s.is_empty() {
        if let Some(t) = s.strip_prefix("<!--") {
            s = t.split_once("-->").ok_or(BAD)?.1;
            continue;
        }
        if let Some(t) = s.strip_prefix("<?") {
            s = t.split_once("?>").ok_or(BAD)?.1;
            continue;
        }
        if let Some(t) = s.strip_prefix("<![CDATA[") {
            let (v, r) = t.split_once("]]>").ok_or(BAD)?;
            if path.is_empty() {
                return Err(BAD.into());
            }
            visit(&path, Event::Text(v))?;
            s = r;
            continue;
        }
        if s.starts_with("<!") {
            return Err("Объявления DTD в файлах OpenDocument не поддерживаются".into());
        }
        if let Some(t) = s.strip_prefix("</") {
            let (q, r) = name(t);
            let (raw, last) = scopes.pop().ok_or(BAD)?;
            if raw != q {
                return Err(BAD.into());
            }
            visit(&path, Event::End)?;
            path.pop();
            ns.truncate(last);
            s = r.trim_start().strip_prefix('>').ok_or(BAD)?;
            continue;
        }
        if let Some(t) = s.strip_prefix('<') {
            if path.is_empty() {
                if root {
                    return Err(BAD.into());
                }
                root = true
            }
            let (q, mut r) = name(t);
            if q.is_empty() || q.len() > 256 {
                return Err(BAD.into());
            }
            nodes += 1;
            if nodes > 160000 || path.len() > 96 {
                return Err(LARGE.into());
            }
            let last = ns.len();
            let mut raw_attrs = Vec::new();
            let empty;
            loop {
                r = r.trim_start();
                if let Some(t) = r.strip_prefix("/>") {
                    s = t;
                    empty = true;
                    break;
                }
                if let Some(t) = r.strip_prefix('>') {
                    s = t;
                    empty = false;
                    break;
                }
                let (k, t) = name(r);
                if k.is_empty() || k.len() > 256 || raw_attrs.len() > 128 {
                    return Err(BAD.into());
                }
                let v = t.trim_start().strip_prefix('=').ok_or(BAD)?.trim_start();
                let quote = v
                    .chars()
                    .next()
                    .filter(|q| matches!(q, '\'' | '"'))
                    .ok_or(BAD)?;
                let (v, t) = v[1..].split_once(quote).ok_or(BAD)?;
                if v.contains('<') || raw_attrs.iter().any(|&(a, _)| a == k) {
                    return Err(BAD.into());
                }
                if k == "xmlns" {
                    ns.push(("", v))
                } else if let Some(prefix) = k.strip_prefix("xmlns:") {
                    ns.push((prefix, v))
                }
                if ns.len() > 256 {
                    return Err(LARGE.into());
                }
                raw_attrs.push((k, v));
                r = t;
            }
            path.push(canon(q, &ns, false));
            scopes.push((q, last));
            let attrs = raw_attrs
                .into_iter()
                .filter(|(k, _)| !k.starts_with("xmlns"))
                .map(|(k, v)| (canon(k, &ns, true), decode_entities(v)))
                .collect();
            visit(&path, Event::Start(&attrs))?;
            if empty {
                visit(&path, Event::End)?;
                path.pop();
                scopes.pop();
                ns.truncate(last)
            }
            continue;
        }
        let n = s.find('<').unwrap_or(s.len());
        let (v, r) = s.split_at(n);
        if path.is_empty() {
            if !v.trim().is_empty() {
                return Err(BAD.into());
            }
        } else {
            visit(&path, Event::Text(&decode_entities(v)))?
        }
        s = r;
    }
    if !root || !path.is_empty() {
        return Err(BAD.into());
    }
    Ok(())
}
#[derive(Default, Clone)]
struct Cell {
    c: usize,
    repeat: usize,
    value: String,
    cached: String,
    formula: String,
}
#[derive(Default)]
struct Sheet {
    name: String,
    cells: Vec<(usize, Cell)>,
    hidden: bool,
}
#[derive(Default)]
struct Slide {
    name: String,
    paragraphs: Vec<String>,
    hidden: bool,
}
#[derive(Default)]
struct Data {
    sheets: Vec<Sheet>,
    slides: Vec<Slide>,
    images: usize,
}
fn repeats(s: &str) -> Result<usize, String> {
    if s.is_empty() {
        return Ok(1);
    }
    s.parse::<usize>()
        .ok()
        .filter(|n| (1..=1048576).contains(n))
        .ok_or_else(|| LARGE.into())
}
fn xml_entry(z: &ZipArchive<'_>, k: &str, limit: usize) -> Result<String, String> {
    let bytes=z.read_exact_bounded(k,limit).ok_or_else(||format!("Не удалось прочитать {k}: запись отсутствует, повреждена, зашифрована или слишком велика"))?;
    String::from_utf8(bytes).map_err(|_| format!("{k}: требуется XML в UTF-8"))
}
fn parse(ext: &str, b: &[u8]) -> Result<Data, String> {
    if b.len() > 64 << 20 {
        return Err(LARGE.into());
    }
    let z = ZipArchive::open(b)?;
    let want = if ext == "ods" {
        "spreadsheet"
    } else {
        "presentation"
    };
    let mime = xml_entry(&z, "mimetype", 160)?;
    if mime.trim() != format!("application/vnd.oasis.opendocument.{want}") {
        return Err(format!(
            "Содержимое не соответствует формату {}",
            ext.to_uppercase()
        ));
    }
    let manifest = xml_entry(&z, "META-INF/manifest.xml", 1 << 20)?;
    scan(&manifest, |path, ev| {
        if matches!(ev, Event::Start(_))
            && path.last().is_some_and(|x| x == "manifest:encryption-data")
        {
            Err("OpenDocument защищён паролем: сохраните незашифрованную копию".into())
        } else {
            Ok(())
        }
    })?;
    let xml = xml_entry(&z, "content.xml", 12 << 20)?;
    let mut data = Data::default();
    let mut main = false;
    let mut skip = 0;
    let mut sheet_depth = 0;
    let mut row_depth = 0;
    let mut cell_depth = 0;
    let mut slide_depth = 0;
    let mut para_depth = 0;
    let mut hidden_sheet_styles = HashSet::new();
    let mut style_name = String::new();
    let mut hidden_cols = Vec::<bool>::new();
    let mut hidden_group_row = 0;
    let mut hidden_group_col = 0;
    let mut row_hidden = false;
    let mut row = 1usize;
    let mut row_repeat = 1;
    let mut col = 1usize;
    let mut row_cells = Vec::<Cell>::new();
    let mut cell = Cell::default();
    let mut para = String::new();
    let mut total = 0usize;
    let mut total_cells = 0usize;
    scan(&xml, |path, ev| {
        let depth = path.len();
        let k = path.last().map(String::as_str).unwrap_or("");
        if depth == 1 && k != "office:document-content" {
            return Err(BAD.into());
        }
        if skip > 0 {
            if depth == skip && matches!(ev, Event::End) {
                skip = 0
            }
            return Ok(());
        }
        let in_body = depth >= 3
            && path[1] == "office:body"
            && path[2]
                == if ext == "ods" {
                    "office:spreadsheet"
                } else {
                    "office:presentation"
                };
        if !in_body {
            if depth >= 3 && path[1] == "office:automatic-styles" {
                match (k, &ev) {
                    ("style:style", Event::Start(a)) if attr(a, "style:family") == "table" => {
                        style_name = attr(a, "style:name").to_string()
                    }
                    ("style:table-properties", Event::Start(a))
                        if attr(a, "table:display") == "false" && !style_name.is_empty() =>
                    {
                        hidden_sheet_styles.insert(style_name.clone());
                    }
                    ("style:style", Event::End) => style_name.clear(),
                    _ => {}
                }
            }
            return Ok(());
        }
        main = true;
        match ev {
            Event::Start(a) => {
                if matches!(
                    k,
                    "presentation:notes"
                        | "office:annotation"
                        | "office:scripts"
                        | "office:binary-data"
                        | "text:tracked-changes"
                        | "text:deletion"
                        | "draw:object"
                        | "draw:object-ole"
                        | "draw:plugin"
                ) {
                    skip = depth;
                    return Ok(());
                }
                if k == "table:table" && ext == "ods" {
                    if sheet_depth != 0 {
                        skip = depth;
                        return Ok(());
                    }
                    if data.sheets.len() >= 128 {
                        return Err(LARGE.into());
                    }
                    sheet_depth = depth;
                    data.sheets.push(Sheet {
                        name: attr(a, "table:name").to_owned(),
                        hidden: attr(a, "table:display") == "false"
                            || hidden_sheet_styles.contains(attr(a, "table:style-name")),
                        ..Default::default()
                    });
                    row = 1;
                    hidden_cols.clear();
                } else if k == "table:table-row-group"
                    && sheet_depth > 0
                    && hidden_group_row == 0
                    && attr(a, "table:display") == "false"
                {
                    hidden_group_row = depth;
                } else if k == "table:table-column-group"
                    && sheet_depth > 0
                    && hidden_group_col == 0
                    && attr(a, "table:display") == "false"
                {
                    hidden_group_col = depth;
                } else if k == "table:table-column" && sheet_depth > 0 {
                    let n = repeats(attr(a, "table:number-columns-repeated"))?;
                    let width = hidden_cols
                        .len()
                        .checked_add(n)
                        .filter(|v| *v <= 16384)
                        .ok_or(LARGE)?;
                    hidden_cols.resize(
                        width,
                        hidden_group_col > 0
                            || matches!(attr(a, "table:visibility"), "collapse" | "filter"),
                    );
                } else if k == "table:table-row" && sheet_depth > 0 {
                    if row_depth != 0 {
                        return Err(BAD.into());
                    }
                    row_repeat = repeats(attr(a, "table:number-rows-repeated"))?;
                    row_depth = depth;
                    row_cells.clear();
                    col = 1;
                    row_hidden = hidden_group_row > 0
                        || matches!(attr(a, "table:visibility"), "collapse" | "filter");
                } else if matches!(k, "table:table-cell" | "table:covered-table-cell")
                    && row_depth > 0
                {
                    if cell_depth != 0 {
                        return Err(BAD.into());
                    }
                    let n = repeats(attr(a, "table:number-columns-repeated"))?;
                    cell = Cell {
                        c: col,
                        repeat: n,
                        cached: [
                            "office:value",
                            "office:string-value",
                            "office:date-value",
                            "office:time-value",
                            "office:boolean-value",
                        ]
                        .iter()
                        .map(|k| attr(a, k))
                        .find(|x| !x.is_empty())
                        .unwrap_or("")
                        .into(),
                        formula: attr(a, "table:formula").to_owned(),
                        ..Default::default()
                    };
                    cell_depth = depth;
                    col = col.checked_add(n).filter(|c| *c <= 16385).ok_or(LARGE)?;
                } else if k == "draw:page" && ext == "odp" {
                    if slide_depth != 0 || data.slides.len() >= 500 {
                        return Err(LARGE.into());
                    }
                    slide_depth = depth;
                    data.slides.push(Slide {
                        name: attr(a, "draw:name").into(),
                        hidden: attr(a, "presentation:visibility") == "hidden",
                        ..Default::default()
                    });
                } else if k == "draw:image"
                    && (slide_depth > 0 && !data.slides.last().is_some_and(|s| s.hidden)
                        || cell_depth > 0
                            && !row_hidden
                            && !data.sheets.last().is_some_and(|s| s.hidden))
                {
                    data.images += 1;
                }
                if matches!(k, "text:p" | "text:h") && (cell_depth > 0 || slide_depth > 0) {
                    if para_depth != 0 {
                        return Err(BAD.into());
                    }
                    para_depth = depth;
                    para.clear();
                }
                if para_depth > 0 {
                    match k {
                        "text:tab" => para.push('\t'),
                        "text:line-break" => para.push('\n'),
                        "text:s" => {
                            let n = repeats(attr(a, "text:c"))?;
                            if n > 4096 {
                                return Err(LARGE.into());
                            }
                            para.extend(std::iter::repeat_n(' ', n));
                        }
                        _ => {}
                    }
                }
            }
            Event::Text(s) => {
                if para_depth > 0 {
                    para.push_str(s);
                }
            }
            Event::End => {
                if para_depth == depth {
                    if cell_depth > 0 {
                        if !cell.value.is_empty() {
                            cell.value.push('\n')
                        }
                        cell.value.push_str(&para);
                    } else if slide_depth > 0 && !para.trim().is_empty() {
                        total += para.len();
                        let slide = data.slides.last_mut().ok_or(BAD)?;
                        if slide.paragraphs.len() > 8000 {
                            return Err(LARGE.into());
                        }
                        slide.paragraphs.push(std::mem::take(&mut para));
                    }
                    para.clear();
                    para_depth = 0;
                }
                if cell_depth == depth {
                    if !row_hidden
                        && !(cell.value.is_empty()
                            && cell.cached.is_empty()
                            && cell.formula.is_empty())
                    {
                        let bytes = cell.value.len() + cell.cached.len() + cell.formula.len() + 48;
                        let n = cell.repeat.checked_mul(row_repeat).ok_or(LARGE)?;
                        total = total
                            .checked_add(bytes.checked_mul(n).ok_or(LARGE)?)
                            .filter(|v| *v <= MAX_TEXT)
                            .ok_or(LARGE)?;
                        total_cells += n;
                        if total_cells > 40000 {
                            return Err(LARGE.into());
                        }
                        row_cells.push(std::mem::take(&mut cell));
                    }
                    cell_depth = 0;
                }
                if row_depth == depth {
                    let stop = row
                        .checked_add(row_repeat)
                        .filter(|r| *r <= 1048577)
                        .ok_or(LARGE)?;
                    if !row_cells.is_empty() {
                        let sheet = data.sheets.last_mut().ok_or(BAD)?;
                        for r in row..stop {
                            for cell in &row_cells {
                                for i in 0..cell.repeat {
                                    if hidden_cols.get(cell.c + i - 1) == Some(&true) {
                                        continue;
                                    }
                                    let mut c = cell.clone();
                                    c.c += i;
                                    c.repeat = 1;
                                    sheet.cells.push((r, c));
                                }
                            }
                        }
                    }
                    row = stop;
                    row_depth = 0;
                }
                if hidden_group_row == depth {
                    hidden_group_row = 0
                }
                if hidden_group_col == depth {
                    hidden_group_col = 0
                }
                if sheet_depth == depth {
                    sheet_depth = 0
                }
                if slide_depth == depth {
                    slide_depth = 0
                }
            }
        }
        if para.len() > 262144 || cell.value.len() > 262144 || total > MAX_TEXT {
            return Err(LARGE.into());
        }
        Ok(())
    })?;
    if !main || (data.sheets.is_empty() && data.slides.is_empty()) {
        return Err(format!(
            "В {} не обнаружены листы или слайды",
            ext.to_uppercase()
        ));
    }
    Ok(data)
}
fn addr(mut c: usize, r: usize) -> String {
    let mut v = vec![];
    while c > 0 {
        c -= 1;
        v.push(b'A' + (c % 26) as u8);
        c /= 26
    }
    v.reverse();
    format!("{}{r}", String::from_utf8(v).unwrap_or_default())
}
pub(super) fn extract(ext: &str, b: &[u8]) -> Result<Extracted, String> {
    let data = parse(ext, b)?;
    let mut marked = String::new();
    for sheet in &data.sheets {
        if sheet.hidden {
            continue;
        }
        let _ = writeln!(marked, "Лист «{}»", sheet.name);
        for (r, c) in &sheet.cells {
            let a = addr(c.c, *r);
            if c.formula.is_empty() {
                let _ = writeln!(
                    marked,
                    "{a}: {}",
                    if c.value.is_empty() {
                        &c.cached
                    } else {
                        &c.value
                    }
                );
            } else {
                let _ = writeln!(
                    marked,
                    "{a}: {}; сохранённое значение: {}",
                    c.formula,
                    if c.cached.is_empty() {
                        if c.value.is_empty() {
                            "нет"
                        } else {
                            &c.value
                        }
                    } else {
                        &c.cached
                    }
                );
            }
        }
    }
    for (i, s) in data.slides.iter().enumerate() {
        if s.hidden {
            continue;
        }
        let _ = writeln!(marked, "Слайд {}: {}", i + 1, s.name);
        for p in &s.paragraphs {
            let _ = writeln!(marked, "{p}");
        }
    }
    let marked = marked.replace([super::docx::HID_START, super::docx::HID_END], "�");
    Ok(Extracted {
        marked,
        images: data.images,
        notes: vec![if ext == "ods" { SHEET_NOTE } else { SLIDE_NOTE }.into()],
        ..Default::default()
    })
}
pub(super) fn model(ext: &str, b: &[u8]) -> Result<Json, String> {
    let data = parse(ext, b)?;
    if ext == "odp" {
        return Ok(Json::obj()
            .with("kind", "odp")
            .with("sourceLabel", "Презентация OpenDocument")
            .with("note", SLIDE_NOTE)
            .with(
                "slides",
                Json::Arr(
                    data.slides
                        .into_iter()
                        .map(|s| {
                            Json::obj()
                                .with("title", s.name)
                                .with("hidden", s.hidden)
                                .with("paragraphs", s.paragraphs)
                        })
                        .collect(),
                ),
            ));
    }
    let mut truncated = false;
    let sheets = data
        .sheets
        .into_iter()
        .map(|sh| {
            let mut nr = 1;
            let mut nc = 1;
            let mut cells = Vec::new();
            let mut clipped = false;
            for (r, c) in sh.cells {
                if r > 2000 || c.c > 128 {
                    clipped = true;
                    continue;
                }
                nr = nr.max(r);
                nc = nc.max(c.c);
                let val = if c.value.is_empty() {
                    &c.cached
                } else {
                    &c.value
                };
                cells.push((
                    addr(c.c, r),
                    Json::obj()
                        .with("v", val)
                        .with(
                            "raw",
                            if c.formula.is_empty() {
                                val
                            } else {
                                &c.formula
                            },
                        )
                        .with("f", !c.formula.is_empty()),
                ));
            }
            truncated |= clipped;
            Json::obj()
                .with("name", sh.name)
                .with("hidden", sh.hidden)
                .with("rows", nr)
                .with("cols", nc)
                .with(
                    "widths",
                    Json::Arr((0..nc).map(|_| Json::Num(104.0)).collect()),
                )
                .with("heights", Json::obj())
                .with("cells", Json::Obj(cells))
                .with("merges", Json::arr())
                .with("drawings", Json::arr())
                .with("arrays", Json::arr())
                .with("truncated", clipped)
        })
        .collect();
    let note = if truncated {
        format!("{SHEET_NOTE} В сетке показаны первые 2000 строк и 128 столбцов; извлечение текста не обрезано этими границами.")
    } else {
        SHEET_NOTE.into()
    };
    Ok(Json::obj()
        .with("kind", "xlsx")
        .with("sourceLabel", "Таблица OpenDocument (ODS)")
        .with("note", note)
        .with("styles", Json::arr())
        .with("sheets", Json::Arr(sheets)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::zip::ZipWriter;
    const SHEET: &[u8] = include_bytes!("../../../tools/fixtures/open-formats/calculation.ods");
    const DECK: &[u8] = include_bytes!("../../../tools/fixtures/open-formats/conclusion.odp");
    const RICH: &[u8] = include_bytes!("../../../tools/fixtures/open-formats/assignment.rtf");
    #[test]
    fn open_formats_real_office_files() {
        let text = extract("ods", SHEET).unwrap().visible();
        assert!(text.contains("Лист «Расчёт»"));
        assert!(text.contains("C2: of:=[.A2]*[.B2]; сохранённое значение: 87.5"));
        assert_eq!(
            model("ods", SHEET)
                .unwrap()
                .get("sheets")
                .idx(1)
                .get("cells")
                .get("A1")
                .get("v")
                .as_str(),
            Some("Контрольная партия")
        );
        let deck = model("odp", DECK).unwrap();
        assert_eq!(deck.get("slides").as_arr().len(), 2);
        let text = extract("odp", DECK).unwrap().visible();
        assert!(text.contains("Сначала берём количество."));
        assert!(text.contains("Стоимость проверена."));
        let doc = super::super::rtf::extract(RICH).unwrap().visible();
        assert!(doc.contains("Рассчитайте стоимость партии."));
        assert!(doc.contains("Конец инструкции."));
    }
    fn pack(xml: &str, manifest: &str) -> Vec<u8> {
        let mut z = ZipWriter::new();
        z.add_str("mimetype", "application/vnd.oasis.opendocument.spreadsheet");
        z.add_str("META-INF/manifest.xml", manifest);
        z.add_str("content.xml", xml);
        z.finish()
    }
    #[test]
    fn open_formats_visibility_and_delimited_cells() {
        let doc = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0"><o:automatic-styles><s:style s:name="hide" s:family="table"><s:table-properties t:display="false"/></s:style></o:automatic-styles><o:body><o:spreadsheet><t:table><t:table-column t:visibility="collapse"/><t:table-row t:visibility="filter"><t:table-cell o:value="999"/></t:table-row><t:table-row><t:table-cell o:value="888"/><t:table-cell o:value="123"/></t:table-row></t:table><t:table t:style-name="hide"><t:table-row><t:table-cell o:value="777"/></t:table-row></t:table></o:spreadsheet></o:body></o:document-content>"#;
        let x = extract("ods", &pack(doc, "<manifest/>")).unwrap().visible();
        assert!(x.contains("B2: 123"));
        for skip in ["999", "888", "777"] {
            assert!(!x.contains(skip));
        }
        let x = super::super::docview::csv_extract("work.tsv", b"key\t\tvalue\r\n1\t\t\"a\tb\"")
            .unwrap()
            .visible();
        assert!(x.contains("C1: value") && x.contains("C2: a b"));
        assert!(!x.contains("B2:"));
        assert!(super::super::docview::csv_extract("work.csv", b"n;v\n1;\"unterminated").is_err());
    }
    #[test]
    fn open_formats_refuse_invalid_protected_or_excessive() {
        let doc = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:table:1.0"><o:body><o:spreadsheet><t:table><t:table-row t:number-rows-repeated="900000"><t:table-cell o:value="5"/></t:table-row></t:table></o:spreadsheet></o:body></o:document-content>"#;
        assert!(model("ods", &pack(doc, "<manifest/>"))
            .unwrap_err()
            .contains("лимит"));
        assert!(model("ods", &pack(&doc.replace("900000", "2"), "<manifest/>")).is_ok());
        assert!(model(
            "ods",
            &pack(&doc.replace("</o:body>", "</x:fake>"), "<manifest/>")
        )
        .is_err());
        assert!(model("ods",&pack(doc,r#"<m:manifest xmlns:m="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><m:encryption-data/></m:manifest>"#)).unwrap_err().contains("паролем"));
        assert!(model("ods", DECK).is_err());
        assert!(scan("<!DOCTYPE xml><r/>", |_, _| Ok(())).is_err());
    }
}
