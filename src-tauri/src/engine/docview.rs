//! Просмотр и правка документов прямо в приложении: Word (docx), Excel (xlsx),
//! PowerPoint (pptx). Документ превращается в модель для интерфейса (абзацы с
//! оформлением, таблицы, картинки; листы с ячейками; слайды с фигурами), а правки
//! вписываются обратно в исходный XML точечно: меняются только исправленные абзацы
//! и ячейки, всё остальное (стили, колонтитулы, скрытый текст, макросы) остаётся
//! байт в байт.

use super::docx::{decode_entities, xml_iter, Tag, Tok};
use super::json::Json;
use super::office::{ln, rels, resolve};
use super::zip::{ZipArchive, ZipWriter};
use std::collections::HashMap;

// ------------------------------------------------------------------ мини-DOM с позициями

#[derive(Clone, Debug)]
pub struct El {
    pub name: String,
    pub attrs: String,
    /// байтовые границы элемента в исходном XML: от «<» до «>» закрывающего тега
    pub start: usize,
    pub end: usize,
    /// конец открывающего тега (позиция после «>»)
    pub open_end: usize,
    pub self_closing: bool,
    pub kids: Vec<Node>,
}

#[derive(Clone, Debug)]
pub enum Node {
    El(El),
    Text(String),
}

const MAX_XML_DEPTH: usize = 128;
const MAX_XML_NODES: usize = 1_000_000;

fn root(xml: &str) -> El {
    El { name: String::new(), attrs: String::new(), start: 0, end: xml.len(), open_end: 0, self_closing: false, kids: vec![] }
}

fn tree(xml: &str) -> El {
    checked_tree(xml).unwrap_or_else(|_| root(xml))
}

pub(super) fn checked_tree(xml: &str) -> Result<El, String> {
    let base = xml.as_ptr() as usize;
    let mut stack = vec![root(xml)];
    let mut ppt_ns = ppt_namespaces::Scopes::default();
    for (count, tok) in xml_iter(xml).enumerate() {
        if count == MAX_XML_NODES {
            return Err("XML: превышен лимит элементов".into());
        }
        match tok {
            Tok::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.kids.push(Node::Text(decode_entities(t)));
                }
            }
            Tok::Tag(t) => {
                ppt_ns.tag(&t);
                let name_off = t.name.as_ptr() as usize - base;
                let raw_end = t.raw.as_ptr() as usize - base + t.raw.len();
                let gt = xml[raw_end..].find('>').map(|x| raw_end + x + 1).unwrap_or(xml.len());
                if t.closing {
                    if stack.iter().skip(1).any(|e| e.name == t.name) {
                        loop {
                            let mut e = stack.pop().unwrap();
                            e.end = gt;
                            let done = e.name == t.name;
                            stack.last_mut().unwrap().kids.push(Node::El(e));
                            if done {
                                break;
                            }
                        }
                    }
                } else {
                    if stack.len() > MAX_XML_DEPTH {
                        return Err("XML: превышена допустимая глубина вложенности".into());
                    }
                    let attrs = if ln(t.name) == "relIds" {
                        // Нормализованный служебный атрибут первым — атрибут из
                        // постороннего namespace и строка входа его не подменят.
                        format!(" _pvResolvedDm=\"{}\" {}",esc(&ppt_ns.data_id(&t).unwrap_or_default()),t.raw)
                    } else if matches!(ln(t.name),"dataModelExt"|"drawing") {
                        format!(" _pvDiagramDrawing=\"{}\" {}",ppt_ns.is_diagram_drawing(&t),t.raw)
                    } else if ln(t.name) == "sldId" {
                        format!(" _pvSlideId=\"{}\" {}",esc(&ppt_ns.rel_attr(&t,"id").unwrap_or_default()),t.raw)
                    } else { t.raw.to_string() };
                    let e = El { name: t.name.to_string(), attrs, start: name_off - 1, end: gt, open_end: gt, self_closing: t.self_closing, kids: vec![] };
                    if t.self_closing {
                        stack.last_mut().unwrap().kids.push(Node::El(e));
                    } else {
                        stack.push(e);
                    }
                }
            }
        }
    }
    while stack.len() > 1 {
        let mut e = stack.pop().unwrap();
        e.end = xml.len();
        stack.last_mut().unwrap().kids.push(Node::El(e));
    }
    Ok(stack.pop().unwrap())
}

impl El {
    pub fn local(&self) -> &str {
        ln(&self.name)
    }
    pub fn attr(&self, key: &str) -> Option<String> {
        Tag { name: "", raw: &self.attrs, closing: false, self_closing: false }.attr(key)
    }
    pub fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| if let Node::El(e) = k { Some(e) } else { None })
    }
    pub fn kid(&self, local: &str) -> Option<&El> {
        self.els().find(|e| e.local() == local)
    }
    pub fn kids_named<'a>(&'a self, local: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.els().filter(move |e| e.local() == local)
    }
    pub fn path(&self, locals: &[&str]) -> Option<&El> {
        let mut cur = self;
        for l in locals {
            cur = cur.kid(l)?;
        }
        Some(cur)
    }
    pub fn deep(&self, local: &str) -> Option<&El> {
        for e in self.els() {
            if e.local() == local {
                return Some(e);
            }
            if let Some(x) = e.deep(local) {
                return Some(x);
            }
        }
        None
    }
    pub fn all<'a>(&'a self, local: &str, out: &mut Vec<&'a El>) {
        for e in self.els() {
            if e.local() == local {
                out.push(e);
            }
            e.all(local, out);
        }
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        for k in &self.kids {
            match k {
                Node::Text(t) => s.push_str(t),
                Node::El(e) => s.push_str(&e.text()),
            }
        }
        s
    }
    /// «w:val» с учётом «нет атрибута — включено» (w:b, w:i).
    fn on(&self) -> bool {
        match self.attr("w:val") {
            Some(v) => !matches!(v.as_str(), "0" | "false" | "off" | "none"),
            None => true,
        }
    }
    fn num(&self, key: &str) -> f64 {
        self.attr(key).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0)
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn whiteish(hex: &str) -> bool {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    p(0) >= 0xF0 && p(2) >= 0xF0 && p(4) >= 0xF0
}

// Расширение в архиве Office иногда не совпадает с форматом рисунка.
// Не передаём WebView путь, содержимое SVG или произвольный тип данных.
fn raster_mime(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'B', b'M', ..] => Some("image/bmp"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ if bytes.get(4..8)==Some(b"ftyp") && super::raster_import::avif_dimensions(bytes).is_ok() => Some("image/avif"),
        _ => None,
    }
}

pub(super) fn raster_url(bytes: &[u8]) -> Result<String, String> {
    let mime = raster_mime(bytes).ok_or("Не удалось определить формат изображения")?;
    Ok(format!("data:{mime};base64,{}", super::api::b64(bytes)))
}

fn img_mime(path: &str) -> Option<&'static str> {
    let l = path.to_lowercase();
    if l.ends_with(".png") {
        Some("image/png")
    } else if l.ends_with(".jpg") || l.ends_with(".jpeg") {
        Some("image/jpeg")
    } else if l.ends_with(".gif") {
        Some("image/gif")
    } else if l.ends_with(".bmp") {
        Some("image/bmp")
    } else if l.ends_with(".webp") {
        Some("image/webp")
    } else if l.ends_with(".svg") {
        Some("image/svg+xml")
    } else {
        None
    }
}

/// Картинки: data URL (не больше ~30 МБ на документ), иначе пусто — интерфейс рисует заглушку.
struct Media<'a> {
    zip: &'a ZipArchive<'a>,
    budget: usize,
    cache: HashMap<String, String>,
}

impl<'a> Media<'a> {
    fn url(&mut self, path: &str) -> String {
        if let Some(u) = self.cache.get(path) {
            return u.clone();
        }
        let u = match (img_mime(path), self.zip.read(path)) {
            (Some(m), Some(b)) if b.len() <= self.budget => {
                self.budget -= b.len();
                format!("data:{};base64,{}", raster_mime(&b).unwrap_or(m), super::api::b64(&b))
            }
            _ => String::new(),
        };
        self.cache.insert(path.to_string(), u.clone());
        u
    }
}

/// Абзацы в порядке документа: элементы `local`, не вложенные в такой же
/// (надписи внутри абзаца Word — часть своего абзаца). Плюс: единственный ли он в своём контейнере.
fn para_list<'a>(root: &'a El, local: &str, container: &str, out: &mut Vec<(&'a El, bool)>) {
    for e in root.els() {
        if e.local() == local {
            let alone = root.local() == container && root.kids_named(local).count() == 1;
            out.push((e, alone));
        } else {
            para_list(e, local, container, out);
        }
    }
}

/// Замены участков строки (не пересекаются), с конца к началу.
fn splice(src: &str, mut parts: Vec<(usize, usize, String)>) -> String {
    parts.sort_by(|a, b| b.0.cmp(&a.0));
    let mut s = src.to_string();
    for (a, b, r) in parts {
        s.replace_range(a..b, &r);
    }
    s
}

/// Новый архив: те же части в том же порядке, изменённые — заменены, `drop` — убраны.
pub(super) fn repack(zip: &ZipArchive, changed: &HashMap<String, Vec<u8>>, drop: &[String]) -> Vec<u8> {
    let mut w = ZipWriter::new();
    for name in zip.names() {
        if drop.iter().any(|d| d == name) {
            continue;
        }
        match changed.get(name) {
            Some(b) => w.add_deflate(name, b),
            None => match zip.raw(name) {
                // без изменений — сжатые данные как есть (картинки, стили)
                Some((m, crc, us, raw)) if m == 0 || m == 8 => w.add_raw(name, m, crc, us, raw),
                _ => {
                    if let Some(b) = zip.read(name) {
                        w.add_deflate(name, &b);
                    }
                }
            },
        }
    }
    w.finish()
}

// ------------------------------------------------------------------ Word

/// Порядок дочерних элементов w:rPr по схеме — Word строг к нему.
const RPR_ORDER: &[&str] = &[
    "rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike", "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden", "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd", "fitText", "vertAlign", "rtl", "cs", "em", "lang", "eastAsianLayout", "specVanish", "oMath",
];

struct DocxCtx<'a> {
    rels: HashMap<String, String>,
    styles: HashMap<String, (String, bool)>,
    style_num: HashMap<String, (String, String)>,
    nums: HashMap<(String, String), (String, String, u32)>,
    counters: HashMap<(String, String), u32>,
    pi: HashMap<usize, usize>,
    media: Media<'a>,
    /// цвета темы документа (accent1, dk1…) для фигур
    theme: HashMap<String, String>,
}

fn heading_of(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n == "title" || n == "название" || n == "заголовок" {
        return "title";
    }
    for (k, v) in [("1", "h1"), ("2", "h2"), ("3", "h3"), ("4", "h4")] {
        if n == format!("heading {}", k) || n == format!("заголовок {}", k) {
            return v;
        }
    }
    if n == "subtitle" || n == "подзаголовок" {
        return "sub";
    }
    ""
}

/// Свойства прогона: (b, i, u, strike, color, sz pt, highlight, hidden, vertAlign).
fn rpr_json(rpr: Option<&El>, ctx: &DocxCtx) -> Json {
    let mut j = Json::obj();
    let Some(r) = rpr else { return j };
    let mut hidden = false;
    for e in r.els() {
        match e.local() {
            "b" if e.on() => j.set("b", true),
            "i" if e.on() => j.set("i", true),
            "u" if e.on() => j.set("u", true),
            "strike" | "dstrike" if e.on() => j.set("s", true),
            "vanish" if e.on() => hidden = true,
            "color" => {
                let c = e.attr("w:val").unwrap_or_default();
                if c.len() == 6 && c != "auto" {
                    if whiteish(&c) {
                        hidden = true;
                    }
                    j.set("color", format!("#{}", c));
                }
            }
            "sz" => {
                let pt = e.num("w:val") / 2.0;
                if pt > 0.0 {
                    if pt <= 2.0 {
                        hidden = true;
                    }
                    j.set("sz", pt);
                }
            }
            "highlight" => j.set("hl", e.attr("w:val").unwrap_or_default()),
            "shd" => {
                if let Some(f) = e.attr("w:fill").filter(|f| f.len() == 6 && f != "auto") {
                    j.set("bg", format!("#{}", f));
                }
            }
            "vertAlign" => j.set("va", e.attr("w:val").unwrap_or_default()),
            "rStyle" => {
                if let Some((_, h)) = ctx.styles.get(&e.attr("w:val").unwrap_or_default()) {
                    if *h {
                        hidden = true;
                    }
                }
            }
            _ => {}
        }
    }
    if hidden {
        j.set("hidden", true);
    }
    j
}

fn docx_image(ctx: &mut DocxCtx, d: &El) -> Option<Json> {
    let mut id = d.deep("blip").and_then(|b| b.attr("r:embed").or_else(|| b.attr("r:link")));
    if id.is_none() {
        id = d.deep("imagedata").and_then(|b| b.attr("r:id"));
    }
    let target = ctx.rels.get(&id?)?.clone();
    let path = resolve("word", &target);
    let (mut w, mut h) = (0.0, 0.0);
    if let Some(ext) = d.deep("extent") {
        w = ext.num("cx") / 9525.0;
        h = ext.num("cy") / 9525.0;
    }
    if w <= 0.0 {
        // VML: style="width:120pt;height:80pt"
        if let Some(sh) = d.deep("shape") {
            let st = sh.attr("style").unwrap_or_default();
            let get = |k: &str| st.split(';').find_map(|x| x.trim().strip_prefix(k).map(|v| v.trim_start_matches(':').trim().trim_end_matches("pt").parse::<f64>().unwrap_or(0.0) * 1.333));
            w = get("width").unwrap_or(0.0);
            h = get("height").unwrap_or(0.0);
        }
    }
    let src = ctx.media.url(&path);
    Some(Json::obj().with("src", src).with("w", w.round()).with("h", h.round()).with("name", super::core::file_name(&path).as_str()))
}

/// Цвета темы Office: dk1, lt1, accent1… → «RRGGBB».
fn theme_colors(zip: &ZipArchive) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let Some(xml) = zip.read_string("word/theme/theme1.xml") else { return m };
    let t = tree(&xml);
    let Some(cs) = t.deep("clrScheme") else { return m };
    for c in cs.els() {
        let v = c.els().find_map(|x| match x.local() {
            "srgbClr" => x.attr("val"),
            "sysClr" => x.attr("lastClr").or_else(|| Some(if x.attr("val").as_deref() == Some("window") { "FFFFFF".into() } else { "000000".into() })),
            _ => None,
        });
        if let Some(v) = v {
            m.insert(c.local().to_string(), v);
        }
    }
    m
}

/// Цвет DrawingML (srgbClr, schemeClr с lumMod/lumOff/shade/tint, sysClr, prstClr) → «#rrggbb».
fn dml_color(holder: Option<&El>, theme: &HashMap<String, String>) -> Option<String> {
    let h = holder?;
    for c in h.els() {
        let base = match c.local() {
            "srgbClr" => c.attr("val"),
            "schemeClr" => {
                let v = c.attr("val").unwrap_or_default();
                let k = match v.as_str() {
                    "tx1" => "dk1",
                    "bg1" => "lt1",
                    "tx2" => "dk2",
                    "bg2" => "lt2",
                    x => x,
                };
                theme.get(&v).or_else(|| theme.get(k)).cloned().or_else(|| match k {
                    "dk1" => Some("000000".into()),
                    "lt1" => Some("FFFFFF".into()),
                    "accent1" => Some("4472C4".into()),
                    "accent2" => Some("ED7D31".into()),
                    "accent3" => Some("A5A5A5".into()),
                    "accent4" => Some("FFC000".into()),
                    "accent5" => Some("5B9BD5".into()),
                    "accent6" => Some("70AD47".into()),
                    _ => None,
                })
            }
            "sysClr" => c.attr("lastClr").or_else(|| Some(if c.attr("val").as_deref() == Some("window") { "FFFFFF".into() } else { "000000".into() })),
            "prstClr" => Some(
                match c.attr("val").unwrap_or_default().as_str() {
                    "white" => "FFFFFF",
                    "red" => "FF0000",
                    "green" => "008000",
                    "blue" => "0000FF",
                    "yellow" => "FFFF00",
                    "gray" | "grey" => "808080",
                    _ => "000000",
                }
                .to_string(),
            ),
            _ => continue,
        };
        let base = base?;
        if base.len() != 6 || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let p = |i: usize| u8::from_str_radix(&base[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
        let (mut r, mut g, mut b) = (p(0), p(2), p(4));
        for m in c.els() {
            let v = m.num("val") / 100000.0;
            match m.local() {
                "lumMod" | "lumOff" => {
                    let (hh, ss, mut ll) = rgb_hsl(r, g, b);
                    if m.local() == "lumMod" { ll *= v } else { ll += v }
                    (r, g, b) = hsl_rgb(hh, ss, ll.clamp(0.0, 1.0));
                }
                "shade" => {
                    r *= v;
                    g *= v;
                    b *= v;
                }
                "tint" => {
                    r += (1.0 - r) * (1.0 - v);
                    g += (1.0 - g) * (1.0 - v);
                    b += (1.0 - b) * (1.0 - v);
                }
                _ => {}
            }
        }
        let q = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        return Some(format!("#{:02x}{:02x}{:02x}", q(r), q(g), q(b)));
    }
    None
}

fn rgb_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if mx == mn {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h / 6.0, s, l)
}

fn hsl_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f64| {
        if t < 0.0 {
            t += 1.0
        }
        if t > 1.0 {
            t -= 1.0
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

/// Пересчёт координат фигур группы (EMU в системе группы) в пиксели рисунка.
#[derive(Clone, Copy)]
struct ShMap {
    ox: f64,
    oy: f64,
    cx0: f64,
    cy0: f64,
    sx: f64,
    sy: f64,
}

impl ShMap {
    fn x(&self, v: f64) -> f64 {
        self.ox + (v - self.cx0) * self.sx
    }
    fn y(&self, v: f64) -> f64 {
        self.oy + (v - self.cy0) * self.sy
    }
}

/// (off.x, off.y, ext.cx, ext.cy, chOff.x, chOff.y, chExt.cx, chExt.cy, поворот°, flipH, flipV)
fn dml_xfrm(x: Option<&El>) -> Option<[f64; 11]> {
    let x = x?;
    let off = x.kid("off");
    let ext = x.kid("ext");
    let cho = x.kid("chOff");
    let che = x.kid("chExt");
    let g = |e: Option<&El>, k: &str| e.map(|e| e.num(k)).unwrap_or(0.0);
    let on = |k: &str| matches!(x.attr(k).as_deref(), Some("1") | Some("true"));
    Some([
        g(off, "x"),
        g(off, "y"),
        g(ext, "cx"),
        g(ext, "cy"),
        g(cho, "x"),
        g(cho, "y"),
        g(che, "cx"),
        g(che, "cy"),
        x.num("rot") / 60000.0,
        if on("flipH") { 1.0 } else { 0.0 },
        if on("flipV") { 1.0 } else { 0.0 },
    ])
}

/// Фигура (wsp/cxnSp), рисунок (pic) или группа (grpSp) — в список фигур рисунка.
fn shape_items(ctx: &mut DocxCtx, el: &El, map: ShMap, out: &mut Vec<Json>, depth: usize) {
    if depth > 8 || out.len() > 300 {
        return;
    }
    match el.local() {
        "grpSp" | "wgp" => {
            let Some(xf) = dml_xfrm(el.kid("grpSpPr").and_then(|g| g.kid("xfrm"))) else { return };
            let (bx, by, bw, bh) = (map.x(xf[0]), map.y(xf[1]), xf[2] * map.sx, xf[3] * map.sy);
            let m = ShMap { ox: bx, oy: by, cx0: xf[4], cy0: xf[5], sx: if xf[6] > 0.0 { bw / xf[6] } else { map.sx }, sy: if xf[7] > 0.0 { bh / xf[7] } else { map.sy } };
            for k in el.els() {
                shape_items(ctx, k, m, out, depth + 1);
            }
        }
        "wsp" | "cxnSp" | "sp" => {
            let sp = el.kid("spPr");
            let Some(xf) = dml_xfrm(sp.and_then(|s| s.kid("xfrm"))) else { return };
            let mut j = Json::obj()
                .with("x", map.x(xf[0]).round())
                .with("y", map.y(xf[1]).round())
                .with("w", (xf[2] * map.sx).round())
                .with("h", (xf[3] * map.sy).round());
            if xf[8] != 0.0 {
                j.set("rot", xf[8]);
            }
            if xf[9] > 0.0 {
                j.set("fh", true);
            }
            if xf[10] > 0.0 {
                j.set("fv", true);
            }
            let prst = sp.and_then(|s| s.kid("prstGeom")).and_then(|g| g.attr("prst")).unwrap_or_else(|| "rect".into());
            let is_line = prst.contains("line") || prst.contains("Connector") || el.local() == "cxnSp";
            j.set("k", if is_line { "line".to_string() } else { prst });
            let style = el.kid("style");
            let sref = |name: &str| style.and_then(|s| s.kid(name));
            // заливка
            let fill = match sp {
                Some(s) if s.kid("noFill").is_some() => None,
                Some(s) if s.kid("solidFill").is_some() => dml_color(s.kid("solidFill"), &ctx.theme),
                Some(s) if s.kid("gradFill").is_some() => dml_color(s.kid("gradFill").and_then(|g| g.deep("gs")), &ctx.theme),
                _ if !is_line && sref("fillRef").map(|f| f.num("idx")).unwrap_or(0.0) > 0.0 => dml_color(sref("fillRef"), &ctx.theme),
                _ => None,
            };
            if let Some(f) = fill {
                j.set("fill", f);
            }
            // контур
            let ln = sp.and_then(|s| s.kid("ln"));
            let lref = sref("lnRef").map(|l| l.num("idx")).unwrap_or(0.0);
            let stroke = match ln {
                Some(l) if l.kid("noFill").is_some() => None,
                Some(l) if l.kid("solidFill").is_some() => dml_color(l.kid("solidFill"), &ctx.theme),
                _ if lref > 0.0 => dml_color(sref("lnRef"), &ctx.theme),
                Some(_) => Some("#000000".into()),
                None => None,
            };
            if let Some(c) = stroke {
                let w = ln.map(|l| l.num("w")).filter(|w| *w > 0.0).map(|w| w / 9525.0).unwrap_or(match lref as i64 {
                    1 => 0.7,
                    3 => 2.0,
                    _ => 1.33,
                });
                j.set("stroke", c);
                j.set("sw", (w * 100.0).round() / 100.0);
                if let Some(d) = ln.and_then(|l| l.kid("prstDash")).and_then(|d| d.attr("val")).filter(|d| d != "solid") {
                    j.set("dash", d);
                }
                for (k, n) in [("he", "headEnd"), ("te", "tailEnd")] {
                    if let Some(t) = ln.and_then(|l| l.kid(n)).and_then(|e| e.attr("type")).filter(|t| t != "none") {
                        j.set(k, t);
                    }
                }
            }
            // текст фигуры или надписи
            let tc = dml_color(sref("fontRef"), &ctx.theme);
            let mut lines = Vec::new();
            let mut ps = Vec::new();
            el.all("txbxContent", &mut ps);
            let mut paras = Vec::new();
            for tb in ps {
                for p in tb.kids_named("p") {
                    paras.push(p);
                }
            }
            for p in paras.into_iter().take(40) {
                let mut t = String::new();
                let mut first: Option<&El> = None;
                let mut rs = Vec::new();
                p.all("r", &mut rs);
                for r in rs {
                    let mut ts = Vec::new();
                    r.all("t", &mut ts);
                    let tx: String = ts.iter().map(|x| x.text()).collect();
                    if !tx.is_empty() && first.is_none() {
                        first = Some(r);
                    }
                    t.push_str(&tx);
                }
                let mut lj = Json::obj().with("t", t);
                if let Some(jc) = p.path(&["pPr", "jc"]).and_then(|j| j.attr("w:val")) {
                    lj.set("jc", jc);
                }
                let props = rpr_json(first.and_then(|r| r.kid("rPr")), ctx);
                for k in ["b", "i", "u", "color", "sz"] {
                    if !props.get(k).is_null() {
                        lj.set(k, props.get(k).clone());
                    }
                }
                lines.push(lj);
            }
            while lines.last().map(|l: &Json| l.get("t").str_or("").trim().is_empty()).unwrap_or(false) {
                lines.pop();
            }
            if !lines.is_empty() {
                j.set("txt", Json::Arr(lines));
                if let Some(c) = tc {
                    j.set("tc", c);
                }
                if let Some(bp) = el.kid("bodyPr") {
                    if let Some(a) = bp.attr("anchor") {
                        j.set("va", a);
                    }
                    let ins = |k: &str, d: f64| bp.attr(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(d) / 9525.0;
                    j.set("pad", Json::Arr(vec![Json::Num(ins("tIns", 45720.0).round()), Json::Num(ins("rIns", 91440.0).round()), Json::Num(ins("bIns", 45720.0).round()), Json::Num(ins("lIns", 91440.0).round())]));
                }
            }
            out.push(j);
        }
        "pic" => {
            let Some(xf) = dml_xfrm(el.kid("spPr").and_then(|s| s.kid("xfrm"))) else { return };
            let Some(id) = el.deep("blip").and_then(|b| b.attr("r:embed")) else { return };
            let Some(target) = ctx.rels.get(&id).cloned() else { return };
            let src = ctx.media.url(&resolve("word", &target));
            out.push(Json::obj().with("k", "img").with("src", src).with("x", map.x(xf[0]).round()).with("y", map.y(xf[1]).round()).with("w", (xf[2] * map.sx).round()).with("h", (xf[3] * map.sy).round()));
        }
        _ => {}
    }
}

/// Фигуры Word (схемы из прямоугольников, овалов, стрелок и надписей; группы; полотно):
/// `{shapes: {w, h, items}, float?: {x, y, hr, vr, ha, va, wrap, behind}}`.
fn docx_shapes(ctx: &mut DocxCtx, d: &El) -> Option<Json> {
    let holder = d.els().find(|e| matches!(e.local(), "anchor" | "inline"))?;
    let gd = holder.deep("graphicData")?;
    let top = gd.els().find(|e| matches!(e.local(), "wsp" | "wgp" | "wpc"))?;
    let ext = holder.kid("extent");
    let (w, h) = (ext.map(|e| e.num("cx")).unwrap_or(0.0) / 9525.0, ext.map(|e| e.num("cy")).unwrap_or(0.0) / 9525.0);
    let mut items = Vec::new();
    match top.local() {
        "wsp" => {
            let xf = dml_xfrm(top.kid("spPr").and_then(|s| s.kid("xfrm"))).unwrap_or([0.0, 0.0, w * 9525.0, h * 9525.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
            let k = 1.0 / 9525.0;
            shape_items(ctx, top, ShMap { ox: 0.0, oy: 0.0, cx0: xf[0], cy0: xf[1], sx: k, sy: k }, &mut items, 0);
        }
        "wgp" => {
            let xf = dml_xfrm(top.kid("grpSpPr").and_then(|g| g.kid("xfrm")))?;
            let m = ShMap { ox: 0.0, oy: 0.0, cx0: xf[4], cy0: xf[5], sx: if xf[6] > 0.0 { w / xf[6] } else { 1.0 / 9525.0 }, sy: if xf[7] > 0.0 { h / xf[7] } else { 1.0 / 9525.0 } };
            for k in top.els() {
                shape_items(ctx, k, m, &mut items, 1);
            }
        }
        _ => {
            let k = 1.0 / 9525.0;
            for c in top.els() {
                shape_items(ctx, c, ShMap { ox: 0.0, oy: 0.0, cx0: 0.0, cy0: 0.0, sx: k, sy: k }, &mut items, 1);
            }
        }
    }
    if items.is_empty() {
        return None;
    }
    let mut j = Json::obj().with("shapes", Json::obj().with("w", w.round()).with("h", h.round()).with("items", Json::Arr(items)));
    if holder.local() == "anchor" {
        let pos = |name: &str| -> (String, Option<f64>, String) {
            let p = holder.kid(name);
            let rel = p.and_then(|p| p.attr("relativeFrom")).unwrap_or_else(|| "column".into());
            let off = p.and_then(|p| p.kid("posOffset")).and_then(|o| o.text().trim().parse::<f64>().ok()).map(|v| (v / 9525.0).round());
            let al = p.and_then(|p| p.kid("align")).map(|a| a.text().trim().to_string()).unwrap_or_default();
            (rel, off, al)
        };
        let (hr, hx, ha) = pos("positionH");
        let (vr, vy, va) = pos("positionV");
        let wrap = holder.els().map(|e| e.local()).find(|l| l.starts_with("wrap")).unwrap_or("wrapNone").trim_start_matches("wrap").to_lowercase();
        let mut f = Json::obj().with("x", hx.unwrap_or(0.0)).with("y", vy.unwrap_or(0.0)).with("hr", hr).with("vr", vr).with("wrap", wrap);
        if !ha.is_empty() {
            f.set("ha", ha);
        }
        if !va.is_empty() {
            f.set("va", va);
        }
        if holder.attr("behindDoc").as_deref() == Some("1") {
            f.set("behind", true);
        }
        j.set("float", f);
    }
    Some(j)
}

/// Диаграмма или SmartArt внутри рисунка Word: `{chart}` / `{smart}` для просмотра.
fn docx_object(ctx: &mut DocxCtx, d: &El) -> Option<Json> {
    let size = d.deep("extent").map(|e| (e.num("cx") / 9525.0, e.num("cy") / 9525.0)).unwrap_or((0.0, 0.0));
    if let Some(id) = d.deep("chart").and_then(|c| c.attr("r:id")) {
        let path = resolve("word", ctx.rels.get(&id)?);
        let ch = chart_model(&ctx.media.zip.read_string(&path)?);
        if ch.is_null() {
            return None;
        }
        return Some(Json::obj().with("chart", ch).with("w", size.0.round()).with("h", size.1.round()));
    }
    if let Some(dm) = d.deep("relIds").and_then(|r| r.attr("r:dm")) {
        let path = resolve("word", ctx.rels.get(&dm)?);
        let sm = smartart_model(&ctx.media.zip.read_string(&path)?);
        if sm.is_null() {
            return None;
        }
        return Some(Json::obj().with("smart", sm).with("w", size.0.round()).with("h", size.1.round()));
    }
    None
}

fn docx_para(ctx: &mut DocxCtx, p: &El) -> Json {
    let pi = ctx.pi.get(&p.start).copied().map(|x| x as f64).unwrap_or(-1.0);
    let mut j = Json::obj().with("t", "p").with("pi", pi);
    let mut locked = false;
    let mut para_hidden = false;
    if let Some(ppr) = p.kid("pPr") {
        if let Some(st) = ppr.kid("pStyle").and_then(|s| s.attr("w:val")) {
            let (name, hid) = ctx.styles.get(&st).cloned().unwrap_or((st.clone(), false));
            let h = heading_of(&name);
            if !h.is_empty() {
                j.set("h", h);
            }
            para_hidden = hid;
        }
        if let Some(jc) = ppr.kid("jc").and_then(|x| x.attr("w:val")) {
            let a = match jc.as_str() {
                "center" => "center",
                "right" | "end" => "right",
                "both" | "distribute" => "justify",
                _ => "",
            };
            if !a.is_empty() {
                j.set("align", a);
            }
        }
        if let Some(ind) = ppr.kid("ind") {
            let left = ind.attr("w:left").or_else(|| ind.attr("w:start")).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let first = ind.attr("w:firstLine").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) - ind.attr("w:hanging").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            if left != 0.0 {
                j.set("ind", (left / 15.0).round());
            }
            if first != 0.0 {
                j.set("first", (first / 15.0).round());
            }
        }
        let from_style = ppr.kid("pStyle").and_then(|s| s.attr("w:val")).and_then(|st| ctx.style_num.get(&st).cloned());
        let num = match ppr.kid("numPr") {
            Some(np) => Some((
                np.kid("numId").and_then(|x| x.attr("w:val")).or_else(|| from_style.as_ref().map(|x| x.0.clone())).unwrap_or_default(),
                np.kid("ilvl").and_then(|x| x.attr("w:val")).or_else(|| from_style.as_ref().map(|x| x.1.clone())).unwrap_or_else(|| "0".into()),
            )),
            None => from_style,
        };
        if let Some((id, lvl)) = num {
            if id != "0" && !id.is_empty() {
                let (fmt, text, startv) = ctx.nums.get(&(id.clone(), lvl.clone())).cloned().unwrap_or(("bullet".into(), "•".into(), 1));
                // счётчики: более глубокие уровни сбрасываются
                let l: u32 = lvl.parse().unwrap_or(0);
                let n = {
                    let c = ctx.counters.entry((id.clone(), lvl.clone())).or_insert(startv - 1);
                    *c += 1;
                    *c
                };
                for deeper in (l + 1)..9 {
                    ctx.counters.remove(&(id.clone(), deeper.to_string()));
                }
                let label = if fmt == "bullet" {
                    if text.chars().all(|c| (c as u32) >= 0xF000) || text.is_empty() { "•".to_string() } else { text }
                } else {
                    let v = match fmt.as_str() {
                        "lowerLetter" => ((b'a' + ((n - 1) % 26) as u8) as char).to_string(),
                        "upperLetter" => ((b'A' + ((n - 1) % 26) as u8) as char).to_string(),
                        "russianLower" => "абвгдежзиклмнопрстуфхцчшщэюя".chars().nth(((n - 1) % 28) as usize).unwrap_or('а').to_string(),
                        "russianUpper" => "АБВГДЕЖЗИКЛМНОПРСТУФХЦЧШЩЭЮЯ".chars().nth(((n - 1) % 28) as usize).unwrap_or('А').to_string(),
                        "lowerRoman" | "upperRoman" => {
                            let r = roman(n);
                            if fmt == "lowerRoman" { r.to_lowercase() } else { r }
                        }
                        _ => n.to_string(),
                    };
                    // «%1.%2.» — подставляем только свой уровень, остальные — их счётчики
                    let mut t = text.clone();
                    for k in 0..9u32 {
                        let key = format!("%{}", k + 1);
                        if t.contains(&key) {
                            let val = if k == l { v.clone() } else { ctx.counters.get(&(id.clone(), k.to_string())).copied().unwrap_or(1).to_string() };
                            t = t.replace(&key, &val);
                        }
                    }
                    t
                };
                j.set("list", label);
                j.set("lvl", l as f64);
            }
        }
    }
    let mut runs: Vec<Json> = Vec::new();
    let mut r_index = 0usize;
    fn walk(ctx: &mut DocxCtx, el: &El, direct: bool, r_index: &mut usize, runs: &mut Vec<Json>, locked: &mut bool) {
        for k in el.els() {
            match k.local() {
                "r" => {
                    let ri = if direct { let x = *r_index as f64; *r_index += 1; x } else { -1.0 };
                    let props = rpr_json(k.kid("rPr"), ctx);
                    let mut text = String::new();
                    let flush = |text: &mut String, runs: &mut Vec<Json>| {
                        if !text.is_empty() {
                            let mut j = props.clone();
                            j.set("r", ri);
                            j.set("t", std::mem::take(text));
                            runs.push(j);
                        }
                    };
                    for c in k.els() {
                        match c.local() {
                            "t" => text.push_str(&c.text()),
                            "tab" | "ptab" => text.push('\t'),
                            "br" | "cr" => text.push('\n'),
                            "noBreakHyphen" => text.push('-'),
                            "sym" => {
                                text.push('□');
                                *locked = true;
                            }
                            "drawing" | "pict" | "object" | "AlternateContent" => {
                                *locked = true;
                                flush(&mut text, runs);
                                // фигуры Word 2010+ лежат в mc:AlternateContent → mc:Choice → w:drawing
                                // (в mc:Fallback — старая копия в VML: её не показываем, если поняли Choice)
                                let c = if c.local() == "AlternateContent" {
                                    match c.kid("Choice").and_then(|ch| ch.kid("drawing")) {
                                        Some(dr) => dr,
                                        None => match c.kid("Fallback").and_then(|f| f.els().next()) {
                                            Some(x) => x,
                                            None => continue,
                                        },
                                    }
                                } else {
                                    c
                                };
                                if c.local() == "drawing" {
                                    if let Some(sh) = docx_shapes(ctx, c) {
                                        runs.push(sh.with("r", ri));
                                        continue;
                                    }
                                }
                                if let Some(img) = docx_image(ctx, c) {
                                    runs.push(Json::obj().with("img", img).with("r", ri));
                                } else if let Some(obj) = docx_object(ctx, c) {
                                    runs.push(obj.with("r", ri));
                                }
                                // надписи (txbxContent) — текстом рядом
                                let mut ps = Vec::new();
                                c.all("txbxContent", &mut ps);
                                for tb in ps {
                                    let t = tb.text();
                                    if !t.trim().is_empty() {
                                        runs.push(Json::obj().with("t", format!("[{}]", t.trim())).with("r", ri).with("box", true));
                                    }
                                }
                            }
                            "fldChar" | "instrText" | "footnoteReference" | "endnoteReference" | "commentReference" | "delText" => {
                                *locked = true;
                                if c.local() == "footnoteReference" || c.local() == "endnoteReference" {
                                    text.push('*');
                                }
                            }
                            "rPr" | "lastRenderedPageBreak" | "softHyphen" => {}
                            _ => {}
                        }
                    }
                    flush(&mut text, runs);
                }
                "hyperlink" | "ins" | "smartTag" | "fldSimple" | "sdt" | "sdtContent" | "customXml" | "dir" | "bdo" => {
                    *locked = true;
                    walk(ctx, k, false, r_index, runs, locked);
                }
                "del" | "moveFrom" => *locked = true,
                "oMath" | "oMathPara" => {
                    *locked = true;
                    runs.push(Json::obj().with("t", k.text()).with("r", -1.0).with("math", true));
                }
                _ => {}
            }
        }
    }
    walk(ctx, p, true, &mut r_index, &mut runs, &mut locked);
    if para_hidden {
        for r in runs.iter_mut() {
            r.set("hidden", true);
        }
    }
    j.set("runs", Json::Arr(runs));
    if locked || pi < 0.0 {
        j.set("locked", true);
    }
    j
}

fn roman(mut n: u32) -> String {
    let t = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut s = String::new();
    for (v, r) in t {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

fn docx_blocks(ctx: &mut DocxCtx, el: &El) -> Vec<Json> {
    let mut out = Vec::new();
    for k in el.els() {
        match k.local() {
            "p" => out.push(docx_para(ctx, k)),
            "tbl" => out.push(docx_table(ctx, k)),
            "sdt" => {
                if let Some(c) = k.kid("sdtContent") {
                    out.extend(docx_blocks(ctx, c));
                }
            }
            "customXml" | "ins" => out.extend(docx_blocks(ctx, k)),
            _ => {}
        }
    }
    out
}

fn docx_table(ctx: &mut DocxCtx, t: &El) -> Json {
    let cols: Vec<Json> = t.kid("tblGrid").map(|g| g.kids_named("gridCol").map(|c| Json::Num((c.num("w:w") / 15.0).round())).collect()).unwrap_or_default();
    let mut rows = Vec::new();
    for tr in t.kids_named("tr") {
        let mut cells = Vec::new();
        for tc in tr.kids_named("tc") {
            let mut c = Json::obj();
            if let Some(pr) = tc.kid("tcPr") {
                if let Some(s) = pr.kid("gridSpan") {
                    c.set("span", s.num("w:val").max(1.0));
                }
                if let Some(v) = pr.kid("vMerge") {
                    c.set("vm", if v.attr("w:val").as_deref() == Some("restart") { "restart" } else { "cont" });
                }
                if let Some(f) = pr.kid("shd").and_then(|s| s.attr("w:fill")).filter(|f| f.len() == 6 && f != "auto") {
                    c.set("bg", format!("#{}", f));
                }
            }
            c.set("blocks", Json::Arr(docx_blocks(ctx, tc)));
            cells.push(c);
        }
        rows.push(Json::Arr(cells));
    }
    let mut j = Json::obj().with("t", "tbl").with("cols", Json::Arr(cols)).with("rows", Json::Arr(rows));
    // ширина таблицы: в процентах страницы (pct, пятидесятые доли процента) или в twips
    if let Some(w) = t.path(&["tblPr", "tblW"]) {
        match w.attr("w:type").as_deref() {
            Some("pct") => {
                let v = w.attr("w:w").unwrap_or_default();
                let pct = if v.ends_with('%') { v.trim_end_matches('%').parse::<f64>().unwrap_or(0.0) } else { v.parse::<f64>().unwrap_or(0.0) / 50.0 };
                if pct > 0.0 {
                    j.set("pct", pct.min(100.0));
                }
            }
            Some("dxa") => {
                let px = w.num("w:w") / 15.0;
                if px > 0.0 {
                    j.set("w", px.round());
                }
            }
            _ => {}
        }
    }
    if let Some(ind) = t.path(&["tblPr", "tblInd"]) {
        let px = ind.num("w:w") / 15.0;
        if px != 0.0 {
            j.set("ind", px.round());
        }
    }
    j
}

/// Нумерация из стиля абзаца («List Number»): стиль → (numId, ilvl).
fn docx_style_nums(zip: &ZipArchive) -> HashMap<String, (String, String)> {
    let mut m = HashMap::new();
    let Some(xml) = zip.read_string("word/styles.xml") else { return m };
    let t = tree(&xml);
    let mut list = Vec::new();
    t.all("style", &mut list);
    for s in list {
        if let Some(np) = s.path(&["pPr", "numPr"]) {
            let id = np.kid("numId").and_then(|x| x.attr("w:val")).unwrap_or_default();
            let lvl = np.kid("ilvl").and_then(|x| x.attr("w:val")).unwrap_or_else(|| "0".into());
            if !id.is_empty() {
                m.insert(s.attr("w:styleId").unwrap_or_default(), (id, lvl));
            }
        }
    }
    m
}

fn docx_styles(zip: &ZipArchive) -> HashMap<String, (String, bool)> {
    let mut m = HashMap::new();
    let Some(xml) = zip.read_string("word/styles.xml") else { return m };
    let t = tree(&xml);
    let mut list = Vec::new();
    t.all("style", &mut list);
    for s in list {
        let id = s.attr("w:styleId").unwrap_or_default();
        let name = s.kid("name").and_then(|n| n.attr("w:val")).unwrap_or_default();
        let hidden = s.path(&["rPr", "vanish"]).map(|v| v.on()).unwrap_or(false);
        m.insert(id, (name, hidden));
    }
    m
}

fn docx_nums(zip: &ZipArchive) -> HashMap<(String, String), (String, String, u32)> {
    let mut m = HashMap::new();
    let Some(xml) = zip.read_string("word/numbering.xml") else { return m };
    let t = tree(&xml);
    let root = t.kid("numbering").unwrap_or(&t);
    let mut abs: HashMap<String, Vec<(String, String, String, u32)>> = HashMap::new();
    for a in root.kids_named("abstractNum") {
        let id = a.attr("w:abstractNumId").unwrap_or_default();
        let lv = a
            .kids_named("lvl")
            .map(|l| {
                (
                    l.attr("w:ilvl").unwrap_or_default(),
                    l.kid("numFmt").and_then(|x| x.attr("w:val")).unwrap_or_else(|| "decimal".into()),
                    l.kid("lvlText").and_then(|x| x.attr("w:val")).unwrap_or_default(),
                    l.kid("start").map(|x| x.num("w:val") as u32).unwrap_or(1).max(1),
                )
            })
            .collect();
        abs.insert(id, lv);
    }
    for n in root.kids_named("num") {
        let id = n.attr("w:numId").unwrap_or_default();
        let aid = n.kid("abstractNumId").and_then(|x| x.attr("w:val")).unwrap_or_default();
        for (lvl, fmt, text, start) in abs.get(&aid).cloned().unwrap_or_default() {
            m.insert((id.clone(), lvl), (fmt, text, start));
        }
    }
    m
}

pub fn docx_model(bytes: &[u8]) -> Result<Json, String> {
    let zip = ZipArchive::open(bytes)?;
    let xml = zip.read_string("word/document.xml").ok_or("В файле нет word/document.xml — это не документ Word")?;
    let t = checked_tree(&xml)?;
    let body = t.path(&["document", "body"]).ok_or("Не найдено тело документа")?;
    let mut paras = Vec::new();
    para_list(body, "p", "tc", &mut paras);
    let pi: HashMap<usize, usize> = paras.iter().enumerate().map(|(i, (e, _))| (e.start, i)).collect();
    let mut ctx = DocxCtx { rels: rels(&zip, "word/_rels/document.xml.rels"), styles: docx_styles(&zip), style_num: docx_style_nums(&zip), nums: docx_nums(&zip), counters: HashMap::new(), pi, media: Media { zip: &zip, budget: 30 << 20, cache: HashMap::new() }, theme: theme_colors(&zip) };
    let blocks = docx_blocks(&mut ctx, body);
    // страница: ширина и поля последнего раздела (twips → px)
    let mut page = Json::obj().with("w", 794.0).with("ml", 113.0).with("mr", 57.0);
    if let Some(sp) = body.kid("sectPr") {
        if let Some(sz) = sp.kid("pgSz") {
            page.set("w", (sz.num("w:w") / 15.0).round().max(300.0));
        }
        if let Some(m) = sp.kid("pgMar") {
            page.set("ml", (m.num("w:left") / 15.0).round());
            page.set("mr", (m.num("w:right") / 15.0).round());
        }
    }
    // шрифт и размер по умолчанию: docDefaults, поверх — стиль «Normal»
    if let Some(sx) = zip.read_string("word/styles.xml") {
        let st = tree(&sx);
        let mut font = String::new();
        let mut sz = 0.0;
        let mut take = |r: Option<&El>| {
            if let Some(r) = r {
                if let Some(f) = r.kid("rFonts").and_then(|f| f.attr("w:ascii").or_else(|| f.attr("w:hAnsi"))) {
                    font = f;
                }
                if let Some(z) = r.kid("sz") {
                    sz = z.num("w:val") / 2.0;
                }
            }
        };
        take(st.path(&["styles", "docDefaults", "rPrDefault", "rPr"]));
        if let Some(ss) = st.kid("styles") {
            if let Some(n) = ss.kids_named("style").find(|x| x.attr("w:default").as_deref() == Some("1") && x.attr("w:type").as_deref() == Some("paragraph")) {
                take(n.kid("rPr"));
            }
        }
        if !font.is_empty() {
            page.set("font", font);
        }
        if sz > 0.0 {
            page.set("sz", sz);
        }
    }
    Ok(Json::obj().with("kind", "docx").with("page", page).with("blocks", Json::Arr(blocks)).with("paras", paras.len()))
}

/// Новый w:rPr: прежние свойства, b/i/u/strike — как просили (меняются только отличающиеся).
fn rpr_with(rpr: &str, want: &Json, had: &Json) -> String {
    let flags = [("b", "b"), ("i", "i"), ("u", "u"), ("s", "strike")];
    if flags.iter().all(|(k, _)| want.get(k).bool_or(false) == had.get(k).bool_or(false)) {
        return rpr.to_string();
    }
    let mut items: Vec<(usize, String)> = Vec::new();
    if !rpr.is_empty() {
        let t = tree(rpr);
        if let Some(r) = t.kid("rPr") {
            for e in r.els() {
                let l = e.local();
                let changed = flags.iter().any(|(k, el)| *el == l && want.get(k).bool_or(false) != had.get(k).bool_or(false)) || (l == "dstrike" && want.get("s").bool_or(false) != had.get("s").bool_or(false));
                if changed {
                    continue;
                }
                let ord = RPR_ORDER.iter().position(|x| *x == l).unwrap_or(RPR_ORDER.len());
                items.push((ord, rpr[e.start..e.end].to_string()));
            }
        }
    }
    for (k, el) in flags {
        let w = want.get(k).bool_or(false);
        if w != had.get(k).bool_or(false) {
            let ord = RPR_ORDER.iter().position(|x| *x == el).unwrap();
            items.push((ord, if el == "u" { if w { "<w:u w:val=\"single\"/>".into() } else { "<w:u w:val=\"none\"/>".into() } } else if w { format!("<w:{}/>", el) } else { format!("<w:{} w:val=\"0\"/>", el) }));
        }
    }
    items.sort_by_key(|x| x.0);
    if items.is_empty() {
        return String::new();
    }
    format!("<w:rPr>{}</w:rPr>", items.into_iter().map(|x| x.1).collect::<String>())
}

fn w_text(t: &str) -> String {
    let mut out = String::new();
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut String| {
        if !buf.is_empty() {
            out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(buf)));
            buf.clear();
        }
    };
    for c in t.chars() {
        match c {
            '\n' => {
                flush(&mut buf, &mut out);
                out.push_str("<w:br/>");
            }
            '\t' => {
                flush(&mut buf, &mut out);
                out.push_str("<w:tab/>");
            }
            '\r' => {}
            c => buf.push(c),
        }
    }
    flush(&mut buf, &mut out);
    out
}

fn strip_between(s: &str, open: &str, close: &str) -> String {
    match (s.find(open), s.find(close)) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &s[..a], &s[b + close.len()..]),
        _ => s.to_string(),
    }
}

/// Абзац Word заново: `copies` — новые абзацы на его месте (пусто — удалить).
fn docx_rebuild(xml: &str, p: &El, alone: bool, copies: &[Json], ctx: &DocxCtx) -> String {
    let open = if p.self_closing { format!("{}>", xml[p.start..p.open_end].trim_end_matches("/>").trim_end_matches('>')) } else { xml[p.start..p.open_end].to_string() };
    let ppr = p.kid("pPr").map(|e| xml[e.start..e.end].to_string()).unwrap_or_default();
    let runs: Vec<&El> = p.kids_named("r").collect();
    let rpr_of = |i: usize| runs.get(i).and_then(|r| r.kid("rPr")).map(|e| xml[e.start..e.end].to_string()).unwrap_or_default();
    let had_of = |i: usize| runs.get(i).map(|r| rpr_json(r.kid("rPr"), ctx)).unwrap_or_else(Json::obj);
    let mut out = String::new();
    let n = copies.len();
    if n == 0 {
        // в ячейке таблицы и в надписи хотя бы один абзац обязателен
        return if alone { format!("<w:p>{}</w:p>", strip_between(&ppr, "<w:rPr", "</w:rPr>")) } else { String::new() };
    }
    for (k, c) in copies.iter().enumerate() {
        let tag = if k == 0 { open.clone() } else { "<w:p>".to_string() };
        let pp = if k + 1 < n { strip_between(&ppr, "<w:sectPr", "</w:sectPr>") } else { ppr.clone() };
        out.push_str(&tag);
        out.push_str(&pp);
        for r in c.get("runs").as_arr() {
            let t = r.get("t").str_or("");
            if t.is_empty() {
                continue;
            }
            let ri = r.get("r").f64_or(-1.0);
            let base = if ri >= 0.0 { ri as usize } else { 0 };
            let (rpr, had) = (rpr_of(base), had_of(base));
            out.push_str(&format!("<w:r>{}{}</w:r>", rpr_with(&rpr, r, &had), w_text(&t)));
        }
        out.push_str("</w:p>");
    }
    out
}

pub fn docx_save(bytes: &[u8], edits: &Json) -> Result<Vec<u8>, String> {
    let zip = ZipArchive::open(bytes)?;
    let xml = zip.read_string("word/document.xml").ok_or("В файле нет word/document.xml")?;
    let t = checked_tree(&xml)?;
    let body = t.path(&["document", "body"]).ok_or("Не найдено тело документа")?;
    let mut paras = Vec::new();
    para_list(body, "p", "tc", &mut paras);
    let ctx = DocxCtx { rels: HashMap::new(), styles: docx_styles(&zip), style_num: HashMap::new(), nums: HashMap::new(), counters: HashMap::new(), pi: HashMap::new(), media: Media { zip: &zip, budget: 0, cache: HashMap::new() }, theme: HashMap::new() };
    let mut parts = Vec::new();
    for e in edits.as_arr() {
        let i = e.get("pi").f64_or(-1.0);
        if i < 0.0 || i as usize >= paras.len() {
            continue;
        }
        let (p, alone) = paras[i as usize];
        parts.push((p.start, p.end, docx_rebuild(&xml, p, alone, &e.get("paras").as_arr(), &ctx)));
    }
    if parts.is_empty() {
        return Ok(bytes.to_vec());
    }
    let new_xml = splice(&xml, parts);
    let mut ch = HashMap::new();
    ch.insert("word/document.xml".to_string(), new_xml.into_bytes());
    Ok(repack(&zip, &ch, &[]))
}

// ------------------------------------------------------------------ Excel

#[derive(Clone, Default)]
struct XStyle {
    b: bool,
    i: bool,
    color: String,
    bg: String,
    align: String,
    wrap: bool,
    /// date | percent | num | text | ""
    fmt: String,
    dec: i32,
    thousands: bool,
    time: bool,
}

pub fn col_letters(mut n: usize) -> String {
    let mut s = Vec::new();
    n += 1;
    while n > 0 {
        let r = (n - 1) % 26;
        s.push((b'A' + r as u8) as char);
        n = (n - 1) / 26;
    }
    s.iter().rev().collect()
}

/// «AB12» → (столбец с 0, строка с 1).
pub fn cell_pos(r: &str) -> Option<(usize, usize)> {
    let split = r.bytes().take_while(|c| c.is_ascii_alphabetic()).count();
    let (letters, digits) = r.split_at(split);
    if letters.is_empty() || letters.len() > 3 || digits.is_empty()
        || !digits.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let col = letters.bytes().fold(0usize, |n, ch| n * 26 + usize::from(ch.to_ascii_uppercase() - b'A' + 1));
    let row = digits.parse::<usize>().ok()?;
    (col <= 16_384 && (1..=1_048_576).contains(&row)).then_some((col - 1, row))
}

fn x_styles(zip: &ZipArchive) -> Vec<XStyle> {
    let Some(xml) = zip.read_string("xl/styles.xml") else { return vec![] };
    let t = tree(&xml);
    let Some(ss) = t.kid("styleSheet") else { return vec![] };
    let mut fmts: HashMap<u32, String> = HashMap::new();
    if let Some(nf) = ss.kid("numFmts") {
        for f in nf.kids_named("numFmt") {
            fmts.insert(f.num("numFmtId") as u32, f.attr("formatCode").unwrap_or_default());
        }
    }
    let fonts: Vec<(bool, bool, String)> = ss
        .kid("fonts")
        .map(|f| f.kids_named("font").map(|x| (x.kid("b").map(|b| b.attr("val").map(|v| v != "0").unwrap_or(true)).unwrap_or(false), x.kid("i").map(|b| b.attr("val").map(|v| v != "0").unwrap_or(true)).unwrap_or(false), x.kid("color").and_then(|c| c.attr("rgb")).unwrap_or_default())).collect())
        .unwrap_or_default();
    let fills: Vec<String> = ss.kid("fills").map(|f| f.kids_named("fill").map(|x| x.deep("fgColor").and_then(|c| c.attr("rgb")).unwrap_or_default()).collect()).unwrap_or_default();
    let mut out = Vec::new();
    if let Some(xfs) = ss.kid("cellXfs") {
        for xf in xfs.kids_named("xf") {
            let mut s = XStyle::default();
            let font = xf.num("fontId") as usize;
            if let Some((b, i, c)) = fonts.get(font) {
                s.b = *b;
                s.i = *i;
                if c.len() == 8 && c.bytes().all(|b| b.is_ascii_hexdigit()) && !c.ends_with("000000") {
                    s.color = format!("#{}", &c[2..]);
                }
            }
            if let Some(f) = fills.get(xf.num("fillId") as usize) {
                if f.len() == 8 && f.bytes().all(|b| b.is_ascii_hexdigit()) && f != "FFFFFFFF" {
                    s.bg = format!("#{}", &f[2..]);
                }
            }
            if let Some(a) = xf.kid("alignment") {
                s.align = a.attr("horizontal").filter(|v| matches!(v.as_str(),
                    "general" | "left" | "center" | "right" | "fill" | "justify" | "centerContinuous" | "distributed")).unwrap_or_default();
                s.wrap = a.attr("wrapText").map(|v| v == "1" || v == "true").unwrap_or(false);
            }
            let id = xf.num("numFmtId") as u32;
            let code = fmts.get(&id).cloned().unwrap_or_default();
            let lc = code.to_lowercase();
            // убрать текст в кавычках и [цвета] перед поиском d/m/y
            let mut bare = String::new();
            let mut q = false;
            let mut br = false;
            for c in lc.chars() {
                match c {
                    '"' => q = !q,
                    '[' if !q => br = true,
                    ']' if !q => br = false,
                    _ if !q && !br => bare.push(c),
                    _ => {}
                }
            }
            if (14..=22).contains(&id) || (45..=47).contains(&id) || (!bare.is_empty() && bare != "general" && (bare.contains('y') || bare.contains('d') || (bare.contains('m') && bare.contains('h')))) {
                s.fmt = "date".into();
                s.time = matches!(id, 18..=22 | 45..=47) || bare.contains('h');
            } else if id == 9 || id == 10 || bare.contains('%') {
                s.fmt = "percent".into();
                s.dec = if id == 10 { 2 } else { bare.split('.').nth(1).map(|x| x.chars().take_while(|c| *c == '0').count() as i32).unwrap_or(0) };
            } else if matches!(id, 1..=4) || bare.contains('0') {
                s.fmt = "num".into();
                s.dec = match id {
                    2 | 4 => 2,
                    1 | 3 => 0,
                    _ => bare.split('.').nth(1).map(|x| x.chars().take_while(|c| *c == '0').count() as i32).unwrap_or(0),
                };
                s.thousands = matches!(id, 3 | 4) || bare.contains("#,##");
            } else if id == 49 || bare == "@" {
                s.fmt = "text".into();
            }
            out.push(s);
        }
    }
    out
}

fn fmt_num(v: f64, dec: i32, thousands: bool) -> String {
    let s = if dec >= 0 && dec <= 10 { format!("{:.*}", dec as usize, v) } else { format!("{}", v) };
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s.clone(), None),
    };
    let int = if thousands {
        let neg = int.starts_with('-');
        let d: Vec<char> = int.trim_start_matches('-').chars().collect();
        let mut o = String::new();
        for (i, c) in d.iter().enumerate() {
            if i > 0 && (d.len() - i) % 3 == 0 {
                o.push('\u{a0}');
            }
            o.push(*c);
        }
        if neg { format!("-{}", o) } else { o }
    } else {
        int
    };
    match frac {
        Some(f) => format!("{},{}", int, f),
        None => int,
    }
}

/// Число «как в Excel» без формата: до 10 значащих цифр, запятая.
fn general(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{:.10}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    s.replace('.', ",")
}

/// Дата Excel (серийное число) → «дд.мм.гггг[ чч:мм]».
fn serial_date(v: f64, time: bool) -> String {
    if !(0.0..2_958_466.0).contains(&v) {
        return general(v);
    }
    let days = v.floor() as i64;
    // 25569 — 1970-01-01; Excel считает 1900 високосным, для дат после марта 1900 это не важно
    let secs = (days - 25569) * 86400;
    let ymd = super::core::ymd(secs);
    let mut s = format!("{}.{}.{}", &ymd[8..10], &ymd[5..7], &ymd[..4]);
    if time {
        let m = ((v - v.floor()) * 1440.0).round() as i64;
        s.push_str(&format!(" {:02}:{:02}", m / 60, m % 60));
    }
    s
}

/// «дд.мм.гггг» → серийное число Excel.
fn date_serial(s: &str) -> Option<f64> {
    let p: Vec<&str> = s.trim().split(['.', '/', '-']).collect();
    if p.len() != 3 {
        return None;
    }
    let (d, m, y) = if p[0].len() == 4 { (p[2].parse::<i64>().ok()?, p[1].parse::<i64>().ok()?, p[0].parse::<i64>().ok()?) } else { (p[0].parse::<i64>().ok()?, p[1].parse::<i64>().ok()?, p[2].parse::<i64>().ok()?) };
    let y = if y < 100 { 2000 + y } else { y };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1901 {
        return None;
    }
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some((days + 25569) as f64)
}

/// Формула из русского Excel обратно в формат файла: функции по-английски, «;» → «,», «0,5» → «0.5».
pub fn formula_en(f: &str) -> String {
    let ch: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c == '"' || c == '\'' {
            out.push(c);
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == c {
                    if i + 1 < ch.len() && ch[i + 1] == c {
                        out.push(c);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '.' || ch[i] == '_') {
                i += 1;
            }
            let word: String = ch[st..i].iter().collect();
            let is_call = i < ch.len() && ch[i] == '(';
            let up = word.to_uppercase();
            if is_call || up == "ИСТИНА" || up == "ЛОЖЬ" {
                if let Some(en) = super::office::func_en(&up) {
                    out.push_str(&en);
                    continue;
                }
            }
            out.push_str(&word);
            continue;
        }
        if c == ';' {
            out.push(',');
        } else if c == ',' && i > 0 && ch[i - 1].is_ascii_digit() && ch.get(i + 1).map(|x| x.is_ascii_digit()).unwrap_or(false) {
            out.push('.');
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// Числа и исходные формулы без форматирования и кэшированных результатов Excel.
pub(super) fn numeric_sheet(bytes: &[u8], sheet: &str) -> Result<HashMap<String, String>, String> {
    let zip = ZipArchive::open(bytes)?;
    let book = x_book(&zip)?;
    let (_, path, _) = book
        .sheets
        .iter()
        .find(|(name, _, _)| sheet.is_empty() || name.to_lowercase() == sheet.to_lowercase())
        .ok_or("Не найден лист книги")?;
    let xml = zip.read_string(path).ok_or("Не удалось прочитать лист")?;
    let tree = checked_tree(&xml)?;
    let data = tree
        .path(&["worksheet", "sheetData"])
        .ok_or("Лист не содержит ячеек")?;
    let mut cells = HashMap::new();
    let mut shared = HashMap::new();
    let mut copies = Vec::new();
    for row in data.kids_named("row") {
        for c in row.kids_named("c") {
            let Some(addr) = c.attr("r") else { continue };
            let Some((x, y)) = cell_pos(&addr) else {
                continue;
            };
            let raw = if let Some(f) = c.kid("f") {
                let expr = f.text();
                if f.attr("t").as_deref() == Some("shared") {
                    let si = f.attr("si").ok_or("Нет номера общей формулы")?;
                    if expr.is_empty() {
                        copies.push((addr.clone(), si, x, y));
                    } else {
                        shared.insert(si, (x, y, expr.clone()));
                    }
                } else if !matches!(f.attr("t").as_deref(), None | Some("normal")) {
                    cells.insert(addr, "=#формула массива".into());
                    continue;
                }
                format!("={expr}")
            } else if matches!(c.attr("t").as_deref(), None | Some("n")) {
                c.kid("v").map(El::text).unwrap_or_default()
            } else {
                "#текст".into()
            };
            if cells.insert(addr, raw).is_some() {
                return Err("Повтор адреса ячейки".into());
            }
            if cells.len() > 300_000 {
                return Err("Слишком большой лист".into());
            }
        }
    }
    for (addr, si, x, y) in copies {
        let (mx, my, expr) = shared.get(&si).ok_or("Нет исходной общей формулы")?;
        let moved = shift_formula(expr, y as i64 - *my as i64, x as i64 - *mx as i64);
        cells.insert(addr, format!("={moved}"));
    }
    Ok(cells)
}

const X_MAX_ROWS: usize = 3000;
const X_MAX_COLS: usize = 150;

struct XBook {
    sheets: Vec<(String, String, bool)>, // имя, путь части, скрыт
    shared: Vec<String>,
    styles: Vec<XStyle>,
    date_1904: bool,
}

fn x_book(zip: &ZipArchive) -> Result<XBook, String> {
    let wb = zip.read_string("xl/workbook.xml").ok_or("В файле нет xl/workbook.xml — это не книга Excel")?;
    let r = rels(zip, "xl/_rels/workbook.xml.rels");
    let t = checked_tree(&wb)?;
    let mut list = Vec::new();
    t.all("sheet", &mut list);
    let sheets = list
        .iter()
        .filter_map(|s| {
            let id = s.attr("r:id")?;
            Some((s.attr("name").unwrap_or_default(), resolve("xl", r.get(&id)?), s.attr("state").map(|v| v != "visible").unwrap_or(false)))
        })
        .collect();
    let mut shared = Vec::new();
    if let Some(ss) = zip.read_string("xl/sharedStrings.xml") {
        let st = checked_tree(&ss)?;
        if let Some(sst) = st.kid("sst") {
            for si in sst.kids_named("si") {
                shared.push(x_string(si));
            }
        }
    }
    let date_1904 = t.path(&["workbook", "workbookPr"]).and_then(|e| e.attr("date1904"))
        .is_some_and(|v| matches!(v.as_str(), "1" | "true"));
    Ok(XBook { sheets, shared, styles: x_styles(zip), date_1904 })
}

fn x_string(element: &El) -> String {
    let mut value = String::new();
    for child in element.els() {
        let text = match child.local() {
            "t" => Some(child),
            "r" => child.kid("t"),
            _ => None,
        };
        if let Some(text) = text {
            value.push_str(&text.text());
        }
    }
    value
}

/// Фактические строки листов для импорта. Формулы читаются по сохранённому
/// значению, числа сохраняют точность, даты учитывают систему дат книги.
pub(super) fn xlsx_table_rows(bytes: &[u8]) -> Result<Vec<(String, Vec<Vec<String>>)>, String> {
    xlsx_table_rows_with_formulas(bytes, |_, _, _, _, _| None)
}

/// Формулы без вычисления, с координатами в возвращаемых строках (не на листе).
pub(super) fn xlsx_table_rows_with_formulas(
    bytes: &[u8], mut formula: impl FnMut(&str, usize, usize, &str, &str) -> Option<&'static str>,
) -> Result<Vec<(String, Vec<Vec<String>>)>, String> {
    xlsx_table_rows_with_styles(bytes, &mut formula, |_,_,_,_,_,_| {})
}

/// Cell callback receives compact row index (same as the formula callback), actual
/// spreadsheet row, zero-based column, displayed value and direct fill as #RRGGBB.
pub(super) fn xlsx_table_rows_with_styles(
    bytes: &[u8], mut formula: impl FnMut(&str, usize, usize, &str, &str) -> Option<&'static str>,
    mut style: impl FnMut(&str, usize, usize, usize, &str, &str),
) -> Result<Vec<(String, Vec<Vec<String>>)>, String> {
    const MAX_CELLS: usize = 1_000_000;
    const MAX_TEXT_BYTES: usize = 64 << 20;
    let zip = ZipArchive::open(bytes)?;
    let book = x_book(&zip)?;
    let mut sheets = Vec::new();
    let mut remaining_cells = MAX_CELLS;
    let mut remaining_bytes = MAX_TEXT_BYTES;
    for (name, path, _) in &book.sheets {
        let xml = zip.read_string(path).ok_or_else(|| format!("Не удалось прочитать лист «{}»", name))?;
        let tree = checked_tree(&xml)?;
        let mut rows = Vec::new();
        if let Some(data) = tree.path(&["worksheet", "sheetData"]) {
            let mut last_row = 0usize;
            for row in data.kids_named("row") {
                let row_attr = row.attr("r");
                let row_number = match row_attr.as_deref() {
                    Some(r) => r.parse::<usize>().ok(),
                    None => row.kid("c").and_then(|c| c.attr("r")).and_then(|r| cell_pos(&r)).map(|(_, r)| r)
                        .or_else(|| last_row.checked_add(1)),
                }.filter(|n| (1..=1_048_576).contains(n) && *n > last_row)
                    .ok_or_else(|| format!("Неверный номер строки на листе «{}»", name))?;
                last_row = row_number;
                let mut values = Vec::new();
                let mut next_col = 0;
                for cell in row.kids_named("c") {
                    let col = match cell.attr("r") {
                        Some(r) => cell_pos(&r).filter(|(_, rn)| *rn == row_number).map(|(col, _)| col),
                        None => Some(next_col),
                    }.filter(|col| *col < 16_384 && *col >= next_col)
                        .ok_or_else(|| format!("Неверный адрес ячейки в строке {} листа «{}»", row_number, name))?;
                    next_col = col + 1;

                    let kind = cell.attr("t").unwrap_or_default();
                    let value = if kind.is_empty() || kind == "n" {
                        let raw = cell.kid("v").map(|v| v.text()).unwrap_or_default();
                        let style = book.styles.get(cell.num("s") as usize);
                        match (raw.trim().parse::<f64>(), style) {
                            (Ok(n), Some(style)) if style.fmt == "date" =>
                                serial_date(n + if book.date_1904 { 1462.0 } else { 0.0 }, false),
                            _ => raw,
                        }
                    } else if kind == "d" {
                        cell.kid("v").map(|v| v.text().split('T').next().unwrap_or("").to_string()).unwrap_or_default()
                    } else {
                        x_display(cell, &book).0
                    };
                    let value = value.trim();
                    // Некоторые редакторы очищают кэш всех формул при сохранении.
                    // Импортёр может восстановить только свой точный шаблон.
                    let cached = cell.kid("f").and_then(|f| formula(name, rows.len(), col, &f.text(), value));
                    let value = cached.unwrap_or(value);
                    if value.is_empty() {
                        continue;
                    }
                    style(name,rows.len(),row_number,col,value,book.styles.get(cell.num("s") as usize).map_or("",|s| &s.bg));
                    remaining_cells = remaining_cells.checked_sub(next_col - values.len())
                        .ok_or("В книге слишком много ячеек для импорта журнала")?;
                    remaining_bytes = remaining_bytes.checked_sub(value.len())
                        .ok_or("В книге слишком много текста для импорта журнала")?;
                    values.resize_with(next_col - 1, String::new);
                    values.push(value.to_owned());
                }
                if !values.is_empty() {
                    rows.push(values);
                }
            }
        }
        sheets.push((name.clone(), rows));
    }
    Ok(sheets)
}

fn x_display(c: &El, book: &XBook) -> (String, String, bool) {
    // (видимое значение, значение для правки, общая формула без текста)
    let t = c.attr("t").unwrap_or_default();
    let v = c.kid("v").map(|x| x.text()).unwrap_or_default();
    let st = book.styles.get(c.num("s") as usize).cloned().unwrap_or_default();
    let f = c.kid("f");
    let ftext = f.map(|x| x.text()).unwrap_or_default();
    let shared_dep = f.map(|x| ftext.is_empty() && x.attr("t").as_deref() == Some("shared")).unwrap_or(false);
    let shown = match t.as_str() {
        "s" => book.shared.get(v.trim().parse::<usize>().unwrap_or(usize::MAX)).cloned().unwrap_or_default(),
        "inlineStr" => c.kid("is").map(x_string).unwrap_or_default(),
        "b" if v.trim().is_empty() => String::new(),
        "b" => if v.trim() == "1" { "ИСТИНА".into() } else { "ЛОЖЬ".into() },
        "e" | "str" => v.clone(),
        _ => match v.trim().parse::<f64>() {
            Ok(n) => match st.fmt.as_str() {
                "date" => serial_date(n, st.time),
                "percent" => format!("{}%", fmt_num(n * 100.0, st.dec, false)),
                "num" => fmt_num(n, st.dec, st.thousands),
                _ => general(n),
            },
            Err(_) => v.clone(),
        },
    };
    let raw = if !ftext.is_empty() {
        format!("={}", super::office::formula_ru(&ftext))
    } else if t.is_empty() || t == "n" {
        match v.trim().parse::<f64>() {
            Ok(n) if st.fmt == "date" => serial_date(n, st.time),
            Ok(n) if st.fmt == "percent" => format!("{}%", general(n * 100.0)),
            Ok(n) => general(n),
            Err(_) => v,
        }
    } else {
        shown.clone()
    };
    (shown, raw, shared_dep)
}

/// Диаграмма для просмотра: вид, заголовок, ряды (подписи и значения из кэша диаграммы).
pub fn chart_model(xml: &str) -> Json {
    let t = tree(xml);
    let Some(ch) = t.deep("chart") else { return Json::Null };
    let title = ch.kid("title").map(|x| {
        let mut ts = Vec::new();
        x.all("t", &mut ts);
        ts.iter().map(|e| e.text()).collect::<Vec<_>>().join("")
    }).unwrap_or_default();
    let Some(pa) = ch.kid("plotArea") else { return Json::Null };
    let pts = |e: Option<&El>| -> Vec<(usize, String)> {
        let mut out = Vec::new();
        if let Some(e) = e {
            let mut v = Vec::new();
            e.all("pt", &mut v);
            for p in v {
                out.push((p.num("idx") as usize, p.kid("v").map(|x| x.text()).unwrap_or_default()));
            }
        }
        out.sort_by_key(|x| x.0);
        out
    };
    let mut kind = String::new();
    let mut series = Vec::new();
    for c in pa.els() {
        let l = c.local();
        if !l.ends_with("Chart") {
            continue;
        }
        let k = match l {
            "barChart" | "bar3DChart" => if c.kid("barDir").and_then(|b| b.attr("val")).as_deref() == Some("bar") { "hbar" } else { "bar" },
            "lineChart" | "line3DChart" | "stockChart" => "line",
            "pieChart" | "pie3DChart" | "ofPieChart" => "pie",
            "doughnutChart" => "doughnut",
            "areaChart" | "area3DChart" => "area",
            "scatterChart" | "bubbleChart" => "scatter",
            "radarChart" => "line",
            _ => "bar",
        };
        if kind.is_empty() {
            kind = k.to_string();
        }
        for ser in c.kids_named("ser") {
            let name = ser.kid("tx").map(|x| {
                let mut v = Vec::new();
                x.all("v", &mut v);
                if v.is_empty() {
                    x.all("t", &mut v);
                }
                v.iter().map(|e| e.text()).collect::<Vec<_>>().join(" ")
            }).unwrap_or_default();
            let cats = pts(ser.kid("cat").or_else(|| ser.kid("xVal")));
            let vals = pts(ser.kid("val").or_else(|| ser.kid("yVal")));
            let n = vals.iter().map(|x| x.0 + 1).max().unwrap_or(0).max(cats.iter().map(|x| x.0 + 1).max().unwrap_or(0)).min(500);
            let mut cv = vec![String::new(); n];
            for (i, v) in cats {
                if i < n {
                    cv[i] = v;
                }
            }
            let mut vv: Vec<Json> = vec![Json::Null; n];
            for (i, v) in vals {
                if i < n {
                    if let Ok(x) = v.trim().parse::<f64>() {
                        vv[i] = Json::Num(x);
                    }
                }
            }
            // ссылки на ячейки: если в файле нет сохранённых значений (так пишут некоторые программы), их подставит просмотр листа
            let f_of = |e: Option<&El>| e.and_then(|x| x.deep("f")).map(|f| f.text()).unwrap_or_default();
            let mut sj = Json::obj().with("name", name).with("cats", cv).with("vals", Json::Arr(vv)).with("kind", k);
            let refs = (f_of(ser.kid("tx")), f_of(ser.kid("cat").or_else(|| ser.kid("xVal"))), f_of(ser.kid("val").or_else(|| ser.kid("yVal"))));
            if !refs.0.is_empty() || !refs.1.is_empty() || !refs.2.is_empty() {
                sj.set("ref", Json::obj().with("name", refs.0).with("cats", refs.1).with("vals", refs.2));
            }
            series.push(sj);
        }
    }
    if series.is_empty() {
        return Json::Null;
    }
    Json::obj().with("type", if kind.is_empty() { "bar".to_string() } else { kind }).with("title", title).with("series", Json::Arr(series))
}

/// SmartArt для просмотра: узлы по порядку с уровнем вложенности.
pub fn smartart_model(data_xml: &str) -> Json {
    let txt = super::office::smartart_text(data_xml);
    let items: Vec<Json> = txt
        .lines()
        .filter_map(|l| {
            let l = l.trim_end();
            if !l.starts_with(['•', '◦']) {
                return None; // заголовок «Схема SmartArt:»
            }
            let d = l.chars().take_while(|c| *c == '◦').count();
            let t = l.trim_start_matches(['•', '◦']).trim();
            if t.is_empty() { None } else { Some(Json::obj().with("t", t).with("d", d as i64)) }
        })
        .collect();
    if items.is_empty() { Json::Null } else { Json::obj().with("items", Json::Arr(items)) }
}

/// Рисунки, диаграммы и надписи листа Excel: якорь (столбец/строка + сдвиг в пикселях) и содержимое.
fn xlsx_drawings(zip: &ZipArchive, sheet_path: &str, media: &mut Media) -> Vec<Json> {
    let (dir, file) = sheet_path.rsplit_once('/').unwrap_or(("", sheet_path));
    let srels = rels(zip, &format!("{}/_rels/{}.rels", dir, file));
    let Some(xml) = zip.read_string(sheet_path) else { return vec![] };
    let t = tree(&xml);
    let Some(ws) = t.kid("worksheet") else { return vec![] };
    let mut out = Vec::new();
    for d in ws.kids_named("drawing") {
        let Some(target) = d.attr("r:id").and_then(|id| srels.get(&id).cloned()) else { continue };
        let dpath = resolve(dir, &target);
        let Some(dxml) = zip.read_string(&dpath) else { continue };
        let (ddir, dfile) = dpath.rsplit_once('/').unwrap_or(("", &dpath));
        let drels = rels(zip, &format!("{}/_rels/{}.rels", ddir, dfile));
        let dt = tree(&dxml);
        let Some(root) = dt.els().next() else { continue };
        let emu = |v: f64| (v / 9525.0).round();
        for a in root.els() {
            let anchor = a.local();
            if !anchor.ends_with("Anchor") {
                continue;
            }
            let pos = |e: Option<&El>| e.map(|f| {
                let g = |k: &str| f.kid(k).map(|x| x.text().trim().parse::<f64>().unwrap_or(0.0)).unwrap_or(0.0);
                Json::obj().with("c", g("col")).with("co", emu(g("colOff"))).with("r", g("row")).with("ro", emu(g("rowOff")))
            });
            let from = pos(a.kid("from"));
            let to = pos(a.kid("to"));
            let ext = a.kid("ext").map(|e| Json::obj().with("w", emu(e.num("cx"))).with("h", emu(e.num("cy"))));
            if from.is_none() {
                continue;
            }
            let mut item = Json::obj().with("from", from.unwrap_or(Json::Null)).with("to", to.unwrap_or(Json::Null)).with("ext", ext.unwrap_or(Json::Null));
            // содержимое: картинка, диаграмма, надпись (в группе — первое найденное)
            if let Some(id) = a.deep("blip").and_then(|b| b.attr("r:embed")) {
                if let Some(tg) = drels.get(&id) {
                    let ip = resolve(ddir, tg);
                    item.set("kind", "img");
                    item.set("src", media.url(&ip));
                    item.set("name", super::core::file_name(&ip).as_str());
                }
            } else if let Some(id) = a.deep("chart").and_then(|c| c.attr("r:id")) {
                if let Some(tg) = drels.get(&id) {
                    let cp = resolve(ddir, tg);
                    item.set("kind", "chart");
                    item.set("chart", zip.read_string(&cp).map(|x| chart_model(&x)).unwrap_or(Json::Null));
                }
            } else {
                let mut ts = Vec::new();
                a.all("t", &mut ts);
                let text = ts.iter().map(|e| e.text()).collect::<Vec<_>>().join(" ");
                if text.trim().is_empty() {
                    continue;
                }
                item.set("kind", "text");
                item.set("text", text.trim());
            }
            if item.get("kind").is_null() {
                continue;
            }
            out.push(item);
            if out.len() >= 60 {
                return out;
            }
        }
    }
    out
}

/// Сдвинуть относительные ссылки формулы (A1, $A1, A$1; не $A$1) на `dr` строк и `dc` столбцов —
/// как при протягивании в Excel. Строки в кавычках и имена функций («LOG10(») не трогаются.
pub fn shift_formula(f: &str, dr: i64, dc: i64) -> String {
    let ch: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let col_num = |s: &str| s.chars().fold(0i64, |a, c| a * 26 + (c as i64 - 'A' as i64 + 1));
    let col_name = |mut n: i64| {
        let mut s = Vec::new();
        while n > 0 {
            let r = (n - 1) % 26;
            s.push((b'A' + r as u8) as char);
            n = (n - 1) / 26;
        }
        s.iter().rev().collect::<String>()
    };
    while i < ch.len() {
        let c = ch[i];
        if c == '"' {
            // строка: до закрывающей кавычки («""» внутри — кавычка)
            out.push(c);
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    if i + 1 < ch.len() && ch[i + 1] == '"' {
                        out.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == '\'' {
            // имя листа в кавычках
            out.push(c);
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                i += 1;
                if ch[i - 1] == '\'' {
                    break;
                }
            }
            continue;
        }
        let prev_ok = i == 0 || !(ch[i - 1].is_alphanumeric() || ch[i - 1] == '_' || ch[i - 1] == '.');
        if prev_ok && (c == '$' || c.is_ascii_uppercase()) {
            // [$]БУКВЫ[$]ЦИФРЫ
            let mut j = i;
            let abs_c = ch[j] == '$';
            if abs_c {
                j += 1;
            }
            let cs = j;
            while j < ch.len() && ch[j].is_ascii_uppercase() && j - cs < 3 {
                j += 1;
            }
            let ce = j;
            let abs_r = j < ch.len() && ch[j] == '$';
            if abs_r {
                j += 1;
            }
            let rs = j;
            while j < ch.len() && ch[j].is_ascii_digit() && j - rs < 7 {
                j += 1;
            }
            let re = j;
            let next_ok = j >= ch.len() || !(ch[j].is_alphanumeric() || ch[j] == '_' || ch[j] == '(' || ch[j] == '!');
            if ce > cs && re > rs && next_ok {
                let col: String = ch[cs..ce].iter().collect();
                let row: i64 = ch[rs..re].iter().collect::<String>().parse().unwrap_or(1);
                let nc = if abs_c { col_num(&col) } else { (col_num(&col) + dc).max(1) };
                let nr = if abs_r { row } else { (row + dr).max(1) };
                out.push_str(&format!("{}{}{}{}", if abs_c { "$" } else { "" }, col_name(nc), if abs_r { "$" } else { "" }, nr));
                i = j;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn xlsx_model(bytes: &[u8]) -> Result<Json, String> {
    let zip = ZipArchive::open(bytes)?;
    let book = x_book(&zip)?;
    let mut media = Media { zip: &zip, budget: 30_000_000, cache: HashMap::new() };
    let mut sheets = Vec::new();
    // В т. ч. развёрнутые общие строки/формулы. Не сравниваем молча урезанные значения.
    let mut text_left = 64usize << 20;
    let mut cells_left = 1_000_000usize;
    for (name, path, hidden) in &book.sheets {
        let Some(xml) = zip.read_string(path) else { continue };
        let t = checked_tree(&xml)?;
        let Some(ws) = t.kid("worksheet") else { continue };
        let mut widths: HashMap<usize, f64> = HashMap::new();
        let def_w = ws.kid("sheetFormatPr").map(|f| f.num("defaultColWidth")).filter(|w| *w > 0.0).unwrap_or(8.43);
        if let Some(cols) = ws.kid("cols") {
            for c in cols.kids_named("col") {
                let (a, b) = (c.num("min") as usize, c.num("max") as usize);
                let hidden = c.attr("hidden").map(|v| v == "1" || v == "true").unwrap_or(false);
                let w = if hidden { 0.0 } else { c.num("width") };
                for k in a.max(1)..=b.min(X_MAX_COLS) {
                    widths.insert(k - 1, w);
                }
            }
        }
        // Json::set делает линейный поиск; на плотном листе это квадратичное время.
        let mut cells = std::collections::BTreeMap::new();
        let mut heights = Json::obj();
        let mut arrays = Vec::new();
        let (mut max_r, mut max_c) = (0usize, 0usize);
        let mut truncated = false;
        // общие формулы (Excel хранит текст только у первой ячейки): номер → (столбец, строка, текст)
        let mut shared_f: HashMap<String, (usize, usize, String)> = HashMap::new();
        if let Some(sd) = ws.kid("sheetData") {
            for row in sd.kids_named("row") {
                for c in row.kids_named("c") {
                    if let Some(f) = c.kid("f") {
                        let txt = f.text();
                        if matches!(f.attr("t").as_deref(), Some("array" | "dataTable")) {
                            if let Some(area) = f.attr("ref") {
                                arrays.push(Json::Str(area));
                            }
                        }
                        if f.attr("t").as_deref() == Some("shared") && !txt.is_empty() {
                            if let (Some(si), Some((ci, ri))) = (f.attr("si"), cell_pos(&c.attr("r").unwrap_or_default())) {
                                shared_f.insert(si, (ci, ri, txt));
                            }
                        }
                    }
                }
            }
        }
        if let Some(sd) = ws.kid("sheetData") {
            for row in sd.kids_named("row") {
                let rn = row.num("r") as usize;
                if rn > X_MAX_ROWS {
                    truncated = true;
                    continue;
                }
                if row.attr("ht").is_some() && row.attr("customHeight").is_some() {
                    heights.set(&rn.to_string(), (row.num("ht") * 1.333).round());
                }
                if row.attr("hidden").map(|v| v == "1" || v == "true").unwrap_or(false) {
                    heights.set(&rn.to_string(), 0.0);
                }
                for c in row.kids_named("c") {
                    let r = c.attr("r").unwrap_or_default();
                    let Some((ci, ri)) = cell_pos(&r) else { continue };
                    if ci >= X_MAX_COLS || ri > X_MAX_ROWS {
                        truncated = true;
                        continue;
                    }
                    let (shown, mut raw, sh) = x_display(c, &book);
                    if sh {
                        // формула «протянута» из первой ячейки: сдвигаем её ссылки, как Excel
                        if let Some((mc, mr, txt)) = c.kid("f").and_then(|f| f.attr("si")).and_then(|si| shared_f.get(&si)) {
                            let moved = shift_formula(txt, ri as i64 - *mr as i64, ci as i64 - *mc as i64);
                            raw = format!("={}", super::office::formula_ru(&moved));
                        }
                    }
                    let s = c.num("s");
                    if shown.is_empty() && raw.is_empty() && s == 0.0 && c.kid("f").is_none() {
                        continue;
                    }
                    cells_left = cells_left.checked_sub(1).ok_or("Слишком много ячеек для просмотра")?;
                    text_left = text_left.checked_sub(shown.len() + raw.len()).ok_or("Слишком много текста для просмотра Excel")?;
                    // Отображение может округлять число, а строка «42» не равна числу 42.
                    // num — исходное число/кэш, не результат пересчёта и не текст для записи.
                    let mut j = Json::obj().with("v", shown);
                    match c.attr("t").as_deref() {
                        None | Some("n") => {
                            if let Some(v) = c.kid("v").and_then(|v| v.text().trim().parse::<f64>().ok()).filter(|v| v.is_finite()) {
                                j.set("num", v);
                            }
                        }
                        Some("b") => j.set("valueType", "boolean"),
                        Some("e") => j.set("valueType", "error"),
                        Some("d") => j.set("valueType", "date"),
                        _ => j.set("valueType", "text"),
                    }
                    j.set("raw", raw);
                    if s > 0.0 {
                        j.set("s", s);
                    }
                    if sh {
                        j.set("shared", true);
                    }
                    if c.kid("f").is_some() {
                        j.set("f", true);
                    }
                    if cells.insert(r.to_ascii_uppercase(), j).is_some() {
                        return Err(format!("Повтор адреса {r} на листе «{name}»"));
                    }
                    max_r = max_r.max(ri);
                    max_c = max_c.max(ci + 1);
                }
            }
        }
        let mut merges = Vec::new();
        if let Some(m) = ws.kid("mergeCells") {
            for mc in m.kids_named("mergeCell") {
                merges.push(Json::Str(mc.attr("ref").unwrap_or_default()));
            }
        }
        let freeze = ws.path(&["sheetViews", "sheetView", "pane"]).map(|p| Json::obj().with("x", p.num("xSplit")).with("y", p.num("ySplit"))).unwrap_or(Json::Null);
        let ncols = (max_c + 3).max(8).min(X_MAX_COLS);
        let w: Vec<Json> = (0..ncols).map(|i| Json::Num((widths.get(&i).copied().unwrap_or(def_w) * 7.0 + 5.0).round())).collect();
        sheets.push(
            Json::obj()
                .with("name", name.as_str())
                .with("hidden", *hidden)
                .with("rows", (max_r + 10).max(20).min(X_MAX_ROWS))
                .with("cols", ncols)
                .with("widths", Json::Arr(w))
                .with("heights", heights)
                .with("cells", Json::Obj(cells.into_iter().collect()))
                .with("arrays", Json::Arr(arrays))
                .with("merges", Json::Arr(merges))
                .with("freeze", freeze)
                .with("drawings", Json::Arr(xlsx_drawings(&zip, path, &mut media)))
                .with("truncated", truncated),
        );
    }
    let styles: Vec<Json> = book
        .styles
        .iter()
        .map(|s| {
            let mut j = Json::obj();
            if s.b {
                j.set("b", true);
            }
            if s.i {
                j.set("i", true);
            }
            if !s.color.is_empty() {
                j.set("color", s.color.as_str());
            }
            if !s.bg.is_empty() {
                j.set("bg", s.bg.as_str());
            }
            if !s.align.is_empty() {
                j.set("align", s.align.as_str());
            }
            if s.wrap {
                j.set("wrap", true);
            }
            if !s.fmt.is_empty() {
                j.set("fmt", s.fmt.as_str());
            }
            j
        })
        .collect();
    Ok(Json::obj().with("kind", "xlsx").with("sheets", Json::Arr(sheets)).with("styles", Json::Arr(styles)))
}

/// Ячейка заново: значение как ввёл человек («=СУММ(A1:A3)», «12,5», «25%», «01.09.2026», текст).
fn x_cell(r: &str, s: Option<String>, val: &str, styles: &[XStyle]) -> String {
    let sa = s.as_ref().map(|x| format!(" s=\"{}\"", x)).unwrap_or_default();
    let v = val.trim_end_matches(['\r', '\n']);
    if v.trim().is_empty() {
        return if s.is_some() { format!("<c r=\"{}\"{}/>", r, sa) } else { String::new() };
    }
    if let Some(f) = v.strip_prefix('=') {
        return format!("<c r=\"{}\"{}><f>{}</f></c>", r, sa, esc(&formula_en(f.trim())));
    }
    let st = s.as_ref().and_then(|x| x.parse::<usize>().ok()).and_then(|i| styles.get(i)).cloned().unwrap_or_default();
    if st.fmt != "text" {
        let t = v.trim().replace(['\u{a0}', ' '], "");
        let (num, pct) = match t.strip_suffix('%') {
            Some(x) => (x.replace(',', "."), true),
            None => (t.replace(',', "."), false),
        };
        if !num.is_empty() && num.parse::<f64>().is_ok() && num.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E' || c == '+') {
            let n: f64 = num.parse().unwrap();
            let n = if pct { n / 100.0 } else { n };
            return format!("<c r=\"{}\"{}><v>{}</v></c>", r, sa, n);
        }
        if st.fmt == "date" {
            if let Some(d) = date_serial(v) {
                return format!("<c r=\"{}\"{}><v>{}</v></c>", r, sa, d);
            }
        }
    }
    format!("<c r=\"{}\"{} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", r, sa, esc(v))
}

fn drop_attr(open: &str, key: &str) -> String {
    let pat = format!(" {}=\"", key);
    match open.find(&pat) {
        Some(a) => {
            let rest = &open[a + pat.len()..];
            match rest.find('"') {
                Some(b) => format!("{}{}", &open[..a], &rest[b + 1..]),
                None => open.to_string(),
            }
        }
        None => open.to_string(),
    }
}

fn xlsx_sheet_save(xml: &str, cells: &Json, styles: &[XStyle]) -> Result<String, String> {
    let t = checked_tree(xml)?;
    let Some(ws) = t.kid("worksheet") else { return Ok(xml.to_string()) };
    let Some(sd) = ws.kid("sheetData") else { return Ok(xml.to_string()) };
    // правки по строкам: строка → [(столбец, адрес, значение)]
    let mut by_row: std::collections::BTreeMap<usize, Vec<(usize, String, String)>> = std::collections::BTreeMap::new();
    if let Json::Obj(m) = cells {
        for (r, v) in m {
            if let Some((c, row)) = cell_pos(r) {
                by_row.entry(row).or_default().push((c, r.to_ascii_uppercase(), v.str_or("")));
            }
        }
    }
    let rows: Vec<&El> = sd.kids_named("row").collect();
    let mut parts: Vec<(usize, usize, String)> = Vec::new();
    let mut new_rows: Vec<(usize, String)> = Vec::new();
    for (rn, mut edits) in by_row {
        edits.sort_by_key(|e| e.0);
        match rows.iter().find(|r| r.num("r") as usize == rn) {
            Some(row) => {
                let open = if row.self_closing { format!("{}>", xml[row.start..row.open_end].trim_end_matches("/>").trim_end_matches('>')) } else { xml[row.start..row.open_end].to_string() };
                let mut body = String::new();
                let mut ei = 0;
                for c in row.kids_named("c") {
                    let col = c.attr("r").and_then(|r| cell_pos(&r)).map(|x| x.0).unwrap_or(usize::MAX);
                    while ei < edits.len() && edits[ei].0 < col {
                        body.push_str(&x_cell(&edits[ei].1, None, &edits[ei].2, styles));
                        ei += 1;
                    }
                    if ei < edits.len() && edits[ei].0 == col {
                        body.push_str(&x_cell(&edits[ei].1, c.attr("s"), &edits[ei].2, styles));
                        ei += 1;
                    } else {
                        body.push_str(&xml[c.start..c.end]);
                    }
                }
                while ei < edits.len() {
                    body.push_str(&x_cell(&edits[ei].1, row.attr("s").filter(|_| row.attr("customFormat").is_some()), &edits[ei].2, styles));
                    ei += 1;
                }
                parts.push((row.start, row.end, format!("{}{}</row>", drop_attr(&open, "spans"), body)));
            }
            None => {
                let body: String = edits.iter().map(|e| x_cell(&e.1, None, &e.2, styles)).collect();
                if !body.is_empty() {
                    new_rows.push((rn, format!("<row r=\"{}\">{}</row>", rn, body)));
                }
            }
        }
    }
    // новые строки — перед первой строкой с бо́льшим номером, иначе в конец sheetData
    let mut inserts: HashMap<usize, String> = HashMap::new();
    for (rn, s) in new_rows {
        let at = rows.iter().find(|r| r.num("r") as usize > rn).map(|r| r.start);
        let pos = match at {
            Some(p) => p,
            None => {
                if sd.self_closing {
                    usize::MAX
                } else {
                    sd.end - "</sheetData>".len().min(sd.end - sd.start)
                }
            }
        };
        inserts.entry(pos).or_default().push_str(&s);
    }
    for (pos, s) in inserts {
        if pos == usize::MAX {
            parts.push((sd.start, sd.end, format!("<sheetData>{}</sheetData>", s)));
        } else {
            // закрывающий тег sheetData может быть с префиксом — ищем «</» перед концом
            let p = if pos == sd.end - "</sheetData>".len().min(sd.end - sd.start) { xml[..sd.end].rfind("</").unwrap_or(pos) } else { pos };
            parts.push((p, p, s));
        }
    }
    Ok(splice(xml, parts))
}

pub fn xlsx_save(bytes: &[u8], edits: &Json) -> Result<Vec<u8>, String> {
    let zip = ZipArchive::open(bytes)?;
    let book = x_book(&zip)?;
    let mut ch: HashMap<String, Vec<u8>> = HashMap::new();
    for e in edits.as_arr() {
        let i = e.get("sheet").f64_or(-1.0);
        if i < 0.0 {
            continue;
        }
        let Some((_, path, _)) = book.sheets.get(i as usize) else { continue };
        let Some(xml) = zip.read_string(path) else { continue };
        ch.insert(path.clone(), xlsx_sheet_save(&xml, &e.get("cells"), &book.styles)?.into_bytes());
    }
    if ch.is_empty() {
        return Ok(bytes.to_vec());
    }
    // пересчитать формулы при открытии; цепочка вычислений устарела — убрать
    if let Some(wb) = zip.read_string("xl/workbook.xml") {
        let new = if let Some(a) = wb.find("<calcPr") {
            let end = a + wb[a..].find('>').unwrap_or(0);
            let tag = &wb[a..end];
            if tag.contains("fullCalcOnLoad") {
                wb.clone()
            } else {
                let ins = if tag.ends_with('/') { end - 1 } else { end };
                format!("{} fullCalcOnLoad=\"1\"{}", &wb[..ins], &wb[ins..])
            }
        } else if let Some(a) = wb.find("</definedNames>") {
            let p = a + "</definedNames>".len();
            format!("{}<calcPr fullCalcOnLoad=\"1\"/>{}", &wb[..p], &wb[p..])
        } else if let Some(a) = wb.find("</sheets>") {
            let p = a + "</sheets>".len();
            format!("{}<calcPr fullCalcOnLoad=\"1\"/>{}", &wb[..p], &wb[p..])
        } else {
            wb.clone()
        };
        ch.insert("xl/workbook.xml".into(), new.into_bytes());
    }
    let mut drop = Vec::new();
    if zip.names().iter().any(|n| *n == "xl/calcChain.xml") {
        drop.push("xl/calcChain.xml".to_string());
        if let Some(r) = zip.read_string("xl/_rels/workbook.xml.rels") {
            let t = tree(&r);
            let mut list = Vec::new();
            t.all("Relationship", &mut list);
            let parts: Vec<(usize, usize, String)> = list.iter().filter(|e| e.attr("Target").map(|x| x.contains("calcChain")).unwrap_or(false)).map(|e| (e.start, e.end, String::new())).collect();
            ch.insert("xl/_rels/workbook.xml.rels".into(), splice(&r, parts).into_bytes());
        }
        if let Some(ct) = zip.read_string("[Content_Types].xml") {
            let t = tree(&ct);
            let mut list = Vec::new();
            t.all("Override", &mut list);
            let parts: Vec<(usize, usize, String)> = list.iter().filter(|e| e.attr("PartName").map(|x| x.contains("calcChain")).unwrap_or(false)).map(|e| (e.start, e.end, String::new())).collect();
            ch.insert("[Content_Types].xml".into(), splice(&ct, parts).into_bytes());
        }
    }
    Ok(repack(&zip, &ch, &drop))
}

// ------------------------------------------------------------------ PowerPoint

#[path = "docview/ppt_design.rs"]
mod ppt_design;
#[path = "docview/ppt_geometry.rs"]
mod ppt_geometry;
#[path = "docview/ppt_objects.rs"]
pub(super) mod ppt_objects;
pub(super) mod ppt_namespaces;

#[derive(Clone, Copy)]
struct Xf {
    sx: f64,
    sy: f64,
    dx: f64,
    dy: f64,
}

fn xfrm_of(e: &El) -> Option<(f64, f64, f64, f64)> {
    let x = e.kid("xfrm").or_else(|| e.kid("spPr").and_then(|s| s.kid("xfrm"))).or_else(|| e.kid("grpSpPr").and_then(|s| s.kid("xfrm")))?;
    let off = x.kid("off")?;
    let ext = x.kid("ext")?;
    Some((off.num("x"), off.num("y"), ext.num("cx"), ext.num("cy")))
}

fn ph_of(sp: &El) -> Option<(String, String)> {
    let nv = sp.els().find(|e| e.local().starts_with("nv"))?;
    let ph = nv.kid("nvPr")?.kid("ph")?;
    Some((ph.attr("type").unwrap_or_else(|| "body".into()), ph.attr("idx").unwrap_or_default()))
}

fn ph_norm(t: &str) -> &str {
    match t {
        "ctrTitle" => "title",
        "subTitle" | "obj" => "body",
        x => x,
    }
}

struct PCtx<'a> {
    pi: HashMap<usize, usize>,
    rels: HashMap<String, String>,
    dir: String,
    layout: &'a El,
    master: &'a El,
    theme: &'a El,
    defaults: Option<&'a El>,
    theme_path: String,
    colors: HashMap<String, String>,
    template: bool,
    group_fill: Json,
    object_budget: usize,
    media: Media<'a>,
    cw: f64,
    ch: f64,
}

fn a_paras(ctx: &PCtx, body: &El, def_sz: f64, ptype:&str, chain:&[&El]) -> Vec<Json> {
    let bp=body.kid("bodyPr");
    let scale = bp.and_then(|b| b.kid("normAutofit")).and_then(|n| n.attr("fontScale")).and_then(|v| v.parse::<f64>().ok()).map(|v| (v / 100000.0).clamp(0.01, 1.0)).unwrap_or(1.0);
    let category=match ph_norm(ptype){"body"=>"bodyStyle","title"=>"titleStyle",_=>"otherStyle"};
    let master=ctx.master.deep("txStyles").and_then(|m|m.kid(category));
    let mut out = Vec::new();
    for p in body.kids_named("p") {
        let ppr=p.kid("pPr");
        let level=ppr.map(|v|v.num("lvl") as usize).unwrap_or(0).min(8);
        let tag=format!("lvl{}pPr",level+1);
        let mut props:Vec<(&El,bool)>=Vec::new();
        for list in [ctx.defaults,master].into_iter().flatten(){
            for pr in [list.kid("defPPr"),list.kid(&tag)].into_iter().flatten(){props.push((pr,false));}
        }
        let mut inherited=Json::obj();
        for sp in chain {
            if let Some(fr)=sp.path(&["style","fontRef"]) {props.push((fr,true));}
            if let Some(list)=sp.path(&["txBody","lstStyle"]){for pr in [list.kid("defPPr"),list.kid(&tag)].into_iter().flatten(){props.push((pr,false));}}
        }
        if chain.is_empty(){if let Some(list)=body.kid("lstStyle"){for pr in [list.kid("defPPr"),list.kid(&tag)].into_iter().flatten(){props.push((pr,false));}}}
        if let Some(pr)=ppr{props.push((pr,false));}
        let mut j=Json::obj().with("pi",ctx.pi.get(&p.start).copied().filter(|_|!ctx.template).map(|x|x as f64).unwrap_or(-1.0)).with("lvl",level as i64);
        for (pr,fontref) in props {
            if fontref{
                if let Some(c)=dml_color(Some(pr),&ctx.colors){inherited.set("color",c);}
                let family=if pr.attr("idx").as_deref()==Some("major"){"+mj-lt"}else{"+mn-lt"};
                inherited.set("font",ppt_design::tx_font(ctx.theme,family));continue
            }
            if let Some(a)=pr.attr("algn"){j.set("align",match a.as_str(){"ctr"=>"center","r"=>"right","just"|"dist"=>"justify",_=>"left"});}
            if let Some(b)=pr.kid("buChar"){j.set("list",b.attr("char").unwrap_or_else(||"•".into()));}
            if pr.kid("buAutoNum").is_some(){j.set("list","1.");}
            if pr.kid("buNone").is_some(){j.remove("list");}
            if let Some(rpr)=pr.kid("defRPr"){ppt_design::text_props(&mut inherited,rpr,ctx,scale);}
        }
        let mut runs=Vec::new();let mut ri=0;let mut locked=ctx.template;
        for k in p.els(){
            match k.local(){
              "r"|"fld"=>{
                  let field=k.local()=="fld";locked|=field;
                  let mut r=inherited.clone().with("r",if field{-1}else{ri}).with("t",k.kid("t").map(El::text).unwrap_or_default());
                  if !field{ri+=1;}
                  if let Some(rp)=k.kid("rPr"){ppt_design::text_props(&mut r,rp,ctx,scale);}
                  runs.push(r);
              }
              "br"=>runs.push(Json::obj().with("r",-1).with("t","\n")),
              _=>{}
            }
        }
        j.set("sz",inherited.get("sz").f64_or(def_sz*scale));
        j.set("runs",Json::Arr(runs)); if locked{j.set("locked",true);} out.push(j);
    }
    out
}

fn p_shapes(ctx: &mut PCtx, tree_el: &El, xf: Xf, out: &mut Vec<Json>) {
    let pos = |x: f64, y: f64, w: f64, h: f64, ctx: &PCtx| -> Json {
        Json::obj()
            .with("x", ((x * xf.sx + xf.dx) / ctx.cw * 10000.0).round() / 100.0)
            .with("y", ((y * xf.sy + xf.dy) / ctx.ch * 10000.0).round() / 100.0)
            .with("w", (w * xf.sx / ctx.cw * 10000.0).round() / 100.0)
            .with("h", (h * xf.sy / ctx.ch * 10000.0).round() / 100.0)
    };
    for e in tree_el.els() {
        match e.local() {
            "sp" | "cxnSp" => {
                let ph = ph_of(e);
                if ctx.template && ph.is_some(){continue}
                let lp=ph.as_ref().and_then(|p|ppt_design::placeholder(ctx.layout,p,true));
                let inherited_ph=lp.and_then(ph_of).or_else(||ph.clone());
                let mp=inherited_ph.as_ref().and_then(|p|ppt_design::placeholder(ctx.master,p,false));
                let chain:Vec<_>=[mp,lp,Some(e)].into_iter().flatten().collect();
                let Some((x,y,w,h))=chain.iter().rev().find_map(|s|xfrm_of(s)) else{continue};
                let mut j=pos(x,y,w,h,ctx).with("t","sp");
                if ctx.template{j.set("template",true);}
                if let Some(x)=chain.iter().rev().find(|s|s.path(&["spPr","xfrm"]).is_some()){ppt_design::transform(&mut j,x);}
                for sp in &chain {for (line,key,paint) in [(false,"fill","paint"),(true,"line","linePaint")] {
                    let p=ppt_design::shape_paint(sp,ctx,line); if !p.is_null(){
                        j.remove(key);if let Some(c)=p.get("color").as_str(){j.set(key,c);}
                        j.set(paint,p);
                    }
                }}
                // Some photographs are picture-filled AutoShapes, not p:pic.
                if let Some(fill)=e.path(&["spPr","blipFill"]) {
                    let path=fill.kid("blip").and_then(|b|b.attr("r:embed")).and_then(|id|ctx.rels.get(&id)).and_then(|t|super::office::ppt_part(&ctx.dir,t));
                    if let Some(src)=path.and_then(|p|ppt_design::raster_part(ctx.media.zip,&p,&mut ctx.media.budget)){
                        j.remove("fill");j.set("paint",Json::obj().with("image",src));
                    }
                }
                for sp in &chain {ppt_design::shape_stroke(&mut j,sp,ctx);}
                let sppr=chain.iter().rev().find_map(|s|s.kid("spPr").filter(|p|p.kid("prstGeom").or_else(||p.kid("custGeom")).is_some()));
                ppt_geometry::set(&mut j,sppr);
                if sppr.is_some_and(|p|p.kid("custGeom").is_some()){j.set("geomW",w);j.set("geomH",h);}
                if e.local()=="cxnSp"&&j.get("geom").is_null(){j.set("geom","line");}
                let ptype=inherited_ph.as_ref().map(|p|p.0.clone()).unwrap_or_default();
                let def = match ptype.as_str() {
                    "title" => 40.0,
                    "ctrTitle" => 44.0,
                    "subTitle" => 24.0,
                    "body" | "obj" => 20.0,
                    _ => 18.0,
                };
                if matches!(ptype.as_str(), "title" | "ctrTitle") {
                    j.set("ph", ptype.as_str());
                }
                if let Some(tb) = e.kid("txBody") {
                    let prop=|key:&str|chain.iter().rev().find_map(|s|s.path(&["txBody","bodyPr"]).and_then(|pr|pr.attr(key)));
                    let anchor=prop("anchor").unwrap_or_else(||if ptype.contains("itle"){"ctr".into()}else{"t".into()});
                    j.set("anchor",anchor);
                    j.set("insets",Json::Arr([("tIns",3.6),("rIns",7.2),("bIns",3.6),("lIns",7.2)].map(|(key,d)|Json::Num(prop(key).and_then(|v|v.parse::<f64>().ok()).map(|x|(x/12700.).clamp(0.,4096.)).unwrap_or(d))).to_vec()));
                    j.set("paras", Json::Arr(a_paras(ctx, tb, def, &ptype, &chain)));
                }
                out.push(j);
            }
            "pic" => {
                let Some((x, y, w, h)) = xfrm_of(e) else { continue };
                let id = e.deep("blip").and_then(|b| b.attr("r:embed"));
                let src = id.and_then(|i| ctx.rels.get(&i)).and_then(|t| super::office::ppt_part(&ctx.dir,t)).and_then(|p|ppt_design::raster_part(ctx.media.zip,&p,&mut ctx.media.budget)).unwrap_or_default();
                let mut j=pos(x,y,w,h,ctx).with("t","pic").with("src",src); ppt_design::transform(&mut j,e); out.push(j);
            }
            "graphicFrame" => {
                let Some((x, y, w, h)) = xfrm_of(e) else { continue };
                if let Some(tbl) = e.deep("tbl") {
                    let cols: Vec<Json> = tbl.kid("tblGrid").map(|g| g.kids_named("gridCol").map(|c| Json::Num(c.num("w"))).collect()).unwrap_or_default();
                    let mut rows = Vec::new();
                    for tr in tbl.kids_named("tr") {
                        let cells: Vec<Json> = tr
                            .kids_named("tc")
                            .map(|tc| {
                                let mut c = Json::obj();
                                if let Some(s) = tc.attr("gridSpan") {
                                    c.set("span", s.parse::<f64>().unwrap_or(1.0));
                                }
                                if tc.attr("hMerge").is_some() || tc.attr("vMerge").is_some() {
                                    c.set("merged", true);
                                }
                                if let Some(s) = tc.attr("rowSpan") {
                                    c.set("rspan", s.parse::<f64>().unwrap_or(1.0));
                                }
                                let fill = dml_color(tc.path(&["tcPr","solidFill"]),&ctx.colors).unwrap_or_default();
                                if !fill.is_empty() {
                                    c.set("fill", fill);
                                }
                                c.set("paras", Json::Arr(tc.kid("txBody").map(|b| a_paras(ctx, b, 14.0, "", &[])).unwrap_or_default()));
                                c
                            })
                            .collect();
                        rows.push(Json::Arr(cells));
                    }
                    out.push(pos(x, y, w, h, ctx).with("t", "tbl").with("cols", Json::Arr(cols)).with("rows", Json::Arr(rows)));
                } else {
                    let mut j=pos(x,y,w,h,ctx);
                    for (k,v) in ppt_objects::object(ctx,e).as_obj(){j.set(k,v.clone());}
                    ppt_design::transform(&mut j,e);
                    out.push(j);
                }
            }
            "grpSp" => {
                // координаты детей — в системе группы: chOff/chExt → off/ext
                let Some(gx) = e.kid("grpSpPr").and_then(|g| g.kid("xfrm")) else { continue };
                let (off, ext, choff, chext) = (gx.kid("off"), gx.kid("ext"), gx.kid("chOff"), gx.kid("chExt"));
                let (Some(off), Some(ext)) = (off, ext) else { continue };
                let (cox, coy) = choff.map(|c| (c.num("x"), c.num("y"))).unwrap_or((off.num("x"), off.num("y")));
                let (cex, cey) = chext.map(|c| (c.num("cx"), c.num("cy"))).unwrap_or((ext.num("cx"), ext.num("cy")));
                let sx = if cex > 0.0 { ext.num("cx") / cex } else { 1.0 };
                let sy = if cey > 0.0 { ext.num("cy") / cey } else { 1.0 };
                let group_paint = ppt_design::group_fill(e,ctx);
                let outer_paint = std::mem::replace(&mut ctx.group_fill,group_paint);
                // Поворот и отражения группы применяются к уже собранному содержимому.
                if gx.num("rot")!=0. || ["flipH","flipV"].iter().any(|k|matches!(gx.attr(k).as_deref(),Some("1"|"true"))) {
                    let mut group=pos(off.num("x"),off.num("y"),ext.num("cx"),ext.num("cy"),ctx).with("t","group");
                    ppt_design::transform(&mut group,e);
                    let (ow,oh)=(ctx.cw,ctx.ch);ctx.cw=cex.max(1.);ctx.ch=cey.max(1.);
                    let mut items=Vec::new();
                    p_shapes(ctx,e,Xf{sx:1.,sy:1.,dx:-cox,dy:-coy},&mut items);
                    ctx.cw=ow;ctx.ch=oh;ctx.group_fill=outer_paint;group.set("children",Json::Arr(items));out.push(group);continue;
                }
                let inner = Xf { sx: xf.sx * sx, sy: xf.sy * sy, dx: xf.dx + xf.sx * (off.num("x") - cox * sx), dy: xf.dy + xf.sy * (off.num("y") - coy * sy) };
                p_shapes(ctx, e, inner, out);
                ctx.group_fill=outer_paint;
            }
            "AlternateContent" => {
                let start=out.len();
                for c in e.kids_named("Choice") {
                    p_shapes(ctx,c,xf,out);
                    if out.len()>start { break; }
                }
                if let Some(fb)=e.kid("Fallback"){
                    if out.len()==start{p_shapes(ctx,fb,xf,out);}
                    else if out.len()==start+1 && (out[start].get("t").as_str()==Some("objectText") || (out[start].get("t").as_str()==Some("smart") && out[start].get("children").as_arr().is_empty())) {
                        // Некоторые редакторы кладут снимок/группу фигур в mc:Fallback
                        // вместо drawing.xml. Геометрия уже в системе координат слайда;
                        // семантика остаётся из Choice, альтернативные абзацы не редактируем.
                        if (fb.deep("pic").is_some() || fb.deep("sp").is_some()) && fb.deep("graphicFrame").is_none() && fb.deep("oleObj").is_none() {
                            let template=std::mem::replace(&mut ctx.template,true);
                            let mut saved=Vec::new();p_shapes(ctx,fb,xf,&mut saved);
                            ctx.template=template;
                            if !saved.is_empty() && saved.iter().all(|s| match s.get("t").as_str(){
                                Some("sp"|"group")=>true,Some("pic")=>!s.get("src").str_or("").is_empty(),_=>false
                            }){
                                let text=out[start].get("objectText").clone();
                                out[start]=if saved.len()==1 {saved.pop().unwrap()} else {Json::obj().with("t","group").with("x",0).with("y",0).with("w",100).with("h",100).with("children",saved)};
                                out[start].set("objectText",text);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

struct PDeck {
    defaults: Option<El>,
    slides: Vec<String>,
    cw: f64,
    ch: f64,
}

fn p_deck(zip: &ZipArchive) -> Result<PDeck, String> {
    let pres = zip.read_string("ppt/presentation.xml").ok_or("В файле нет ppt/presentation.xml — это не презентация")?;
    let r = super::office::ppt_rels(zip, "ppt/_rels/presentation.xml.rels");
    let t = checked_tree(&pres)?;
    let p = t.kid("presentation").ok_or("Не найдена презентация")?;
    let (cw, ch) = p.kid("sldSz").map(|s| (s.num("cx"), s.num("cy"))).unwrap_or((12192000.0, 6858000.0));
    let mut slides = Vec::new();
    if let Some(l) = p.kid("sldIdLst") {
        for s in l.kids_named("sldId") {
            if let Some(t) = s.attr("_pvSlideId").and_then(|id| r.get(&id).cloned()) {
                if let Some(path)=super::office::ppt_part("ppt",&t){slides.push(path);}
            }
        }
    }
    Ok(PDeck { defaults:p.kid("defaultTextStyle").cloned(), slides, cw: cw.max(1.0), ch: ch.max(1.0) })
}

fn rels_path(part: &str) -> (String, String) {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    (dir.to_string(), format!("{}/_rels/{}.rels", dir, file))
}

pub fn pptx_model(bytes: &[u8]) -> Result<Json, String> {
    let zip = ZipArchive::open(bytes)?;
    let deck = p_deck(&zip)?;
    let mut slides = Vec::new();
    let mut budget = 30usize << 20;
    let mut object_budget=24usize<<20;
    let mut parts=ppt_design::Parts::new();
    if deck.slides.len()>1000{return Err("Презентация: больше 1000 слайдов".into())}
    for path in &deck.slides {
        let (dir, rp) = rels_path(path);
        let r = super::office::ppt_rels(&zip, &rp);
        let layout_path=ppt_design::related(&zip,path,"slideLayout").unwrap_or_default();
        let master_path=ppt_design::related(&zip,&layout_path,"slideMaster").unwrap_or_default();
        let theme_path=ppt_design::related(&zip,&master_path,"theme").unwrap_or_default();
        let layout=parts.get(&zip,&layout_path,true)?;
        let master=parts.get(&zip,&master_path,true)?;
        let theme=parts.get(&zip,&theme_path,true)?;
        let t=parts.get(&zip,path,false)?;
        let mut ps = Vec::new();
        t.all("p", &mut ps);
        let ps: Vec<&El> = ps.into_iter().filter(|e| e.name.starts_with("a:") || e.name == "p").collect();
        let pi: HashMap<usize, usize> = ps.iter().enumerate().map(|(i, e)| (e.start, i)).collect();
        let colors=ppt_design::colors(&theme,&master,&layout,&t);
        let mut ctx=PCtx {pi:HashMap::new(),rels:HashMap::new(),dir:String::new(),layout:&layout,master:&master,theme:&theme,defaults:deck.defaults.as_ref(),colors,theme_path,template:true,group_fill:Json::Null,object_budget,media:Media{zip:&zip,budget,cache:HashMap::new()},cw:deck.cw,ch:deck.ch};
        let identity=Xf{sx:1.,sy:1.,dx:0.,dy:0.};
        let mut shapes=Vec::new();
        let allow_master=|p:&El|!p.els().next().and_then(|n|n.attr("showMasterSp")).is_some_and(|v|v=="0"||v=="false");
        for (part,tree,allowed) in [(&master_path,&master,allow_master(&layout)&&allow_master(&t)),(&layout_path,&layout,allow_master(&t))]{
            if !allowed{continue}
            if let Some(st)=tree.els().next().and_then(|e|e.path(&["cSld","spTree"])){
                let (d,rel)=rels_path(part);ctx.dir=d;ctx.rels=super::office::ppt_rels(&zip,&rel);
                p_shapes(&mut ctx,st,identity,&mut shapes);
            }
        }
        let bg=[(path,&t),(&layout_path,&layout),(&master_path,&master)].into_iter().find_map(|(p,tree)|ppt_design::background(&mut ctx,p,tree)).unwrap_or(Json::Null);
        ctx.template=false;ctx.dir=dir.clone();ctx.rels=r;ctx.pi=pi;
        if let Some(st)=t.path(&["sld","cSld","spTree"]){p_shapes(&mut ctx,st,identity,&mut shapes);}
        budget=ctx.media.budget;object_budget=ctx.object_budget;
        let hidden = t.kid("sld").and_then(|s| s.attr("show")).map(|v| v == "0").unwrap_or(false);
        // заметки докладчика
        let notes = ctx.rels.values().find(|t| t.contains("notesSlide")).map(|t| resolve(&dir, t)).and_then(|p| zip.read_string(&p)).map(|nx| {
            let nt = tree(&nx);
            let mut sps = Vec::new();
            nt.all("sp", &mut sps);
            sps.iter().filter(|sp| ph_of(sp).map(|p| p.0 == "body").unwrap_or(false)).map(|sp| sp.kid("txBody").map(|b| b.kids_named("p").map(|p| p.text()).collect::<Vec<_>>().join("\n")).unwrap_or_default()).collect::<Vec<_>>().join("\n")
        });
        slides.push(Json::obj().with("shapes", Json::Arr(shapes)).with("bg", bg.get("color").str_or("")).with("background",bg).with("hidden", hidden).with("notes", notes.unwrap_or_default().trim()));
    }
    Ok(Json::obj().with("kind", "pptx").with("ratio", deck.ch / deck.cw).with("wpt", deck.cw / 12700.0).with("slides", Json::Arr(slides)))
}

fn set_attr(open: &str, key: &str, val: Option<&str>) -> String {
    let base = drop_attr(open, key);
    match val {
        Some(v) => {
            let end = if base.ends_with("/>") { base.len() - 2 } else { base.len() - 1 };
            format!("{} {}=\"{}\"{}", &base[..end], key, v, &base[end..])
        }
        None => base,
    }
}

fn a_rebuild(xml: &str, p: &El, alone: bool, copies: &[Json]) -> String {
    let open = if p.self_closing { "<a:p>".to_string() } else { xml[p.start..p.open_end].to_string() };
    let ppr = p.kid("pPr").map(|e| xml[e.start..e.end].to_string()).unwrap_or_default();
    let endp = p.kid("endParaRPr").map(|e| xml[e.start..e.end].to_string()).unwrap_or_default();
    let runs: Vec<&El> = p.kids_named("r").collect();
    let rpr_el = |i: usize| runs.get(i).and_then(|r| r.kid("rPr"));
    if copies.is_empty() {
        return if alone { format!("<a:p>{}{}</a:p>", ppr, endp) } else { String::new() };
    }
    let mut out = String::new();
    for (k, c) in copies.iter().enumerate() {
        out.push_str(if k == 0 { &open } else { "<a:p>" });
        out.push_str(&ppr);
        for r in c.get("runs").as_arr() {
            let t = r.get("t").str_or("");
            if t.is_empty() {
                continue;
            }
            let ri = r.get("r").f64_or(-1.0);
            let base = if ri >= 0.0 { ri as usize } else { 0 };
            let el = rpr_el(base);
            // свойства: открывающий тег a:rPr с атрибутами b/i/u/strike — как просили
            let (mut open_r, inner) = match el {
                Some(e) => {
                    let o = xml[e.start..e.open_end].to_string();
                    let inner = if e.self_closing { String::new() } else { xml[e.open_end..e.end].trim_end_matches("</a:rPr>").to_string() };
                    (o, inner)
                }
                None => ("<a:rPr lang=\"ru-RU\" dirty=\"0\"/>".to_string(), String::new()),
            };
            let had = |k: &str| match el {
                Some(e) => match k {
                    "b" => e.attr("b").as_deref() == Some("1"),
                    "i" => e.attr("i").as_deref() == Some("1"),
                    "u" => e.attr("u").map(|u| u != "none").unwrap_or(false),
                    _ => e.attr("strike").map(|u| u != "noStrike").unwrap_or(false),
                },
                None => false,
            };
            for (k, key, on) in [("b", "b", "1"), ("i", "i", "1"), ("u", "u", "sng"), ("s", "strike", "sngStrike")] {
                let w = r.get(k).bool_or(false);
                if w != had(k) {
                    open_r = set_attr(&open_r, key, if w { Some(on) } else { None });
                }
            }
            let rpr = if open_r.ends_with("/>") || inner.is_empty() {
                if inner.is_empty() { if open_r.ends_with("/>") { open_r } else { format!("{}</a:rPr>", open_r) } } else { format!("{}{}</a:rPr>", open_r.trim_end_matches("/>").to_string() + ">", inner) }
            } else {
                format!("{}{}</a:rPr>", open_r, inner)
            };
            for (n, line) in t.split('\n').enumerate() {
                if n > 0 {
                    out.push_str("<a:br>");
                    out.push_str(&rpr);
                    out.push_str("</a:br>");
                }
                if !line.is_empty() {
                    out.push_str(&format!("<a:r>{}<a:t>{}</a:t></a:r>", rpr, esc(line)));
                }
            }
        }
        out.push_str(&endp);
        out.push_str("</a:p>");
    }
    out
}

pub fn pptx_save(bytes: &[u8], edits: &Json) -> Result<Vec<u8>, String> {
    let zip = ZipArchive::open(bytes)?;
    let deck = p_deck(&zip)?;
    let mut ch: HashMap<String, Vec<u8>> = HashMap::new();
    for e in edits.as_arr() {
        let i = e.get("slide").f64_or(-1.0);
        if i < 0.0 {
            continue;
        }
        let Some(path) = deck.slides.get(i as usize) else { continue };
        let Some(xml) = zip.read_string(path) else { continue };
        let t = checked_tree(&xml)?;
        let mut list: Vec<(&El, bool)> = Vec::new();
        para_list(&t, "p", "txBody", &mut list);
        let list: Vec<(&El, bool)> = list.into_iter().filter(|(e, _)| e.name.starts_with("a:") || e.name == "p").collect();
        let mut parts = Vec::new();
        for pe in e.get("paras").as_arr() {
            let k = pe.get("pi").f64_or(-1.0);
            if k < 0.0 || k as usize >= list.len() {
                continue;
            }
            let (p, alone) = list[k as usize];
            parts.push((p.start, p.end, a_rebuild(&xml, p, alone, &pe.get("paras").as_arr())));
        }
        ch.insert(path.clone(), splice(&xml, parts).into_bytes());
    }
    if ch.is_empty() {
        return Ok(bytes.to_vec());
    }
    Ok(repack(&zip, &ch, &[]))
}

// ------------------------------------------------------------------ общее

/// Текстовые форматы, которые правятся как текст (код, разметка, конфигурации).
const TEXT_EXT: &[&str] = &[
    "txt", "text", "md", "markdown", "log", "json", "xml", "yaml", "yml", "ini", "cfg", "conf", "toml", "properties", "env", "py", "pyw", "js", "mjs", "ts", "jsx", "tsx", "css", "scss", "less", "c", "h", "cpp", "hpp", "cc", "cs", "java", "kt", "swift", "go", "rs", "php", "rb", "pl", "lua", "r", "m", "sql", "sh", "bash", "bat", "cmd", "ps1", "pas", "dpr", "bas", "vb", "vbs", "asm", "s", "tex", "bib", "svg", "dot", "puml", "gitignore", "dockerfile", "makefile", "srt", "vtt",
];

pub fn kind_of(path: &str) -> &'static str {
    let e = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match e.as_str() {
        "rtf" => "rtf",
        "ods" => "ods",
        "odp" => "odp",
        "ipynb" => "notebook",
        "drawio" | "svg" | "odg" | "vsdx" | "xmind" => "drawio",
        "doc" => "legacy-doc",
        "xls" => "legacy-xls",
        "ppt" => "legacy-ppt",
        "docx" | "docm" | "dotx" => "docx",
        "mdb" | "accdb" => "access",
        "xlsx" | "xlsm" | "xltx" => "xlsx",
        "pptx" | "pptm" | "potx" | "ppsx" => "pptx",
        "pdf" => "pdf",
        "csv" | "tsv" => "csv",
        "html" | "htm" | "xhtml" => "html",
        _ if super::docx::is_image(path) => "image",
        x if TEXT_EXT.contains(&x) || !path.contains('.') => "code",
        _ => "text",
    }
}

/// Кодировка текста: (строка, utf8bom | utf8 | cp1251 | utf16le | utf16be, перевод строки).
pub fn text_decode(b: &[u8]) -> (String, &'static str, &'static str) {
    let enc = if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        "utf8bom"
    } else if b.starts_with(&[0xFF, 0xFE]) {
        "utf16le"
    } else if b.starts_with(&[0xFE, 0xFF]) {
        "utf16be"
    } else if std::str::from_utf8(b).is_ok() {
        "utf8"
    } else {
        "cp1251"
    };
    let s = super::text::decode_bytes(b).trim_start_matches('\u{feff}').to_string();
    let eol = if s.contains("\r\n") { "\r\n" } else { "\n" };
    (s.replace("\r\n", "\n"), enc, eol)
}

pub fn text_encode(s: &str, enc: &str, eol: &str) -> Vec<u8> {
    let s = s.replace("\r\n", "\n");
    let s = if eol == "\r\n" { s.replace('\n', "\r\n") } else { s };
    match enc {
        "utf8bom" => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(s.as_bytes());
            v
        }
        "cp1251" => super::text::encode_cp1251(&s),
        "utf16le" | "utf16be" => {
            let le = enc == "utf16le";
            let mut v = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
            for u in s.encode_utf16() {
                v.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
            }
            v
        }
        _ => s.into_bytes(),
    }
}

/// Keep the same cells in the viewer, in local edits and in the grading payload.
/// Preserve empty columns and quoted newlines rather than folding whitespace.
fn csv_rows(text: &str, tsv: bool) -> Result<(Vec<Vec<String>>, char), String> {
    let bad = "Некорректные кавычки в CSV/TSV";
    let large = "Таблица CSV/TSV превышает лимит встроенного чтения";
    if text.len() > 8 << 20 { return Err(large.into()); }
    let mut quoted = false;
    let mut commas = 0;
    let mut semis = 0;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => semis += 1,
            ',' if !quoted => commas += 1,
            '\n' | '\r' if !quoted => break,
            _ => {}
        }
    }
    let sep = if tsv { '\t' } else if semis > commas {';'} else {','};
    let mut rows = vec![]; let mut row = vec![]; let mut field = String::new();
    let mut quoted = false; let mut closed = false; let mut cells = 0;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if quoted {
            if c != '"' { field.push(c); }
            else if it.peek() == Some(&'"') { field.push('"'); it.next(); }
            else { quoted = false; closed = true; }
        } else if c == sep || matches!(c, '\n'|'\r') {
            row.push(std::mem::take(&mut field)); cells += 1; closed = false;
            if c != sep {
                if c == '\r' && it.peek() == Some(&'\n') { it.next(); }
                rows.push(std::mem::take(&mut row));
            }
        } else if c == '"' && field.is_empty() && !closed { quoted = true; }
        else if closed { return Err(bad.into()); }
        else { field.push(c); }
        if cells >= 120_000 || row.len() > 4096 || rows.len() > 30000 || field.len() > 262144 { return Err(large.into()); }
    }
    if quoted { return Err(bad.into()); }
    if closed || !field.is_empty() || !row.is_empty() { row.push(field); rows.push(row); }
    Ok((rows, sep))
}
pub(super) fn csv_extract(path: &str, bytes: &[u8]) -> Result<super::docx::Extracted,String> {
    use std::fmt::Write;
    if bytes.len() > 8 << 20 { return Err("CSV/TSV больше 8 МиБ".into()); }
    let (text,_,_) = text_decode(bytes);
    let (rows,_) = csv_rows(&text, path.to_lowercase().ends_with(".tsv"))?;
    let mut marked = String::new();
    for (r, row) in rows.iter().enumerate() {
        for (c,v) in row.iter().enumerate() {
            if !v.is_empty() { let _ = writeln!(marked, "{}{}: {}", col_letters(c), r+1, v.replace([super::docx::HID_START,super::docx::HID_END],"�")); }
        }
    }
    Ok(super::docx::Extracted {marked, ..Default::default()})
}

pub fn csv_model(path: &str, bytes: &[u8]) -> Result<Json,String> {
    if bytes.len() > 8 << 20 {return Err("CSV/TSV больше 8 МиБ".into());}
    let (text, enc, _) = text_decode(bytes);
    let (rows, sep) = csv_rows(&text, path.to_lowercase().ends_with(".tsv"))?;
    let mut cells = Vec::new();
    let mut max_c = 0;
    for (r, row) in rows.iter().enumerate().take(X_MAX_ROWS) {
        for (c, v) in row.iter().enumerate().take(X_MAX_COLS) {
            if !v.is_empty() {
                cells.push((format!("{}{}", col_letters(c), r + 1), Json::obj().with("v", v.as_str()).with("raw", v.as_str())));
            }
            max_c = max_c.max(c + 1);
        }
    }
    // ширина столбца — по самому длинному значению
    let widths: Vec<Json> = (0..(max_c + 3).max(8).min(X_MAX_COLS))
        .map(|c| {
            let w = rows.iter().take(200).filter_map(|r| r.get(c)).map(|v| v.chars().count()).max().unwrap_or(0);
            Json::Num(((w.clamp(6, 50) as f64) * 7.5 + 12.0).round())
        })
        .collect();
    let ncols = widths.len();
    let sheet = Json::obj()
        .with("name", super::core::file_name(path))
        .with("hidden", false)
        .with("rows", (rows.len() + 10).max(20).min(X_MAX_ROWS))
        .with("cols", ncols)
        .with("widths", Json::Arr(widths))
        .with("heights", Json::obj())
        .with("cells", Json::Obj(cells))
        .with("merges", Json::arr())
        .with("freeze", Json::Null)
        .with("truncated", rows.len() > X_MAX_ROWS || rows.iter().any(|r| r.len() > X_MAX_COLS));
    Ok(Json::obj().with("kind", "csv").with("sheets", Json::Arr(vec![sheet])).with("styles", Json::arr()).with("enc", enc).with("sep", sep.to_string()))
}

pub fn csv_save(path: &str, bytes: &[u8], edits: &Json) -> Result<Vec<u8>,String> {
    if bytes.len() > 8 << 20 {return Err("CSV/TSV больше 8 МиБ".into());}
    let (text, enc, eol) = text_decode(bytes);
    let tsv = path.to_lowercase().ends_with(".tsv");
    let (mut rows, sep) = csv_rows(&text, tsv)?;
    for e in edits.as_arr() {
        if let Json::Obj(m) = e.get("cells") {
            for (r, v) in m {
                if let Some((c, row)) = cell_pos(r) {
                    if row == 0 || row > X_MAX_ROWS || c >= X_MAX_COLS {return Err("Ячейка вне редактируемой области".into());}
                    while rows.len() < row {
                        rows.push(Vec::new());
                    }
                    let line = &mut rows[row - 1];
                    while line.len() <= c {
                        line.push(String::new());
                    }
                    line[c] = v.str_or("");
                }
            }
        }
    }
    // хвостовые пустые строки и ячейки — убрать
    for r in rows.iter_mut() {
        while r.last().map(|x| x.is_empty()).unwrap_or(false) {
            r.pop();
        }
    }
    while rows.last().map(|r| r.is_empty()).unwrap_or(false) {
        rows.pop();
    }

    let mut out = String::new();
    for r in &rows {
        let line: Vec<String> = (0..r.len())
            .map(|i| {
                let c = r.get(i).cloned().unwrap_or_default();
                if c.contains(sep) || c.contains('"') || c.contains('\n') || c.contains('\r') {
                    format!("\"{}\"", c.replace('"', "\"\""))
                } else {
                    c
                }
            })
            .collect();
        out.push_str(&line.join(&sep.to_string()));
        out.push('\n');
    }
    Ok(text_encode(&out, enc, eol))
}

pub fn model(path: &str, bytes: &[u8]) -> Result<Json, String> {
    match kind_of(path) {
        "rtf" => super::rtf::model(bytes),
        t @ ("ods" | "odp") => super::open_formats::model(t, bytes),
        "notebook" => super::source::model(bytes),
        "drawio" if path.rsplit('.').next().is_some_and(|ext| ext.eq_ignore_ascii_case("drawio")) => super::drawio::model(bytes),
        "drawio" => super::drawio::external_model(path, bytes),
        "legacy-doc" | "legacy-xls" | "legacy-ppt" => super::legacy::model(path, bytes),
        "docx" => docx_model(bytes),
        "xlsx" => xlsx_model(bytes),
        "pptx" => pptx_model(bytes),
        "pdf" => Ok(Json::obj().with("kind", "pdf").with("b64", super::api::b64(bytes))),
        "csv" => csv_model(path, bytes),
        "code" | "html" => {
            let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
            if super::source::supported(&ext) { super::source::checked_text(bytes)?; }
            let (text, enc, eol) = text_decode(bytes);
            Ok(Json::obj().with("kind", kind_of(path)).with("text", text).with("enc", enc).with("eol", if eol == "\r\n" { "crlf" } else { "lf" }).with("ext", ext))
        }
        "image" if super::raster_import::is_tiff(path) => {
            let frames = super::raster_import::tiff_pages(bytes)?.iter().map(|b| raster_url(b)).collect::<Result<Vec<_>,_>>()?;
            Ok(Json::obj().with("kind","image").with("src",frames[0].as_str()).with("frames",frames))
        }
        "image" => {
            if super::raster_import::is_avif(path) {super::raster_import::avif_dimensions(bytes)?;}
            Ok(Json::obj().with("kind", "image").with("src", raster_url(bytes)?))
        },
        _ => {
            let ex = super::docx::extract(path, bytes);
            Ok(Json::obj().with("kind", "text").with("text", ex.visible()).with("hidden", ex.hidden()))
        }
    }
}

pub fn save(path: &str, bytes: &[u8], edits: &Json) -> Result<Vec<u8>, String> {
    match kind_of(path) {
        "docx" => docx_save(bytes, edits),
        "xlsx" => xlsx_save(bytes, edits),
        "pptx" => pptx_save(bytes, edits),
        "csv" => csv_save(path, bytes, edits),
        "code" | "html" => {
            let (_, enc, eol) = text_decode(bytes);
            let t = edits.as_arr().first().map(|e| e.get("text").str_or("")).unwrap_or_default();
            Ok(text_encode(&t, enc, eol))
        }
        _ => Err("Этот вид файла в приложении только просматривается".into()),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn journal_cells_preserve_cached_values_and_excel_dates() {
        let mut zip = ZipWriter::new();
        zip.add_str("xl/workbook.xml", r#"<workbook><workbookPr date1904="1"/><sheets><sheet name="Журнал" r:id="r1"/></sheets></workbook>"#);
        zip.add_str("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="r1" Target="worksheets/sheet1.xml"/></Relationships>"#);
        zip.add_str("xl/styles.xml", r#"<styleSheet><cellXfs><xf numFmtId="14"/><xf numFmtId="1"/></cellXfs></styleSheet>"#);
        zip.add_str("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData>
            <row r="1"><c r="A1" s="0"><v>1</v></c><c r="C1" s="1"><f>9/2</f><v>4.5</v></c><c r="D1" t="d"><v>2026-10-23T00:00:00</v></c></row>
            </sheetData></worksheet>"#);
        let sheets = xlsx_table_rows(&zip.finish()).unwrap();
        assert_eq!(sheets[0].1[0], ["02.01.1904", "", "4.5", "2026-10-23"]);
        assert_eq!(cell_pos("XFD1048576"), Some((16_383, 1_048_576)));
        for reference in ["XFE1", "A0", "B4extra", "A1048577"] {
            assert!(cell_pos(reference).is_none());
        }
    }

    #[test]
    fn viewer_rejects_excessive_xml_depth() {
        let nested = |n| format!("{}{}", "<part>".repeat(n), "</part>".repeat(n));
        assert!(checked_tree(&nested(MAX_XML_DEPTH)).is_ok());
        let mut zip = ZipWriter::new();
        zip.add_str("word/document.xml", &nested(MAX_XML_DEPTH + 1));
        assert!(docx_model(&zip.finish()).unwrap_err().contains("глубина"));
    }

    #[test]
    fn office_styles_only_keep_supported_values() {
        let mut zip = ZipWriter::new();
        zip.add_str("xl/styles.xml", r#"<styleSheet><fonts><font><color rgb="й12abcd"/></font></fonts>
            <cellXfs><xf><alignment horizontal="unsupported"/></xf><xf><alignment horizontal="centerContinuous"/></xf></cellXfs>
            </styleSheet>"#);
        let bytes = zip.finish();
        let styles = x_styles(&ZipArchive::open(&bytes).unwrap());
        assert!(styles[0].align.is_empty());
        assert!(styles[0].color.is_empty());
        assert_eq!(styles[1].align, "centerContinuous");
        let xml = r#"<shape><solidFill><srgbClr val="unsupported"/></solidFill></shape>"#;
        assert!(dml_color(tree(xml).path(&["shape","solidFill"]),&HashMap::new()).is_none());
        let xml = r#"<shape><solidFill><srgbClr val="cc5577"/></solidFill></shape>"#;
        assert_eq!(dml_color(tree(xml).path(&["shape","solidFill"]),&HashMap::new()).as_deref(), Some("#cc5577"));
    }

    use super::*;

    fn docx_with(body: &str) -> Vec<u8> {
        let mut w = ZipWriter::new();
        w.add_str("[Content_Types].xml", "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>");
        w.add_str("word/document.xml", &format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"x\"><w:body>{}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>", body));
        w.finish()
    }

    #[test]
    fn docx_roundtrip() {
        let body = "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Практическая работа 1</w:t></w:r></w:p>\
            <w:p><w:r><w:t xml:space=\"preserve\">Вариант 3. </w:t></w:r><w:r><w:rPr><w:color w:val=\"FFFFFF\"/><w:sz w:val=\"2\"/></w:rPr><w:t>ловушка</w:t></w:r></w:p>\
            <w:tbl><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>ячейка</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
        let b = docx_with(body);
        let m = docx_model(&b).unwrap();
        assert_eq!(m.get("paras").f64_or(0.0), 3.0);
        let blocks = m.get("blocks").as_arr();
        assert_eq!(blocks[0].get("align").str_or(""), "center");
        assert!(blocks[0].get("runs").as_arr()[0].get("b").bool_or(false));
        assert!(blocks[1].get("runs").as_arr()[1].get("hidden").bool_or(false));
        assert_eq!(blocks[2].get("t").str_or(""), "tbl");
        // правка: второй абзац — текст изменён, ловушка сохранена; первый — разбит на два; ячейка очищена
        let edits = super::super::json::parse(
            r#"[{"pi":1,"paras":[{"runs":[{"r":0,"t":"Вариант 4. "},{"r":1,"t":"ловушка"}]}]},
                {"pi":0,"paras":[{"runs":[{"r":0,"t":"Практическая","b":false}]},{"runs":[{"r":0,"t":"работа 1","b":true}]}]},
                {"pi":2,"paras":[]}]"#,
        )
        .unwrap();
        let out = docx_save(&b, &edits).unwrap();
        let z = ZipArchive::open(&out).unwrap();
        let x = z.read_string("word/document.xml").unwrap();
        assert!(x.contains("Вариант 4. "), "{}", x);
        assert!(x.contains("<w:color w:val=\"FFFFFF\"/><w:sz w:val=\"2\"/></w:rPr><w:t xml:space=\"preserve\">ловушка"));
        assert!(x.contains("<w:rPr><w:b w:val=\"0\"/></w:rPr><w:t xml:space=\"preserve\">Практическая"), "{}", x);
        assert!(x.contains("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">работа 1"), "{}", x);
        // в ячейке остался пустой абзац
        assert!(x.contains("<w:tc><w:p></w:p></w:tc>"), "{}", x);
        // модель читается снова
        let m2 = docx_model(&out).unwrap();
        assert_eq!(m2.get("paras").f64_or(0.0), 4.0);
    }

    fn xlsx_book(sheet: &str) -> Vec<u8> {
        let mut w = ZipWriter::new();
        w.add_str("xl/workbook.xml", "<workbook xmlns:r=\"r\"><sheets><sheet name=\"Лист1\" sheetId=\"1\" r:id=\"rId1\"/></sheets><calcPr calcId=\"191029\"/></workbook>");
        w.add_str("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId9\" Target=\"calcChain.xml\"/></Relationships>");
        w.add_str("xl/sharedStrings.xml", "<sst><si><t>Студент</t></si><si><t>Балл</t></si></sst>");
        w.add_str("xl/styles.xml", "<styleSheet><fonts><font/><font><b/></font></fonts><fills><fill/></fills><cellXfs><xf numFmtId=\"0\" fontId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\"/><xf numFmtId=\"14\" fontId=\"0\"/><xf numFmtId=\"10\" fontId=\"0\"/></cellXfs></styleSheet>");
        w.add_str("xl/calcChain.xml", "<calcChain/>");
        w.add_str("xl/worksheets/sheet1.xml", sheet);
        w.finish()
    }

    #[test]
    fn xlsx_roundtrip() {
        let sheet = "<worksheet><sheetData><row r=\"1\" spans=\"1:2\"><c r=\"A1\" s=\"1\" t=\"s\"><v>0</v></c><c r=\"B1\" s=\"1\" t=\"s\"><v>1</v></c></row>\
            <row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>Громобоев</t></is></c><c r=\"B2\"><v>4.5</v></c><c r=\"C2\" s=\"2\"><v>46280</v></c><c r=\"D2\" s=\"3\"><v>0.256</v></c></row>\
            <row r=\"4\"><c r=\"B4\"><f>SUM(B2:B3)</f><v>4.5</v></c></row></sheetData></worksheet>";
        let b = xlsx_book(sheet);
        let m = xlsx_model(&b).unwrap();
        let s = &m.get("sheets").as_arr()[0];
        let cells = s.get("cells");
        assert_eq!(cells.get("A1").get("v").str_or(""), "Студент");
        assert_eq!(cells.get("B2").get("v").str_or(""), "4,5");
        assert_eq!(cells.get("C2").get("v").str_or(""), "15.09.2026");
        assert_eq!(cells.get("D2").get("v").str_or(""), "25,60%");
        assert_eq!(cells.get("B4").get("raw").str_or(""), "=СУММ(B2:B3)");
        let edits = super::super::json::parse(r#"[{"sheet":0,"cells":{"B2":"5","B3":"3,5","A3":"Лесовикова","B4":"=СРЗНАЧ(B2:B3)","C2":"16.09.2026","E7":"итог"}}]"#).unwrap();
        let out = xlsx_save(&b, &edits).unwrap();
        let z = ZipArchive::open(&out).unwrap();
        let x = z.read_string("xl/worksheets/sheet1.xml").unwrap();
        assert!(x.contains("<c r=\"B2\"><v>5</v></c>"), "{}", x);
        assert!(x.contains("<row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t xml:space=\"preserve\">Лесовикова</t></is></c><c r=\"B3\"><v>3.5</v></c></row><row r=\"4\">"), "{}", x);
        assert!(x.contains("<f>AVERAGE(B2:B3)</f>"), "{}", x);
        assert!(x.contains("<c r=\"C2\" s=\"2\"><v>46281</v></c>"), "{}", x);
        assert!(x.contains("<row r=\"7\"><c r=\"E7\""), "{}", x);
        assert!(!z.names().contains(&"xl/calcChain.xml"));
        assert!(z.read_string("xl/workbook.xml").unwrap().contains("fullCalcOnLoad=\"1\""));
        assert!(!z.read_string("xl/_rels/workbook.xml.rels").unwrap().contains("calcChain"));
        let m2 = xlsx_model(&out).unwrap();
        assert_eq!(m2.get("sheets").as_arr()[0].get("cells").get("A3").get("v").str_or(""), "Лесовикова");
    }

    #[test]
    fn excel_review_preserves_types_cache_and_arrays() {
        let bytes = xlsx_book(r#"<worksheet><sheetData>
            <row r="1"><c r="A1" s="3"><v>0.2560007</v></c>
             <c r="B1" t="inlineStr"><is><t>0.2560007</t></is></c>
             <c r="C1" t="b"><f>A1&gt;0</f></c>
             <c r="D1"><f t="array" ref="D1:D3">A1:A3*2</f><v>0.5120014</v></c>
             <c r="E1"><f t="shared" si="1" ref="E1:E2">A1+$B$1</f><v>0</v></c></row>
            <row r="2"><c r="E2"><f t="shared" si="1"/></c>
             <c r="A4000"><v>123</v></c></row>
            </sheetData></worksheet>"#);
        let book = xlsx_model(&bytes).unwrap();
        let sheet = &book.get("sheets").as_arr()[0];
        let cells = sheet.get("cells");
        assert_eq!(cells.get("A1").get("num"), &Json::Num(0.2560007));
        assert_eq!(cells.get("A1").get("v").str_or(""), "25,60%");
        assert_eq!(cells.get("B1").get("valueType").str_or(""), "text");
        assert!(cells.get("B1").get("num").is_null());
        assert_eq!(cells.get("C1").get("v").str_or("?"), "");
        assert_eq!(cells.get("E1").get("num"), &Json::Num(0.0));
        assert_eq!(cells.get("E2").get("raw").str_or(""), "=A2+$B$1");
        assert_eq!(sheet.get("arrays").as_arr()[0].str_or(""), "D1:D3");
        assert!(cells.get("A4000").is_null() && sheet.get("truncated").bool_or(false));
    }

    #[test]
    fn word_shapes_and_groups() {
        use super::super::zip::ZipWriter;
        let wsp = |x: i64, y: i64, prst: &str, fill: &str, txt: &str| {
            format!(
                r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="{prst}"/>{fill}<a:ln w="12700"><a:solidFill><a:srgbClr val="1F3864"/></a:solidFill><a:tailEnd type="triangle"/></a:ln></wps:spPr>{t}<wps:bodyPr anchor="ctr"/></wps:wsp>"#,
                t = if txt.is_empty() { String::new() } else { format!("<wps:txbx><w:txbxContent><w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>{}</w:t></w:r></w:p></w:txbxContent></wps:txbx>", txt) }
            )
        };
        let grp = format!(
            r#"<wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1905000" cy="952500"/><a:chOff x="0" y="0"/><a:chExt cx="3810000" cy="1905000"/></a:xfrm></wpg:grpSpPr>{}{}</wpg:wgp>"#,
            wsp(0, 0, "ellipse", r#"<a:solidFill><a:schemeClr val="accent1"><a:lumMod val="50000"/></a:schemeClr></a:solidFill>"#, "Сервер"),
            wsp(1905000, 952500, "straightConnector1", "", "")
        );
        let doc = format!(
            r#"<w:document xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps" xmlns:wpg="wpg" xmlns:mc="mc"><w:body><w:p><w:r><w:t>Схема сети</w:t></w:r></w:p><w:p><w:r><mc:AlternateContent><mc:Choice Requires="wpg"><w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="column"><wp:posOffset>952500</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>95250</wp:posOffset></wp:positionV><wp:extent cx="1905000" cy="952500"/><wp:wrapTopAndBottom/><a:graphic><a:graphicData>{grp}</a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict>старая копия</w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p></w:body></w:document>"#
        );
        let mut z = ZipWriter::new();
        z.add("[Content_Types].xml", b"<Types/>");
        z.add("word/document.xml", doc.as_bytes());
        z.add("word/theme/theme1.xml", br#"<a:theme xmlns:a="a"><a:themeElements><a:clrScheme><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:accent1><a:srgbClr val="4F81BD"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#);
        let m = docx_model(&z.finish()).unwrap();
        let run = m.get("blocks").as_arr().iter().flat_map(|b| b.get("runs").as_arr().iter().cloned().collect::<Vec<_>>()).find(|r| !r.get("shapes").is_null()).expect("фигуры");
        let f = run.get("float");
        assert_eq!((f.get("x").f64_or(0.0), f.get("y").f64_or(0.0), f.get("wrap").str_or("")), (100.0, 10.0, "topandbottom".to_string()));
        let sh = run.get("shapes");
        assert_eq!((sh.get("w").f64_or(0.0), sh.get("h").f64_or(0.0)), (200.0, 100.0));
        let items = sh.get("items").as_arr();
        assert_eq!(items.len(), 2);
        // группа уменьшена вдвое: 952500 EMU (100 px) → 50 px
        assert_eq!((items[0].get("k").str_or(""), items[0].get("w").f64_or(0.0), items[0].get("fill").str_or("")), ("ellipse".to_string(), 50.0, "#254061".to_string()));
        assert_eq!(items[0].get("txt").as_arr()[0].get("t").str_or(""), "Сервер");
        assert_eq!((items[1].get("k").str_or(""), items[1].get("x").f64_or(0.0), items[1].get("te").str_or("")), ("line".to_string(), 100.0, "triangle".to_string()));
        assert!(!m.to_string().contains("старая копия"));
    }

    #[test]
    fn shared_formulas_and_charts() {
        assert_eq!(shift_formula("B2*C2", 3, 0), "B5*C5");
        assert_eq!(shift_formula("SUM($A$1:A1)+LOG10(B1)", 2, 1), "SUM($A$1:B3)+LOG10(C3)");
        assert_eq!(shift_formula("IF(A1>0,\"A1\",'Лист 1'!B$2)", 1, 1), "IF(B2>0,\"A1\",'Лист 1'!C$2)");
        let x = r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Оценки</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>ИТ-21</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>ПР1</c:v></c:pt><c:pt idx="1"><c:v>ПР2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>4.5</c:v></c:pt><c:pt idx="1"><c:v>3</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;
        let m = chart_model(x);
        assert_eq!(m.get("type").str_or(""), "bar");
        assert_eq!(m.get("title").str_or(""), "Оценки");
        let s0 = &m.get("series").as_arr()[0];
        assert_eq!(s0.get("name").str_or(""), "ИТ-21");
        assert_eq!(s0.get("cats").str_list(), vec!["ПР1", "ПР2"]);
        assert_eq!(s0.get("vals").as_arr()[0].as_f64(), Some(4.5));
    }

    #[test]
    fn text_and_csv() {
        let src = super::super::text::encode_cp1251("Студент;Балл\r\nГромобоев Тихон;4\r\n\"Лесовикова; Марфа\";5\r\n");
        let m = csv_model("оценки.csv", &src).unwrap();
        assert_eq!(m.get("enc").str_or(""), "cp1251");
        let c = m.get("sheets").as_arr()[0].get("cells").clone();
        assert_eq!(c.get("A3").get("v").str_or(""), "Лесовикова; Марфа");
        let e = super::super::json::parse(r#"[{"sheet":0,"cells":{"B2":"5","A4":"Медовиков Савва","B4":"3"}}]"#).unwrap();
        let out = csv_save("оценки.csv", &src, &e).unwrap();
        let (t, enc, eol) = text_decode(&out);
        assert_eq!((enc, eol), ("cp1251", "\r\n"));
        assert_eq!(t, "Студент;Балл\nГромобоев Тихон;5\n\"Лесовикова; Марфа\";5\nМедовиков Савва;3\n");
        // текст: кодировка и переводы строк сохраняются
        let b = text_encode("строка 1\nстрока 2", "utf8bom", "\r\n");
        assert_eq!(text_decode(&b), ("строка 1\nстрока 2".to_string(), "utf8bom", "\r\n"));
        let s = save("main.py", "print(1)\n".as_bytes(), &super::super::json::parse(r#"[{"text":"print(2)\n"}]"#).unwrap()).unwrap();
        assert_eq!(s, b"print(2)\n");
        assert_eq!(kind_of("a.cpp"), "code");
        assert_eq!(kind_of("a.odt"), "text");
    }

    #[test]
    fn pptx_roundtrip() {
        let mut w = ZipWriter::new();
        w.add_str("ppt/presentation.xml", "<p:presentation xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><p:sldIdLst><p:sldId id=\"256\" r:id=\"rId2\"/></p:sldIdLst><p:sldSz cx=\"12192000\" cy=\"6858000\"/></p:presentation>");
        w.add_str("ppt/_rels/presentation.xml.rels", "<Relationships><Relationship Id=\"rId2\" Target=\"slides/slide1.xml\"/></Relationships>");
        w.add_str("ppt/slides/slide1.xml", "<p:sld xmlns:a=\"a\" xmlns:p=\"p\"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"1219200\" y=\"685800\"/><a:ext cx=\"6096000\" cy=\"1371600\"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang=\"ru-RU\" sz=\"3200\" b=\"1\"/><a:t>Сети</a:t></a:r><a:endParaRPr lang=\"ru-RU\"/></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>");
        let b = w.finish();
        let m = pptx_model(&b).unwrap();
        let sh = &m.get("slides").as_arr()[0].get("shapes").as_arr()[0];
        assert_eq!(sh.get("x").f64_or(0.0), 10.0);
        let p = &sh.get("paras").as_arr()[0];
        assert_eq!(p.get("runs").as_arr()[0].get("t").str_or(""), "Сети");
        assert!(p.get("runs").as_arr()[0].get("b").bool_or(false));
        let edits = super::super::json::parse(r#"[{"slide":0,"paras":[{"pi":0,"paras":[{"runs":[{"r":0,"t":"Компьютерные сети","b":false,"i":true}]}]}]}]"#).unwrap();
        let out = pptx_save(&b, &edits).unwrap();
        let x = ZipArchive::open(&out).unwrap().read_string("ppt/slides/slide1.xml").unwrap();
        assert!(x.contains("<a:r><a:rPr lang=\"ru-RU\" sz=\"3200\" i=\"1\"/><a:t>Компьютерные сети</a:t></a:r><a:endParaRPr"), "{}", x);
    }
}
