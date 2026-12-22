//! Offline, read-only diagrams.net import. Both the viewer and the grader use
//! the same graph; no SVG/HTML, embedded images, links or styles are executed.
mod xml;
mod diagrams;
pub(super) use diagrams::{external_extract, external_model};
use super::{docx::Extracted, json::Json, zip};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use xml::El;

const FILE_LIMIT: usize = 8 << 20;
const EXPANDED_LIMIT: usize = 12 << 20;
const CELL_LIMIT: usize = 6000;
const PAGE_LIMIT: usize = 32;
const MAX_LABEL: usize = 4096;
const MAX_ID: usize = 256;
type R<T> = Result<T, String>;

fn unbase64(s: &str) -> R<Vec<u8>> {
    let mut out = Vec::new();
    let mut q = [0u8; 4];
    let mut n = 0;
    let mut closed = false;
    for b in s.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if closed {
            return Err("Лишние данные после Base64".into());
        }
        q[n] = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => 64,
            _ => return Err("Некорректные данные Base64".into()),
        };
        n += 1;
        if n == 4 {
            if q[0] >= 64 || q[1] >= 64 || (q[2] == 64 && (q[3] != 64 || q[1] & 15 != 0)) || (q[2] < 64 && q[3] == 64 && q[2] & 3 != 0) {
                return Err("Некорректное окончание Base64".into());
            }
            out.push(q[0] << 2 | q[1] >> 4);
            if q[2] < 64 {
                out.push(q[1] << 4 | q[2] >> 2);
            }
            if q[3] < 64 {
                out.push(q[2] << 6 | q[3]);
            }
            closed = q[3] == 64;
            n = 0;
        }
    }
    if n != 0 || out.is_empty() {
        return Err("Неполные данные Base64".into());
    }
    Ok(out)
}
fn decode_page(s: &str, budget: &mut usize) -> R<El> {
    let s = s.trim();
    if s.starts_with('<') {
        return xml::parse(s);
    }
    let compressed = unbase64(s)?;
    let mut data = zip::inflate_bounded(&compressed, *budget)?;
    *budget -= data.len();
    if !data.iter().find(|b| !b.is_ascii_whitespace()).is_some_and(|b| *b == b'<') {
        let mut i = 0;
        let mut w = 0;
        while i < data.len() {
            if data[i] == b'%' {
                let hex = |b: u8| char::from(b).to_digit(16).map(|v| v as u8);
                let a = data.get(i + 1).and_then(|b| hex(*b)).ok_or("Некорректная %-последовательность")?;
                let b = data.get(i + 2).and_then(|b| hex(*b)).ok_or("Некорректная %-последовательность")?;
                data[w] = a << 4 | b;
                i += 3;
            } else {
                data[w] = data[i];
                i += 1;
            }
            w += 1;
        }
        data.truncate(w);
    }
    xml::parse(std::str::from_utf8(&data).map_err(|_| "Страница не в UTF-8")?)
}

// Plain labels only. HTML is parsed as text, never inserted into a browser.
// Treat "x < 5" as literal text, and omit non-display HTML element bodies.
fn label(s: &str, html: bool) -> R<String> {
    if s.len() > 32_768 {
        return Err("Слишком длинная подпись элемента".into());
    }
    let mut txt = String::new();
    if html {
        let mut rem = s;
        let mut skip: u32 = 0;
        while let Some((head, tail)) = rem.split_once('<') {
            if skip == 0 {
                txt.push_str(&super::docx::decode_entities(head));
            }
            let tag = tail.trim_start_matches('/');
            if !tag.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
                if skip == 0 {
                    txt.push('<');
                }
                rem = tail;
                continue;
            }
            // Angle brackets in quoted HTML attributes belong to the attribute.
            let mut quote = 0;
            let end = tail.bytes().position(|b| {
                if quote != 0 {
                    if b == quote {
                        quote = 0;
                    }
                    false
                } else if b == b'\'' || b == b'"' {
                    quote = b;
                    false
                } else {
                    b == b'>'
                }
            });
            let Some(end) = end else {
                if skip == 0 {
                    txt.push('<');
                    txt.push_str(tail);
                }
                rem = "";
                break;
            };
            let body = &tail[..end];
            let closing = body.starts_with('/');
            let name = body
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(name.as_str(), "script" | "style" | "svg" | "template" | "noscript") {
                if closing {
                    skip = skip.saturating_sub(1)
                } else if !body.ends_with('/') {
                    skip += 1;
                }
            } else if skip == 0 && matches!(name.as_str(), "br" | "div" | "p" | "li" | "tr") {
                txt.push('\n');
            }
            rem = &tail[end + 1..];
        }
        if skip == 0 {
            txt.push_str(&super::docx::decode_entities(rem));
        }
    } else {
        txt.push_str(s);
    }
    let clean: String = txt
        .chars()
        .filter(|c| !matches!(*c, super::docx::HID_START | super::docx::HID_END) && (!c.is_control() || c.is_whitespace()))
        .collect();
    if clean.len() > MAX_LABEL {
        return Err("Слишком длинная подпись элемента".into());
    }
    Ok(clean
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}
fn id(s: &str) -> R<&str> {
    if s.len() > MAX_ID
        || s.chars()
            .any(|c| c.is_control() || matches!(c, super::docx::HID_START | super::docx::HID_END))
    {
        Err("Некорректный идентификатор элемента".into())
    } else {
        Ok(s)
    }
}
fn num(el: Option<&El>, key: &str) -> R<f64> {
    let s = el.map(|v| v.a(key)).unwrap_or("");
    if s.is_empty() {
        return Ok(0.0);
    }
    s.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1_000_000.)
        .ok_or_else(|| "Недопустимая координата схемы".into())
}
type P = (f64, f64);
fn point(el: &El) -> R<P> {
    Ok((num(Some(el), "x")?, num(Some(el), "y")?))
}
fn attr<'a>(s: &'a str, key: &str) -> &'a str {
    s.split(';')
        .rev()
        .find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
        .unwrap_or("")
}
fn color(s: &str) -> String {
    if s == "none" || (s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
        s.to_owned()
    } else {
        String::new()
    }
}
fn shape(s: &str) -> (&'static str, bool) {
    let named = attr(s, "shape");
    let name = if named.is_empty() {
        s.split(';').find(|v| !v.is_empty() && !v.contains('=')).unwrap_or("")
    } else {
        named
    };
    match name {
        "ellipse" | "doubleEllipse" => ("ellipse", false),
        "rhombus" => ("diamond", false),
        "triangle" => ("triangle", false),
        "parallelogram" => ("parallelogram", false),
        "cylinder" | "cylinder3" | "datastore" => ("cylinder", false),
        "text" | "edgeLabel" => ("text", false),
        "group" | "swimlane" => ("group", false),
        "" | "rectangle" if attr(s, "rounded") == "1" => ("rounded", false),
        "" | "rectangle" => ("rect", false),
        _ => ("rect", true),
    }
}
#[derive(Default)]
struct Cell {
    id: String,
    parent: String,
    label: String,
    v: bool,
    e: bool,
    hidden: bool,
    source: String,
    target: String,
    shape: &'static str,
    fill: String,
    stroke: String,
    approx: bool,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    relative: bool,
    off: P,
    start: Option<P>,
    end: Option<P>,
    way: Vec<P>,
    start_arrow: bool,
    end_arrow: bool,
    ortho: bool,
    hide_label: bool,
}
fn cell(el: &El, wrapper: Option<&El>) -> R<Cell> {
    let a = |k| el.a(k);
    let xy = el.kid("mxGeometry");
    let s = a("style");
    let obj = wrapper.map(|v| v.a("id")).filter(|v| !v.is_empty()).unwrap_or(a("id"));
    if obj.is_empty() {
        return Err("Элемент без идентификатора".into());
    }
    let value = wrapper.map(|v| v.a("label")).filter(|v| !v.is_empty()).unwrap_or(a("value"));
    let (sh, approx) = shape(s);
    // mxGraph's own "noLabel" and fully transparent elements are not evidence.
    let html = attr(s, "html") == "1";
    if value.len() > 32_768 {
        return Err("Слишком длинная подпись элемента".into());
    }
    let css_hidden = html && value.contains('<') && {
        let compact: String = value
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        ["display:none", "visibility:hidden", "opacity:0;", "opacity:0\"", "opacity:0'"]
            .iter()
            .any(|k| compact.contains(k))
    };
    let hide_label = attr(s, "noLabel") == "1" || attr(s, "textOpacity") == "0" || css_hidden;
    let mut c = Cell {
        id: id(obj)?.to_owned(),
        parent: id(a("parent"))?.to_owned(),
        label: if hide_label { String::new() } else { label(value, html)? },
        hide_label,
        v: a("vertex") == "1",
        e: a("edge") == "1",
        hidden: a("visible") == "0" || attr(s, "opacity") == "0",
        source: id(a("source"))?.to_owned(),
        target: id(a("target"))?.to_owned(),
        shape: sh,
        approx,
        fill: color(attr(s, "fillColor")),
        stroke: color(attr(s, "strokeColor")),
        x: num(xy, "x")?,
        y: num(xy, "y")?,
        w: num(xy, "width")?.max(0.),
        h: num(xy, "height")?.max(0.),
        relative: xy.is_some_and(|g| g.a("relative") == "1"),
        ortho: matches!(attr(s, "edgeStyle"), "orthogonalEdgeStyle" | "elbowEdgeStyle") || attr(s, "orthogonal") == "1",
        start_arrow: !matches!(attr(s, "startArrow"), "" | "none"),
        end_arrow: attr(s, "endArrow") != "none",
        ..Default::default()
    };
    if let Some(g) = xy {
        for ch in &g.kids {
            if ch.name == "mxPoint" {
                match ch.a("as") {
                    "sourcePoint" => c.start = Some(point(ch)?),
                    "targetPoint" => c.end = Some(point(ch)?),
                    "offset" => c.off = point(ch)?,
                    _ => {}
                }
            }
            if ch.name == "Array" && ch.a("as") == "points" {
                for p in ch.kids.iter().filter(|p| p.name == "mxPoint") {
                    if c.way.len() >= 1024 {
                        return Err("Слишком много точек у соединения".into());
                    }
                    c.way.push(point(p)?);
                }
            }
        }
    }
    Ok(c)
}
#[derive(Default, Copy, Clone)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    hidden: bool,
    depth: usize,
}
// Parent coordinates can refer forward. A visiting marker also catches cycles.
fn frame(
    i: usize,
    cs: &[Cell],
    index: &BTreeMap<&str, usize>,
    memo: &mut [Option<Frame>],
    visiting: &mut [bool],
    depth: usize,
) -> R<Frame> {
    if let Some(f) = memo[i] {
        return Ok(f);
    }
    if depth >= 64 || visiting[i] {
        return Err("Цикл или слишком большая вложенность групп".into());
    }
    visiting[i] = true;
    let c = &cs[i];
    let parent = match index.get(c.parent.as_str()) {
        Some(p) => frame(*p, cs, index, memo, visiting, depth + 1)?,
        None => Frame::default(),
    };
    let (x, y) = if c.relative && !c.e {
        (c.x * parent.w + c.off.0, c.y * parent.h + c.off.1)
    } else {
        (c.x, c.y)
    };
    let f = Frame {
        x: parent.x + x,
        y: parent.y + y,
        w: c.w,
        h: c.h,
        hidden: c.hidden || parent.hidden,
        depth: parent.depth + 1,
    };
    if f.depth > 64 {
        return Err("Слишком большая вложенность групп".into());
    }
    if f.x.abs() > 1e8 || f.y.abs() > 1e8 {
        return Err("Координата группы вне допустимых пределов".into());
    }
    memo[i] = Some(f);
    visiting[i] = false;
    Ok(f)
}
struct Page {
    data: Json,
    text: String,
    notes: Vec<String>,
}
const SIMPLIFIED: &str =
    "Нестандартные фигуры показаны условно. Встроенные изображения и внешние ресурсы не загружались; их содержимое не распознано.";
const MISSING: &str = "Есть соединения без привязки к фигуре: концы без идентификатора обозначены координатами, если они сохранены.";
fn page(g: &El, name: String, total: &mut usize) -> R<Page> {
    if g.name != "mxGraphModel" {
        return Err("Страница не содержит mxGraphModel".into());
    }
    let root = g.kid("root").ok_or("На странице нет списка элементов root")?;
    let mut cs = Vec::new();
    let mut notes = BTreeSet::new();
    for x in &root.kids {
        let (el, wrapper) = if x.name == "mxCell" {
            (x, None)
        } else if let Some(c) = x.kid("mxCell") {
            (c, Some(x))
        } else {
            notes.insert("Часть элементов не относится к графу mxGraph и не показана.");
            continue;
        };
        *total += 1;
        if *total > CELL_LIMIT {
            return Err("Более 6000 ячеек в схеме".into());
        }
        cs.push(cell(el, wrapper)?);
    }
    let mut index = BTreeMap::new();
    for (i, c) in cs.iter().enumerate() {
        if index.insert(c.id.as_str(), i).is_some() {
            return Err("Повтор идентификатора ячейки на странице".into());
        }
    }
    let mut frames = vec![None; cs.len()];
    let mut visiting = vec![false; cs.len()];
    for i in 0..cs.len() {
        frame(i, &cs, &index, &mut frames, &mut visiting, 0)?;
    }
    let f = |i: usize| frames[i].unwrap_or_default();
    let mut edge_labels: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut text = format!("Страница: {name}\nЭлементы:\n");
    let mut any_hidden = false;
    for (i, c) in cs.iter().enumerate() {
        if c.hide_label {
            notes.insert("Скрытые подписи не использованы как содержание работы.");
        }
        if f(i).hidden {
            any_hidden = true;
            continue;
        }
        if !c.v || c.e {
            continue;
        }
        if let Some(&j) = index.get(c.parent.as_str()) {
            if cs[j].e {
                if !c.label.is_empty() {
                    edge_labels.entry(j).or_default().push(&c.label);
                }
                continue;
            }
        }
        let geom = f(i);
        if c.approx {
            notes.insert(SIMPLIFIED);
        }
        let russian = if c.approx {
            "фигура"
        } else {
            match c.shape {
                "ellipse" => "эллипс",
                "diamond" => "ромб",
                "triangle" => "треугольник",
                "parallelogram" => "параллелограмм",
                "cylinder" => "цилиндр",
                "text" => "текст",
                "group" => "контейнер",
                "rounded" => "скруглённый прямоугольник",
                _ => "прямоугольник",
            }
        };
        let _ = write!(
            text,
            "#{} ({russian}; x={}, y={}, ширина={}, высота={})",
            i + 1,
            geom.x,
            geom.y,
            geom.w,
            geom.h
        );
        if let Some(&p) = index.get(c.parent.as_str()) {
            if cs[p].v {
                let _ = write!(text, " внутри #{}", p + 1);
            }
        }
        if !c.label.is_empty() {
            let _ = write!(text, ": {}", c.label);
        }
        text.push('\n');
        nodes.push(
            Json::obj()
                .with("id", &c.id)
                .with("label", &c.label)
                .with("shape", c.shape)
                .with("x", geom.x)
                .with("y", geom.y)
                .with("w", geom.w)
                .with("h", geom.h)
                .with("fill", &c.fill)
                .with("stroke", &c.stroke),
        );
    }
    text.push_str("Связи:\n");
    for (i, c) in cs.iter().enumerate() {
        if !c.e || f(i).hidden {
            continue;
        }
        let si = index.get(c.source.as_str()).copied();
        let ti = index.get(c.target.as_str()).copied();
        if si.is_some_and(|j| f(j).hidden) || ti.is_some_and(|j| f(j).hidden) {
            continue;
        }
        let si = si.filter(|&j| cs[j].v && !cs[j].e);
        let ti = ti.filter(|&j| cs[j].v && !cs[j].e);
        let org = index.get(c.parent.as_str()).map(|&j| f(j)).unwrap_or_default();
        let loc = |(x, y): P| (x + org.x, y + org.y);
        let mut points = Vec::new();
        if si.is_none() {
            points.extend(c.start.map(loc));
        }
        points.extend(c.way.iter().copied().map(loc));
        if ti.is_none() {
            points.extend(c.end.map(loc));
        }
        let endpoint = |idx: Option<usize>, p: Option<P>| {
            if let Some(j) = idx {
                let short: String = cs[j].label.chars().take(48).collect();
                if short.is_empty() {
                    format!("#{}", j + 1)
                } else {
                    format!("#{} «{}»", j + 1, short)
                }
            } else if let Some((x, y)) = p.map(loc) {
                format!("точка ({x}, {y})")
            } else {
                "не указан".to_owned()
            }
        };
        let mut labels = Vec::new();
        if !c.label.is_empty() {
            labels.push(c.label.as_str());
        }
        if let Some(v) = edge_labels.get(&i) {
            labels.extend(v.iter().copied());
        }
        let elabel = labels.join(" / ");
        if si.is_none() || ti.is_none() {
            notes.insert(MISSING);
        }
        let arrow = match (c.start_arrow, c.end_arrow) {
            (true, true) => "↔",
            (true, false) => "←",
            (false, true) => "→",
            (false, false) => "—",
        };
        let _ = write!(text, "{} {arrow} {}", endpoint(si, c.start), endpoint(ti, c.end));
        if !elabel.is_empty() {
            let _ = write!(text, ": {elabel}");
        }
        text.push('\n');
        edges.push(
            Json::obj()
                .with("id", &c.id)
                .with("source", si.map(|j| cs[j].id.as_str()).unwrap_or(""))
                .with("target", ti.map(|j| cs[j].id.as_str()).unwrap_or(""))
                .with("label", elabel)
                .with(
                    "points",
                    Json::Arr(points.into_iter().map(|(x, y)| Json::obj().with("x", x).with("y", y)).collect()),
                )
                .with("orthogonal", c.ortho)
                .with("startArrow", c.start_arrow)
                .with("endArrow", c.end_arrow),
        );
    }
    if any_hidden {
        notes.insert("Скрытые слои и элементы не включены в просмотр и описание.");
    }
    if nodes.is_empty() && edges.is_empty() {
        notes.insert("На странице нет видимых фигур и связей.");
    }
    let notes = notes.into_iter().map(str::to_owned).collect::<Vec<_>>();
    let data = Json::obj()
        .with("name", name)
        .with("nodes", nodes)
        .with("edges", edges)
        .with("warnings", notes.clone());
    Ok(Page { data, text, notes })
}
fn parse(bytes: &[u8]) -> R<Vec<Page>> {
    if bytes.len() > FILE_LIMIT {
        return Err("Файл больше 8 МиБ".into());
    }
    let outer = xml::parse(std::str::from_utf8(bytes).map_err(|_| "Ожидался файл Draw.io в UTF-8")?)?;
    let mut total = 0;
    let mut pages = Vec::new();
    let mut budget = EXPANDED_LIMIT;
    match outer.name.as_str() {
        "mxGraphModel" => pages.push(page(&outer, "Страница 1".into(), &mut total)?),
        "mxfile" => {
            for d in outer.kids.iter().filter(|v| v.name == "diagram") {
                if pages.len() >= PAGE_LIMIT {
                    return Err("Более 32 страниц в схеме".into());
                }
                let name = label(d.a("name"), false)?;
                let name = if name.is_empty() {
                    format!("Страница {}", pages.len() + 1)
                } else {
                    name
                };
                let decoded;
                let g = if d.kids.len() == 1 && d.text.trim().is_empty() {
                    &d.kids[0]
                } else if d.kids.is_empty() {
                    decoded = decode_page(&d.text, &mut budget)?;
                    &decoded
                } else {
                    return Err("Неоднозначное содержимое страницы".into());
                };
                pages.push(page(g, name, &mut total)?);
            }
            if pages.is_empty() {
                return Err("В документе нет страниц diagram".into());
            }
        }
        _ => return Err("Ожидался документ mxfile или mxGraphModel".into()),
    }
    Ok(pages)
}
pub(super) fn model(bytes: &[u8]) -> R<Json> {
    Ok(Json::obj().with("kind", "drawio").with("editable", false).with(
        "pages",
        Json::Arr(
            parse(bytes)
                .map_err(|e| format!("Draw.io: {e}"))?
                .into_iter()
                .map(|p| p.data)
                .collect(),
        ),
    ))
}
pub(super) fn extract(bytes: &[u8]) -> R<Extracted> {
    let pages = parse(bytes).map_err(|e| format!("Draw.io: {e}"))?;
    let mut marked = String::new();
    let mut notes = BTreeSet::new();
    for p in pages {
        if !marked.is_empty() {
            marked.push('\n');
        }
        marked.push_str(&p.text);
        for n in p.notes {
            let _ = writeln!(marked, "Примечание к чтению: {n}");
            notes.insert(n);
        }
    }
    Ok(Extracted {
        marked,
        notes: notes.into_iter().collect(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const RAW: &str = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
      <object id="a" label="Ввод &amp; вывод"><mxCell vertex="1" parent="1" style="rounded=1;html=1"><mxGeometry x="10" y="12" width="100" height="40"/></mxCell></object>
      <mxCell id="g" value="Группа" style="group" vertex="1" parent="1"><mxGeometry x="80" y="120" width="200" height="100"/></mxCell>
      <mxCell id="b" value="&lt;b&gt;Да&lt;/b&gt;&lt;br&gt;или нет?" style="rhombus;html=1" vertex="1" parent="g"><mxGeometry x="4" y="6" width="50" height="40"/></mxCell>
      <mxCell id="e" edge="1" source="a" target="b" value="сверка" parent="1" style="edgeStyle=orthogonalEdgeStyle;endArrow=classic"><mxGeometry relative="1"><Array as="points"><mxPoint x="30" y="82"/></Array></mxGeometry></mxCell>
      <mxCell id="s" parent="e" style="edgeLabel" value="при условии" vertex="1"><mxGeometry relative="1"/></mxCell>
    </root></mxGraphModel>"#;
    #[test]
    fn drawio_api_and_intake_share_one_graph() {
        let view = super::super::docview::model("алгоритм.DRAWIO", RAW.as_bytes()).unwrap();
        assert_eq!(view.get("kind").as_str(), Some("drawio"));
        assert!(!view.get("editable").bool_or(true));
        let p = view.get("pages").idx(0);
        assert_eq!(p.get("nodes").as_arr().len(), 3);
        let b = p.get("nodes").idx(2);
        assert_eq!(b.get("x").f64_or(0.), 84.);
        assert_eq!(b.get("y").f64_or(0.), 126.);
        assert_eq!(b.get("shape").as_str(), Some("diamond"));
        assert_eq!(b.get("label").as_str(), Some("Да\nили нет?"));
        let e = p.get("edges").idx(0);
        assert_eq!(e.get("source").as_str(), Some("a"));
        assert_eq!(e.get("target").as_str(), Some("b"));
        assert_eq!(e.get("label").as_str(), Some("сверка / при условии"));
        assert!(e.get("orthogonal").bool_or(false));
        assert_eq!(e.get("points").as_arr().len(), 1);
        assert!(e.get("endArrow").bool_or(false));
        let ev = super::super::core::extract_safe("алгоритм.DRAWIO", RAW.as_bytes())
            .unwrap()
            .visible();
        for v in ["Ввод & вывод", "или нет?", "сверка / при условии", "→", "ромб", "внутри"] {
            assert!(ev.contains(v), "{v}");
        }
        assert!(!ev.contains("mxCell") && !ev.contains("<b>"));
        assert!(super::super::core::SUPPORTED.contains(&"drawio"));
        assert!(super::super::docview::save("sample.drawio", RAW.as_bytes(), &Json::arr()).is_err());
    }
    #[test]
    fn drawio_compressed_and_uncompressed_pages() {
        // Standard diagrams.net: encodeURIComponent → raw DEFLATE → Base64.
        // Generated with Python zlib's compressor, not the application's codec.
        let compressed="jVDbCsMgDP2avHuh0D2uuvVpHyEYpqCziOvc389Wx1rGYJCEk5xcDgEufB6jmswlaHTAT8BFDCFV5LNA54ARq4FLYIwUB3b+wdKVJZOKeEv/DMzfA23HjDFh3peUu2OtgCRwpCAp9HzBg9jEcrLYUGIHrFu62/ERg8cUn4V5WJ1M3XWoEolBezVNBO+3sgtoyt/p50Mrt3vgCw==";
        let s = format!("<mxfile><diagram name='Процесс'>{compressed}</diagram><diagram name='Второй'>{RAW}</diagram></mxfile>");
        let m = model(s.as_bytes()).unwrap();
        let pages = m.get("pages");
        assert_eq!(pages.as_arr().len(), 2);
        assert_eq!(pages.idx(0).get("name").as_str(), Some("Процесс"));
        assert_eq!(pages.idx(0).get("nodes").idx(0).get("label").as_str(), Some("Сумма + 5%"));
        let ev = extract(s.as_bytes()).unwrap().visible();
        assert!(ev.contains("Сумма + 5%") && ev.contains("Второй") && !ev.contains(compressed));
    }
    #[test]
    fn drawio_hidden_layers_and_non_display_labels_are_not_evidence() {
        let s = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0" visible="0"/><mxCell id="a" parent="1" vertex="1" value="скрытый слой"/><mxCell id="b" vertex="1" value="прозрачная подпись" style="textOpacity=0"/><mxCell id="c" vertex="1" value="x &lt; 5 &#xE000;или нет&#xE001;"/><mxCell id="d" vertex="1" value="&lt;span&gt;видимое&lt;/span&gt;&lt;style&gt;лишнее&lt;/style&gt;" style="html=1"/></root></mxGraphModel>"#;
        let ev = extract(s.as_bytes()).unwrap();
        let v = ev.visible();
        for v_ in ["видимое", "x < 5", "или нет"] {
            assert!(v.contains(v_));
        }
        for v_ in ["скрытый слой", "прозрачная подпись", "лишнее"] {
            assert!(!v.contains(v_));
        }
        assert!(ev.hidden().is_empty());
    }
    #[test]
    fn drawio_rejects_bad_files_for_view_and_grading() {
        for bad in [
            "<!DOCTYPE mxfile><mxfile/>",
            "<mxfile><diagram>bad</diagram></mxfile>",
            "<mxGraphModel><root></mxGraphModel>",
            "<mxGraphModel><root><mxCell id='a' parent='a'/></root></mxGraphModel>",
            "<mxGraphModel><root><mxCell id='x'/><mxCell id='x'/></root></mxGraphModel>",
        ] {
            assert!(model(bad.as_bytes()).is_err());
            assert!(super::super::core::extract_safe("bad.drawio", bad.as_bytes()).is_err());
            let fallback = super::super::docx::extract("bad.drawio", bad.as_bytes());
            assert!(fallback.marked.is_empty());
            assert!(!fallback.notes.is_empty());
        }
    }
    #[test]
    fn drawio_free_ends_and_relative_port_positions() {
        let s = r#"<mxGraphModel><root><mxCell id="g" style="group" vertex="1"><mxGeometry x="100" y="200" width="40" height="70"/></mxCell><mxCell id="p" parent="g" vertex="1"><mxGeometry relative="1" x="0.5" y="1" width="10" height="10"><mxPoint as="offset" x="-5" y="-5"/></mxGeometry></mxCell><mxCell id="e" parent="g" edge="1" style="endArrow=none"><mxGeometry><mxPoint as="sourcePoint" x="-1" y="-3"/><mxPoint as="targetPoint" x="15" y="40"/></mxGeometry></mxCell></root></mxGraphModel>"#;
        let p = &model(s.as_bytes()).unwrap().get("pages").idx(0).clone();
        let n = p.get("nodes").idx(1);
        assert_eq!(n.get("x").f64_or(0.), 115.);
        assert_eq!(n.get("y").f64_or(0.), 265.);
        let e = p.get("edges").idx(0);
        assert!(!e.get("endArrow").bool_or(true));
        assert_eq!(e.get("points").idx(0).get("x").f64_or(0.), 99.);
        assert_eq!(e.get("points").idx(1).get("y").f64_or(0.), 240.);
    }
    #[test]
    fn drawio_limits_and_normal_xml_punctuation() {
        assert!(model(&vec![b' '; FILE_LIMIT + 1]).is_err());
        let many = format!("<mxfile>{}</mxfile>", format!("<diagram>{RAW}</diagram>").repeat(PAGE_LIMIT + 1));
        assert!(model(many.as_bytes()).is_err());
        let small = b"ordinary test content";
        let comp = zip::deflate(small);
        assert!(zip::inflate_bounded(&comp, 5).is_err());
        assert!(zip::inflate(&comp, small.len() + 1).is_err());
        assert_eq!(zip::inflate_bounded(&comp, small.len() + 1).unwrap(), small);
        let s = r#"<?xml version='1.0'?><mxGraphModel><!-- normal --><root><mxCell id='a' vertex='1' value='3 > 2 &amp; 1'/></root></mxGraphModel>"#;
        assert!(extract(s.as_bytes()).unwrap().visible().contains("3 > 2 & 1"));
    }
}
