// XMind Zen content.json and XMind 8 content.xml. Hierarchy/order is stored
// explicitly; visual positions are schematic and not attributed to the author.
use super::*;
const LAYOUT:&str="Условная раскладка по уровням: сохранены названия, иерархия тем и явные связи. Оформление, вложения, заметки и свободные позиции не воспроизводятся.";
fn jtopic(t: &Json, p: &mut Page, parent: Option<&str>, depth: usize, row: &mut usize) -> R<()> {
    if depth > 40 {
        return Err(BIG.into());
    }
    let key = t.get("id").as_str().ok_or(BAD)?;
    if key.is_empty() {
        return Err(BAD.into());
    }
    let label = t.get("title").as_str().unwrap_or("");
    let y = *row as f64 * 68.;
    *row += 1;
    p.node(
        key,
        label,
        "rounded",
        Some([depth as f64 * 210., y, 180., 46.]),
        "",
        "",
    )?;
    if let Some(a) = parent {
        p.edge(a, key, "подтема", (false, true), &[])?
    }
    let children = t.get("children");
    for (k, arr) in children.as_obj() {
        if matches!(k.as_str(), "attached" | "detached") {
            for c in arr.as_arr() {
                jtopic(c, p, (k == "attached").then_some(key), depth + 1, row)?
            }
        }
    }
    Ok(())
}
fn xtopic(t: &El, p: &mut Page, parent: Option<&str>, depth: usize, row: &mut usize) -> R<()> {
    if depth > 40 {
        return Err(BIG.into());
    }
    let key = t.a("id");
    if key.is_empty() {
        return Err(BAD.into());
    }
    let label = child(t, "title").map(text).transpose()?.unwrap_or_default();
    let y = *row as f64 * 68.;
    *row += 1;
    p.node(
        key,
        &label,
        "rounded",
        Some([depth as f64 * 210., y, 180., 46.]),
        "",
        "",
    )?;
    if let Some(a) = parent {
        p.edge(a, key, "подтема", (false, true), &[])?
    }
    if let Some(ch) = child(t, "children") {
        for set in kids(ch, "topics") {
            for v in kids(set, "topic") {
                xtopic(
                    v,
                    p,
                    (set.a("type") != "detached").then_some(key),
                    depth + 1,
                    row,
                )?
            }
        }
    }
    Ok(())
}
// Keep a cross-reference distinct from a parent-child connection joining the
// very same topics: draw the extra route above them, not on top of its label.
fn routes(page: &mut Page) {
    let positions: BTreeMap<_, _> = page
        .nodes
        .iter()
        .map(|n| {
            (
                n.get("id").str_or(""),
                (
                    n.get("x").f64_or(0.) + n.get("w").f64_or(0.) / 2.,
                    n.get("y").f64_or(0.),
                ),
            )
        })
        .collect();
    for edge in &mut page.edges {
        if edge.get("endArrow").bool_or(false) {
            edge.set("orthogonal", true);
            continue;
        }
        if let (Some(&(a, ay)), Some(&(b, by))) = (
            positions.get(edge.get("source").as_str().unwrap_or("")),
            positions.get(edge.get("target").as_str().unwrap_or("")),
        ) {
            if a != b {
                let top = ay.min(by) - 28.;
                edge.set(
                    "points",
                    Json::Arr(
                        [a, b]
                            .into_iter()
                            .map(|x| Json::obj().with("x", x).with("y", top))
                            .collect(),
                    ),
                );
            }
        }
    }
}
fn related(p: &mut Page, a: &str, b: &str, t: &str) -> R<()> {
    if p.labels.contains_key(a) && p.labels.contains_key(b) {
        p.edge(a, b, t, (false, false), &[])
    } else {
        p.notes
            .insert("Не все концы дополнительных связей присутствуют на этой странице.");
        Ok(())
    }
}
pub(super) fn read(pack: &mut Pack<'_>) -> R<Vec<Page>> {
    let mut ans = vec![];
    if pack.has("content.json") {
        let s = pack.string("content.json")?;
        let j = crate::engine::json::parse(&s)?;
        for sheet in j.as_arr() {
            if ans.len() >= PAGES {
                return Err(BIG.into());
            }
            let mut p = Page::new(sheet.get("title").as_str().unwrap_or("Карта"))?;
            jtopic(sheet.get("rootTopic"), &mut p, None, 0, &mut 0)?;
            for rel in sheet.get("relationships").as_arr() {
                related(
                    &mut p,
                    rel.get("end1Id").as_str().unwrap_or(""),
                    rel.get("end2Id").as_str().unwrap_or(""),
                    rel.get("title").as_str().unwrap_or(""),
                )?
            }
            routes(&mut p);
            p.notes.insert(LAYOUT);
            push_page(&mut ans, p)?
        }
    } else {
        let root = pack.xml("content.xml")?;
        if tag(&root) != "xmap-content" {
            return Err(BAD.into());
        }
        for sheet in kids(&root, "sheet") {
            if ans.len() >= PAGES {
                return Err(BIG.into());
            }
            let mut p = Page::new(
                &child(sheet, "title")
                    .map(text)
                    .transpose()?
                    .unwrap_or("Карта".into()),
            )?;
            xtopic(child(sheet, "topic").ok_or(BAD)?, &mut p, None, 0, &mut 0)?;
            if let Some(rels) = child(sheet, "relationships") {
                for rel in kids(rels, "relationship") {
                    related(
                        &mut p,
                        rel.a("end1"),
                        rel.a("end2"),
                        &child(rel, "title")
                            .map(text)
                            .transpose()?
                            .unwrap_or_default(),
                    )?
                }
            }
            routes(&mut p);
            p.notes.insert(LAYOUT);
            push_page(&mut ans, p)?
        }
    }
    Ok(ans)
}
