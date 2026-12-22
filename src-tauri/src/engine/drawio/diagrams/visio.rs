//! Visio OPC: page order/targets are resolved from the package relationships;
//! connector endpoints come from Connect records, never from nearby coordinates.
use super::*;
const LOSS:&str="Схематический просмотр Visio: прочитаны подписи и соединения страниц. Пользовательские контуры, наследуемые мастера, изображения и трансформации групп не воспроизводятся точно.";
fn cell<'a>(s: &'a El, k: &str) -> &'a str {
    kids(s, "Cell")
        .find(|e| e.a("N") == k)
        .map(|e| e.a("V"))
        .unwrap_or("")
}
fn shapes(root: &El, p: &mut Page, ends: &BTreeMap<String, (String, String)>) -> R<()> {
    for s in kids(root, "Shape") {
        if s.a("Del") == "1" {
            continue;
        };
        let key = s.a("ID");
        if key.is_empty() {
            return Err(BAD.into());
        }
        let mut label = child(s, "Text").map(text).transpose()?.unwrap_or_default();
        let val = |k: &str| n(cell(s, k));
        let point =
            |x: &str, y: &str| -> Option<[f64; 2]> { Some([96. * val(x)?, -96. * val(y)?]) };
        if ends.contains_key(key) || val("BeginX").is_some() && val("EndX").is_some() {
            let (a, b) = ends
                .get(key)
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .unwrap_or(("", ""));
            let mut pts = vec![];
            if a.is_empty() {
                pts.extend(point("BeginX", "BeginY"));
            }
            if b.is_empty() {
                pts.extend(point("EndX", "EndY"));
            }
            p.edge(
                a,
                b,
                &label,
                (
                    val("BeginArrow").unwrap_or(0.) > 0.,
                    val("EndArrow").unwrap_or(0.) > 0.,
                ),
                &pts,
            )?;
            continue;
        }
        if label.is_empty() {
            label = title(if s.a("Name").is_empty() {
                s.a("NameU")
            } else {
                s.a("Name")
            })?
        }
        let geo = (|| {
            let (w, h) = (val("Width")?, val("Height")?);
            Some([
                (val("PinX")? - val("LocPinX").unwrap_or(w / 2.)) * 96.,
                (-val("PinY")? + val("LocPinY").unwrap_or(h / 2.) - h) * 96.,
                w * 96.,
                h * 96.,
            ])
        })();
        let name = s.a("NameU").to_ascii_lowercase();
        let shape = if child(s, "Shapes").is_some() {
            "group"
        } else if name.contains("decision") {
            "diamond"
        } else if name.contains("ellipse")
            || kids(s, "Section")
                .any(|r| r.a("N") == "Geometry" && kids(r, "Row").any(|v| v.a("T") == "Ellipse"))
        {
            "ellipse"
        } else {
            "rect"
        };
        p.node(
            key,
            &label,
            shape,
            geo,
            cell(s, "FillForegnd"),
            cell(s, "LineColor"),
        )?;
        if let Some(sub) = child(s, "Shapes") {
            shapes(sub, p, ends)?
        }
    }
    Ok(())
}
pub(super) fn read(pack: &mut Pack<'_>) -> R<Vec<Page>> {
    let manifest = pack.xml("visio/pages/pages.xml")?;
    let links = pack.xml("visio/pages/_rels/pages.xml.rels")?;
    if tag(&manifest) != "Pages" || tag(&links) != "Relationships" {
        return Err(BAD.into());
    }
    let mut paths = BTreeMap::new();
    for r in kids(&links, "Relationship") {
        if !r.a("Type").ends_with("/page") || r.a("TargetMode").eq_ignore_ascii_case("external") {
            continue;
        }
        let leaf = r
            .a("Target")
            .strip_prefix("/visio/pages/")
            .unwrap_or(r.a("Target"));
        if !leaf.ends_with(".xml")
            || !leaf
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || leaf.starts_with('.')
        {
            continue;
        }
        paths.insert(id(r.a("Id"))?, format!("visio/pages/{leaf}"));
    }
    let mut pages = vec![];
    for row in kids(&manifest, "Page") {
        if pages.len() >= PAGES {
            return Err(BIG.into());
        }
        let nm = row.a("Name");
        let key = child(row, "Rel").ok_or(BAD)?.a("r:id");
        let path = paths
            .get(key)
            .ok_or("Недоступная или внешняя ссылка на страницу Visio")?;
        let doc = pack.xml(path)?;
        if tag(&doc) != "PageContents" {
            return Err(BAD.into());
        }
        let mut p = Page::new(if nm.is_empty() { "Чертёж" } else { nm })?;
        p.notes.insert(LOSS);
        let mut ends = BTreeMap::<String, (String, String)>::new();
        if let Some(con) = child(&doc, "Connects") {
            for c in kids(con, "Connect") {
                let k = c.a("FromCell");
                if matches!(k, "BeginX" | "EndX") {
                    let row = ends.entry(id(c.a("FromSheet"))?).or_default();
                    if k == "BeginX" {
                        row.0 = id(c.a("ToSheet"))?
                    } else {
                        row.1 = id(c.a("ToSheet"))?
                    }
                }
            }
        }
        if let Some(all) = child(&doc, "Shapes") {
            shapes(all, &mut p, &ends)?
        }
        push_page(&mut pages, p)?
    }
    Ok(pages)
}
