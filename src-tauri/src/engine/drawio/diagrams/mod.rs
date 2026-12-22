//! Read-only diagram adapters. No Office, browser XML, file or network resolution.
//! Geometry is normalized to the same inert graph as diagrams.net. Never treat a
//! missing visual style as evidence that the author did not supply it.
use super::xml::{self, El};
use crate::engine::{docx::Extracted, json::Json, zip::ZipArchive};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
mod odg;
mod svg;
mod visio;
mod xmind;
type R<T> = Result<T, String>;
const BIG: &str = "Схема превышает предел безопасного чтения";
const BAD: &str = "Не удалось прочитать структуру схемы";
const FILE: usize = 16 << 20;
const PART: usize = 4 << 20;
const TOTAL: usize = 12 << 20;
const ITEMS: usize = 4096;
const PAGES: usize = 32;
const MAXTEXT: usize = 1 << 20;
fn local(n: &str) -> &str {
    n.rsplit(':').next().unwrap_or(n)
}
fn tag(e: &El) -> &str {
    local(&e.name)
}
fn kids<'a>(e: &'a El, n: &'a str) -> impl Iterator<Item = &'a El> {
    e.kids.iter().filter(move |c| tag(c) == n)
}
fn child<'a>(e: &'a El, n: &str) -> Option<&'a El> {
    e.kids.iter().find(|c| tag(c) == n)
}
fn id(s: &str) -> R<String> {
    if s.len() > 256
        || s.chars()
            .any(|c| c.is_control() || matches!(c, '\u{e000}' | '\u{e001}'))
    {
        Err(BAD.into())
    } else {
        Ok(s.to_owned())
    }
}
fn title(s: &str) -> R<String> {
    if s.len() > 8192 {
        return Err(BIG.into());
    }
    Ok(s.replace(['\u{e000}', '\u{e001}', '\u{1e}', '\u{1f}'], " ")
        .trim()
        .to_owned())
}
fn xml_text(e: &El, out: &mut String) -> R<()> {
    let mut at = 0;
    for (c, &pos) in e.kids.iter().zip(&e.child_offsets) {
        out.push_str(&e.text[at..pos]);
        at = pos;
        match tag(c) {
            "line-break" | "br" => out.push('\n'),
            "tab" => out.push('\t'),
            "s" => out.push(' '),
            "script" | "style" | "image" | "object" | "object-ole" | "binary-data"
            | "annotation" | "notes" => (),
            _ => xml_text(c, out)?,
        }
        if out.len() > 8192 {
            return Err(BIG.into());
        }
    }
    out.push_str(&e.text[at..]);
    if out.len() > 8192 {
        return Err(BIG.into());
    }
    Ok(())
}
fn text(e: &El) -> R<String> {
    let mut s = String::new();
    xml_text(e, &mut s)?;
    title(&s)
}
fn bounded(v: f64) -> bool {
    v.is_finite() && v.abs() <= 1e7
}
fn n(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| bounded(*v))
}
fn unit(s: &str) -> Option<f64> {
    let s = s.trim();
    for (u, k) in [
        ("cm", 96. / 2.54),
        ("mm", 96. / 25.4),
        ("in", 96.),
        ("pt", 96. / 72.),
        ("pc", 16.),
        ("px", 1.),
    ] {
        if let Some(v) = s.strip_suffix(u) {
            return n(v).map(|v| v * k).filter(|v| bounded(*v));
        }
    }
    n(s)
}
fn colour(s: &str) -> String {
    let s = s.trim();
    if (s.len() == 7 || s.len() == 4)
        && s.starts_with('#')
        && s[1..].bytes().all(|c| c.is_ascii_hexdigit())
    {
        if s.len() == 4 {
            format!(
                "#{}",
                &s[1..].chars().flat_map(|x| [x, x]).collect::<String>()
            )
        } else {
            s.into()
        }
    } else {
        String::new()
    }
}
struct Pack<'a> {
    z: ZipArchive<'a>,
    left: usize,
}
impl<'a> Pack<'a> {
    fn new(bytes: &'a [u8]) -> R<Self> {
        let z = ZipArchive::open(bytes)?;
        if z.entries.len() > 2048 {
            return Err(BIG.into());
        }
        Ok(Self { z, left: TOTAL })
    }
    fn has(&self, k: &str) -> bool {
        self.z.raw(k).is_some()
    }
    fn string(&mut self, k: &str) -> R<String> {
        let size = self.z.raw(k).ok_or(BAD)?.2;
        if size > PART || size > self.left {
            return Err(BIG.into());
        }
        self.left -= size;
        String::from_utf8(self.z.read_exact(k).ok_or(BAD)?).map_err(|_| BAD.into())
    }
    fn xml(&mut self, k: &str) -> R<El> {
        xml::parse(&self.string(k)?)
    }
}
#[derive(Default)]
struct Page {
    name: String,
    nodes: Vec<Json>,
    edges: Vec<Json>,
    notes: BTreeSet<&'static str>,
    labels: BTreeMap<String, String>,
    text_size: usize,
    vector: Option<(String, f64, f64)>,
}
impl Page {
    fn new(name: &str) -> R<Self> {
        Ok(Self {
            name: title(name)?,
            ..Default::default()
        })
    }
    fn node(
        &mut self,
        id0: &str,
        label: &str,
        shape: &str,
        rect: Option<[f64; 4]>,
        fill: &str,
        stroke: &str,
    ) -> R<String> {
        if self.nodes.len() + self.edges.len() >= ITEMS {
            return Err(BIG.into());
        }
        let id0 = if id0.is_empty() {
            format!("~{}", self.nodes.len() + 1)
        } else {
            id(id0)?
        };
        let label = title(label)?;
        self.text_size += label.len() + id0.len();
        if self.text_size > MAXTEXT {
            return Err(BIG.into());
        }
        if self.labels.insert(id0.clone(), label.clone()).is_some() {
            return Err("Повторный идентификатор фигуры".into());
        }
        let rect = rect
            .filter(|v| v.iter().all(|x| bounded(*x)) && v[2] > 0. && v[3] > 0.)
            .unwrap_or_else(|| {
                self.notes.insert(
                    "Для элементов без доступных координат показано условное расположение.",
                );
                let i = self.nodes.len();
                [(i % 4) as f64 * 165., (i / 4) as f64 * 76., 146., 55.]
            });
        let [x, y, w, h] = rect;
        self.nodes.push(
            Json::obj()
                .with("id", id0.as_str())
                .with("label", label)
                .with("shape", shape)
                .with("x", x)
                .with("y", y)
                .with("w", w)
                .with("h", h)
                .with("fill", colour(fill))
                .with("stroke", colour(stroke)),
        );
        Ok(id0)
    }
    fn edge(
        &mut self,
        a: &str,
        b: &str,
        label: &str,
        arrows: (bool, bool),
        points: &[[f64; 2]],
    ) -> R<()> {
        if self.nodes.len() + self.edges.len() >= ITEMS {
            return Err(BIG.into());
        }
        let (a, b, label) = (id(a)?, id(b)?, title(label)?);
        self.text_size += a.len() + b.len() + label.len();
        if self.text_size > MAXTEXT {
            return Err(BIG.into());
        }
        self.edges.push(
            Json::obj()
                .with("source", a)
                .with("target", b)
                .with("label", label)
                .with("startArrow", arrows.0)
                .with("endArrow", arrows.1)
                .with(
                    "points",
                    Json::Arr(
                        points
                            .iter()
                            .filter(|p| p.iter().all(|v| bounded(*v)))
                            .map(|p| Json::obj().with("x", p[0]).with("y", p[1]))
                            .collect(),
                    ),
                ),
        );
        Ok(())
    }
    fn model(self) -> Json {
        let mut p = Json::obj()
            .with("name", self.name)
            .with("nodes", Json::Arr(self.nodes))
            .with("edges", Json::Arr(self.edges))
            .with(
                "warnings",
                self.notes.into_iter().map(String::from).collect::<Vec<_>>(),
            );
        if let Some((v, w, h)) = self.vector {
            p = p
                .with("vector", v)
                .with("vectorWidth", w)
                .with("vectorHeight", h)
        }
        p
    }
    fn describe(&self, out: &mut String) -> R<()> {
        writeln!(out, "Страница: {}", self.name).unwrap();
        for node in &self.nodes {
            let key = node.get("id").as_str().unwrap_or("");
            let label = node.get("label").as_str().unwrap_or("");
            let shape = node.get("shape").as_str().unwrap_or("");
            writeln!(out, "Блок {key} ({shape}): {label}").unwrap();
            if let Some(d) = node.get("details").as_str().filter(|d| !d.is_empty()) {
                writeln!(out, "  Геометрия SVG (локальные координаты): {d}").unwrap();
            }
            if out.len() > MAXTEXT {
                return Err(BIG.into());
            }
        }
        for e in &self.edges {
            let endpoint = |k: &str| {
                let key = e.get(k).as_str().unwrap_or("");
                if key.is_empty() {
                    return "точка".into();
                }
                let lab = self
                    .labels
                    .get(key)
                    .map(|l| l.chars().take(55).collect::<String>())
                    .unwrap_or_default();
                if lab.is_empty() {
                    key.to_owned()
                } else {
                    format!("{key} «{lab}»")
                }
            };
            let arrow = match (
                e.get("startArrow").bool_or(false),
                e.get("endArrow").bool_or(false),
            ) {
                (true, true) => "↔",
                (true, false) => "←",
                (false, true) => "→",
                _ => "—",
            };
            writeln!(
                out,
                "Связь {} {arrow} {}: {}",
                endpoint("source"),
                endpoint("target"),
                e.get("label").as_str().unwrap_or("")
            )
            .unwrap();
            if out.len() > MAXTEXT {
                return Err(BIG.into());
            }
        }
        for note in &self.notes {
            writeln!(out, "Ограничение просмотра: {note}").unwrap()
        }
        Ok(())
    }
}
// Enforce document-wide budgets while accumulating sheets, not after retaining
// every separately bounded page in memory. PAGES bounds the sum's iteration.
fn push_page(out: &mut Vec<Page>, page: Page) -> R<()> {
    if out.len() >= PAGES
        || out
            .iter()
            .map(|p| p.nodes.len() + p.edges.len())
            .sum::<usize>()
            + page.nodes.len()
            + page.edges.len()
            > ITEMS
        || out.iter().map(|p| p.text_size).sum::<usize>() + page.text_size > MAXTEXT
    {
        return Err(BIG.into());
    }
    out.push(page);
    Ok(())
}
fn parse(path: &str, bytes: &[u8]) -> R<(&'static str, Vec<Page>)> {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let fmt = match ext.as_str() {
        "svg" => "SVG",
        "odg" => "OpenDocument Draw",
        "vsdx" => "Visio",
        "xmind" => "XMind",
        _ => return Err(BAD.into()),
    };
    let read = || -> R<Vec<Page>> {
        if bytes.len() > FILE {
            return Err(BIG.into());
        }
        let pages = match ext.as_str() {
            "svg" => vec![svg::read(bytes)?],
            "odg" => odg::read(&mut Pack::new(bytes)?)?,
            "vsdx" => visio::read(&mut Pack::new(bytes)?)?,
            "xmind" => xmind::read(&mut Pack::new(bytes)?)?,
            _ => unreachable!(),
        };
        if pages.len() > PAGES
            || pages
                .iter()
                .map(|p| p.nodes.len() + p.edges.len())
                .sum::<usize>()
                > ITEMS
            || pages.iter().map(|p| p.text_size).sum::<usize>() > MAXTEXT
        {
            return Err(BIG.into());
        }
        if pages.is_empty()
            || pages
                .iter()
                .all(|p| p.nodes.is_empty() && p.edges.is_empty())
        {
            return Err("Нет поддерживаемых видимых элементов для просмотра и проверки".into());
        }
        Ok(pages)
    };
    Ok((fmt, read().map_err(|e| format!("{fmt}: {e}"))?))
}
pub(crate) fn external_model(path: &str, bytes: &[u8]) -> R<Json> {
    let (fmt, pages) = parse(path, bytes)?;
    Ok(Json::obj()
        .with("kind", "drawio")
        .with("format", fmt)
        .with("editable", false)
        .with(
            "pages",
            Json::Arr(pages.into_iter().map(Page::model).collect()),
        ))
}
pub(crate) fn external_extract(path: &str, bytes: &[u8]) -> R<Extracted> {
    let (fmt, pages) = parse(path, bytes)?;
    let mut marked = format!("Схема {fmt}\n");
    let mut notes = BTreeSet::new();
    for p in pages {
        p.describe(&mut marked)?;
        notes.extend(p.notes)
    }
    Ok(Extracted {
        marked,
        notes: notes.into_iter().map(String::from).collect(),
        ..Default::default()
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    const ODG: &[u8] = include_bytes!("../../../../../tools/fixtures/diagrams/sample.odg");
    const VSDX: &[u8] = include_bytes!("../../../../../tools/fixtures/diagrams/sample.vsdx");
    const SVG: &[u8] = include_bytes!("../../../../../tools/fixtures/diagrams/algorithm.svg");
    const MODERN: &[u8] = include_bytes!("../../../../../tools/fixtures/diagrams/modern.xmind");
    const CLASSIC: &[u8] = include_bytes!("../../../../../tools/fixtures/diagrams/classic.xmind");
    #[test]
    fn diagram_packages_import_and_preview_match() {
        for (path, bytes, pages, key, target) in [
            ("G.SVG", SVG, 1, "node1", "node2"),
            ("g.odg", ODG, 1, "step1", "step2"),
            ("g.vsdx", VSDX, 2, "1", "2"),
            ("g.xmind", MODERN, 1, "a", "b"),
            ("g.xmind", CLASSIC, 1, "a", "b"),
        ] {
            let m = crate::engine::docview::model(path, bytes).unwrap();
            assert_eq!(m.get("kind").as_str(), Some("drawio"));
            assert!(!m.get("editable").bool_or(true));
            assert_eq!(m.get("pages").as_arr().len(), pages);
            let p = m.get("pages").idx(0);
            assert!(p
                .get("edges")
                .as_arr()
                .iter()
                .any(|e| e.get("source").as_str() == Some(key)
                    && e.get("target").as_str() == Some(target)
                    && e.get("label").as_str() == Some("Записать")));
            let e = crate::engine::core::extract_safe(path, bytes)
                .unwrap()
                .visible();
            for s in ["Принять заявку снова", "В архив", "Записать", "Связь"]
            {
                assert!(e.contains(s), "{path}: {e}")
            }
            assert!(!e.contains('<'));
            if pages == 2 {
                assert!(e.contains("Результат принят"));
                assert_eq!(p.get("name").as_str(), Some("Ввод"));
            }
        }
    }
    #[test]
    fn diagram_format_specifics() {
        let a = external_model("a.odg", ODG).unwrap();
        let node = a.get("pages").idx(0).get("nodes").idx(0);
        assert!((node.get("x").as_f64().unwrap() - 96. / 2.54).abs() < 0.001);
        assert_eq!(node.get("fill").as_str(), Some("#57728b"));
        let b = external_model("map.xmind", MODERN).unwrap();
        assert_eq!(b, external_model("classic.xmind", CLASSIC).unwrap());
        assert!(external_model("a.odg", VSDX).is_err());
        assert!(external_model("a.vsdx", ODG).is_err());
    }
    #[test]
    fn svg_only_reemits_supported_inert_geometry() {
        let bytes=br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 30"><a href="#bookmark"><text x="0" y="15">One<tspan display="none">Hidden</tspan> Two</text></a><image href="unused.png"/><rect width="12" height="8" fill="#334455"/></svg>"##;
        let m = external_model("a.svg", bytes).unwrap();
        let p = m.get("pages").idx(0);
        let v = p.get("vector").as_str().unwrap();
        assert!(v.contains("One Two") && v.contains("#334455"));
        for s in ["Hidden", "<image", "href", "unused.png"] {
            assert!(!v.contains(s))
        }
        let ex = external_extract("a.svg", bytes).unwrap().visible();
        assert!(ex.contains("One Two") && ex.contains("width=12"));
        assert!(!ex.contains("Hidden"));
        for bad in [
            br"<!DOCTYPE svg><svg/>".as_slice(),
            b"<png/>",
            b"not an image",
        ] {
            assert!(external_model("x.svg", bad).is_err());
        }
    }
}
