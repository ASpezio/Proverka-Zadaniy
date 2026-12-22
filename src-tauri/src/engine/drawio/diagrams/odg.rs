//! Static DrawingML-like ODF subset; positions are physical ODF lengths.
use super::*;
type Styles = BTreeMap<String, (String, String, bool, bool)>;
const LOSS:&str="Схематический просмотр Draw: сложные контуры, групповые преобразования, изображения и оформление могут отличаться от оригинала.";
fn styles(e: &El, out: &mut Styles) {
    for coll in &e.kids {
        if matches!(tag(coll), "automatic-styles" | "styles") {
            for s in kids(coll, "style") {
                if s.a("style:family") != "graphic" {
                    continue;
                }
                if let Some(g) = child(s, "graphic-properties") {
                    out.insert(
                        s.a("style:name").into(),
                        (
                            colour(g.a("draw:fill-color")),
                            colour(g.a("svg:stroke-color")),
                            !g.a("draw:marker-start").is_empty(),
                            !g.a("draw:marker-end").is_empty(),
                        ),
                    );
                }
            }
        }
    }
}
fn paragraphs(e: &El, out: &mut String) -> R<()> {
    for c in &e.kids {
        match tag(c) {
            "p" | "h" => {
                if !out.is_empty() {
                    out.push('\n')
                }
                out.push_str(&text(c)?);
            }
            "text-box" | "list" | "list-item" | "a" => paragraphs(c, out)?,
            _ => (),
        };
        if out.len() > 8192 {
            return Err(BIG.into());
        }
    }
    Ok(())
}
fn walk(e: &El, p: &mut Page, ss: &Styles) -> R<()> {
    for s in &e.kids {
        if matches!(s.a("presentation:visibility"), "hidden") || s.a("draw:display") == "none" {
            continue;
        }
        let k = tag(s);
        if k == "g" {
            if !s.a("draw:transform").is_empty() {
                p.notes.insert(LOSS);
            }
            walk(s, p, ss)?;
            continue;
        }
        if !matches!(
            k,
            "custom-shape"
                | "rect"
                | "frame"
                | "ellipse"
                | "circle"
                | "caption"
                | "path"
                | "polygon"
                | "polyline"
                | "line"
                | "connector"
        ) {
            continue;
        }
        let mut label = String::new();
        paragraphs(s, &mut label)?;
        if label.is_empty() {
            label = title(s.a("draw:name"))?;
        }
        let st = ss.get(s.a("draw:style-name"));
        let xy = |x: &str, y: &str| -> Option<[f64; 2]> { Some([unit(s.a(x))?, unit(s.a(y))?]) };
        let key = if s.a("xml:id").is_empty() {
            s.a("draw:id")
        } else {
            s.a("xml:id")
        };
        if k == "connector" || k == "line" {
            let (a, b) = (
                s.a("draw:start-shape").trim_start_matches('#'),
                s.a("draw:end-shape").trim_start_matches('#'),
            );
            let mut pts = vec![];
            if a.is_empty() {
                pts.extend(xy("svg:x1", "svg:y1"))
            }
            if b.is_empty() {
                pts.extend(xy("svg:x2", "svg:y2"))
            }
            p.edge(
                a,
                b,
                &label,
                st.map_or((false, false), |s| (s.2, s.3)),
                &pts,
            )?;
            continue;
        }
        let rect = xy("svg:x", "svg:y")
            .zip(xy("svg:width", "svg:height"))
            .map(|([x, y], [w, h])| [x, y, w, h]);
        let shape = match k {
            "ellipse" | "circle" => "ellipse",
            "frame" if child(s, "text-box").is_some() => "text",
            "rect" => "rect",
            "custom-shape" => match child(s, "enhanced-geometry")
                .map(|v| v.a("draw:type"))
                .unwrap_or("")
            {
                "diamond" | "flowchart-decision" => "diamond",
                "ellipse" | "circle" => "ellipse",
                "triangle" => "triangle",
                "round-rectangle" => "rounded",
                "parallelogram" => "parallelogram",
                _ => "rect",
            },
            _ => "rect",
        };
        p.node(
            key,
            &label,
            shape,
            rect,
            st.map_or("", |s| &s.0),
            st.map_or("", |s| &s.1),
        )?;
    }
    Ok(())
}
pub(super) fn read(pack: &mut Pack<'_>) -> R<Vec<Page>> {
    if pack.has("mimetype")
        && pack.string("mimetype")?.trim() != "application/vnd.oasis.opendocument.graphics"
    {
        return Err(BAD.into());
    }
    let doc = pack.xml("content.xml")?;
    let mut ss = Styles::new();
    if pack.has("styles.xml") {
        styles(&pack.xml("styles.xml")?, &mut ss)
    }
    styles(&doc, &mut ss);
    let drawing = child(&doc, "body")
        .and_then(|b| child(b, "drawing"))
        .ok_or(BAD)?;
    let mut pages = vec![];
    for s in kids(drawing, "page") {
        if pages.len() >= PAGES {
            return Err(BIG.into());
        }
        let nm = s.a("draw:name");
        let mut p = Page::new(if nm.is_empty() { "Чертёж" } else { nm })?;
        p.notes.insert(LOSS);
        walk(s, &mut p, &ss)?;
        push_page(&mut pages, p)?
    }
    Ok(pages)
}
