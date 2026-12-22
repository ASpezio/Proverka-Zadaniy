// Safe SVG subset reconstructed from an allowlist; never reinsert source XML.
use super::*;
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn nums(v: &str) -> bool {
    v.len() < 1 << 17
        && v.bytes()
            .all(|b| b.is_ascii_digit() || b"0123456789.,eE+- \t\r\n".contains(&b))
}
fn transform(mut v: &str) -> bool {
    if v.len() > 512 {
        return false;
    }
    while !v.trim().is_empty() {
        let Some((name, rest)) = v
            .trim_start_matches(|c: char| c == ',' || c.is_whitespace())
            .split_once('(')
        else {
            return false;
        };
        if !matches!(
            name.trim(),
            "matrix" | "translate" | "scale" | "rotate" | "skewX" | "skewY"
        ) {
            return false;
        }
        let Some((args, tail)) = rest.split_once(')') else {
            return false;
        };
        if !nums(args) {
            return false;
        };
        v = tail;
    }
    true
}
fn rgb(v: &str) -> bool {
    let Some((name, body)) = v.split_once('(') else {
        return false;
    };
    let Some(body) = body.strip_suffix(')') else {
        return false;
    };
    if v.len() > 64 {
        return false;
    }
    let parts: Vec<_> = body.split(',').map(str::trim).collect();
    ((name == "rgb" && parts.len() == 3) || (name == "rgba" && parts.len() == 4))
        && parts.iter().enumerate().all(|(i, part)| {
            if let Some(p) = part.strip_suffix('%') {
                return n(p).is_some_and(|x| (0.0..=100.0).contains(&x));
            }
            n(part).is_some_and(|x| x >= 0.0 && x <= if i == 3 { 1.0 } else { 255.0 })
        })
}
fn safe(k: &str, v: &str) -> bool {
    match k {
        "d" => {
            v.len() <= 131072
                && v.bytes().all(|b| {
                    b.is_ascii_digit() || b"mMzZlLhHvVcCsSqQtTaA.,+-Ee \n\t\r".contains(&b)
                })
        }
        "viewBox" | "points" | "stroke-dasharray" => nums(v),
        "transform" => transform(v),
        "fill" | "stroke" => {
            matches!(v, "none" | "currentColor" | "transparent")
                || rgb(v)
                || !colour(v).is_empty()
                || (v.len() <= 24 && v.bytes().all(|b| b.is_ascii_alphabetic()))
        }
        "x" | "y" | "dx" | "dy" | "x1" | "x2" | "y1" | "y2" | "width" | "height" | "rx" | "ry"
        | "r" | "cx" | "cy" | "stroke-width" | "stroke-dashoffset" | "opacity" | "fill-opacity"
        | "stroke-opacity" | "font-size" => {
            unit(v).is_some() || v.strip_suffix('%').and_then(n).is_some()
        }
        "stroke-linecap" => matches!(v, "butt" | "round" | "square"),
        "stroke-linejoin" => matches!(v, "round" | "miter" | "bevel"),
        "fill-rule" => matches!(v, "evenodd" | "nonzero"),
        "text-anchor" => matches!(v, "start" | "middle" | "end"),
        "font-weight" => matches!(v, "bold" | "normal" | "400" | "500" | "600" | "700"),
        _ => false,
    }
}
const ALLOW: &[&str] = &[
    "d",
    "viewBox",
    "points",
    "transform",
    "fill",
    "stroke",
    "x",
    "y",
    "dx",
    "dy",
    "x1",
    "x2",
    "y1",
    "y2",
    "width",
    "height",
    "rx",
    "ry",
    "r",
    "cx",
    "cy",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-dasharray",
    "stroke-dashoffset",
    "fill-rule",
    "opacity",
    "fill-opacity",
    "stroke-opacity",
    "font-size",
    "text-anchor",
    "font-weight",
];
const SKIP:&str="Внешние ресурсы, сценарии, встроенные изображения, фильтры, маски, определения и нестандартное оформление не воспроизводятся.";
fn hidden(e: &El) -> bool {
    if e.a("display") == "none"
        || matches!(e.a("visibility"), "hidden" | "collapse")
        || n(e.a("opacity")) == Some(0.)
    {
        return true;
    }
    e.a("style")
        .split(';')
        .filter_map(|s| s.split_once(':'))
        .any(|(k, v)| {
            matches!(
                (k.trim(), v.trim()),
                ("display", "none") | ("visibility", "hidden" | "collapse")
            ) || (k.trim() == "opacity" && n(v) == Some(0.))
        })
}
fn plain(e: &El, out: &mut String) -> R<()> {
    if hidden(e) || !matches!(tag(e), "text" | "tspan" | "title" | "desc" | "a") {
        return Ok(());
    }
    let mut at = 0;
    for (c, &pos) in e.kids.iter().zip(&e.child_offsets) {
        out.push_str(&e.text[at..pos]);
        at = pos;
        plain(c, out)?
    }
    out.push_str(&e.text[at..]);
    if out.len() > 8192 {
        return Err(BIG.into());
    }
    Ok(())
}
fn label(e: &El) -> R<String> {
    let mut a = String::new();
    plain(e, &mut a)?;
    title(&a)
}
fn walk(e: &El, out: &mut String, p: &mut Page, depth: usize) -> R<()> {
    let k = tag(e);
    if hidden(e) {
        return Ok(());
    }
    let css: Vec<_> = e
        .a("style")
        .split(';')
        .filter_map(|s| s.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    if !matches!(
        k,
        "svg"
            | "g"
            | "switch"
            | "a"
            | "rect"
            | "circle"
            | "ellipse"
            | "line"
            | "polyline"
            | "polygon"
            | "path"
            | "text"
            | "tspan"
            | "title"
            | "desc"
    ) {
        p.notes.insert(SKIP);
        return Ok(());
    }
    let output_tag = if matches!(k, "a" | "switch") { "g" } else { k };
    write!(out, "<{output_tag}").unwrap();
    if k == "svg" && depth == 0 {
        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"")
    }
    for &a in ALLOW {
        if depth == 0 && matches!(a, "width" | "height" | "viewBox") {
            continue;
        }
        let v = css
            .iter()
            .rev()
            .find(|(q, _)| *q == a)
            .map(|(_, v)| *v)
            .unwrap_or_else(|| e.a(a));
        if !v.is_empty() {
            if safe(a, v) {
                write!(out, " {a}=\"{}\"", esc(v)).unwrap()
            } else {
                p.notes.insert(SKIP);
            }
        }
    }
    out.push('>');
    if matches!(
        k,
        "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "path" | "text"
    ) {
        let lbl = if k == "text" {
            label(e)?
        } else if let Some(t) = child(e, "title") {
            label(t)?
        } else {
            title(e.a("aria-label"))?
        };
        let label = if lbl.is_empty() {
            match k {
                "rect" => "Прямоугольник",
                "circle" => "Окружность",
                "ellipse" => "Эллипс",
                "line" => "Отрезок",
                "polyline" => "Ломаная",
                "polygon" => "Многоугольник",
                "path" => "Контур",
                _ => "Текст",
            }
            .into()
        } else {
            lbl
        };
        p.node(e.a("id"), &label, k, Some([0., 0., 1., 1.]), "", "")?;
        let mut details = vec![];
        for a in [
            "x",
            "y",
            "x1",
            "y1",
            "x2",
            "y2",
            "cx",
            "cy",
            "r",
            "rx",
            "ry",
            "width",
            "height",
            "points",
            "d",
            "transform",
            "fill",
            "stroke",
        ] {
            let v = e.a(a);
            if !v.is_empty() && safe(a, v) {
                let stub: String = v.chars().take(72).collect();
                details.push(format!(
                    "{a}={stub}{}",
                    if stub.len() != v.len() { "…" } else { "" }
                ));
            }
        }
        let d = details.join(", ");
        p.text_size += d.len();
        if p.text_size > MAXTEXT {
            return Err(BIG.into());
        }
        p.nodes.last_mut().unwrap().set("details", d);
    }
    let permit_text = matches!(k, "text" | "tspan" | "title" | "desc");
    let mut at = 0;
    for (c, &pos) in e.kids.iter().zip(&e.child_offsets) {
        if permit_text {
            out.push_str(&esc(&e.text[at..pos]))
        }
        at = pos;
        walk(c, out, p, depth + 1)?
    }
    if permit_text {
        out.push_str(&esc(&e.text[at..]))
    }
    write!(out, "</{output_tag}>").unwrap();
    if out.len() > PART {
        return Err(BIG.into());
    }
    Ok(())
}
// Recognize the explicit groups and names written by Graphviz. Ordinary SVG
// lines never imply a topological connection.
fn graphviz(root: &El) -> R<Option<Page>> {
    let Some(g) = kids(root, "g").find(|g| g.a("class") == "graph" && !hidden(g)) else {
        return Ok(None);
    };
    let mut p = Page::new(
        &child(g, "title")
            .map(label)
            .transpose()?
            .unwrap_or("Граф".into()),
    )?;
    let mut ids = BTreeMap::new();
    let mut edges = vec![];
    let mut stack = vec![g];
    while let Some(c) = stack.pop() {
        if hidden(c) {
            continue;
        }
        let cls = c.a("class");
        if cls == "node" || cls == "edge" {
            let Some(t) = child(c, "title") else { continue };
            let name = label(t)?;
            let mut pieces = vec![];
            for v in kids(c, "text") {
                pieces.push(label(v)?);
            }
            let caption = pieces.join(" ");
            if cls == "node" {
                let key = p.node(
                    c.a("id"),
                    if caption.is_empty() { &name } else { &caption },
                    "узел",
                    Some([0., 0., 1., 1.]),
                    "",
                    "",
                )?;
                ids.insert(name, key);
            } else if edges.len() < ITEMS {
                edges.push((name, caption))
            } else {
                return Err(BIG.into());
            }
        } else {
            stack.extend(c.kids.iter().rev().filter(|v| tag(v) == "g"));
        }
    }
    if p.nodes.is_empty() {
        return Ok(None);
    }
    for (pair, caption) in edges {
        let Some((a, b, dir)) = pair
            .split_once("->")
            .map(|(a, b)| (a, b, true))
            .or_else(|| pair.split_once("--").map(|(a, b)| (a, b, false)))
        else {
            continue;
        };
        if let (Some(a), Some(b)) = (ids.get(a), ids.get(b)) {
            p.edge(a, b, &caption, (false, dir), &[])?
        } else {
            p.notes
                .insert("Не все составные имена соединений Graphviz распознаны.");
        }
    }
    Ok(Some(p))
}
// Graphviz routinely writes this *fixed* historical PUBLIC identifier. Strip
// just this identifier; no internal subsets, system lookup or general DTDs.
fn source(src: &str) -> std::borrow::Cow<'_, str> {
    let Some(a) = src.find("<!DOCTYPE svg PUBLIC") else {
        return src.into();
    };
    let Some(b) = src[a..].find('>') else {
        return src.into();
    };
    let words: Vec<_> = src[a..a + b + 1].split_whitespace().collect();
    if words.join(" ")
        == r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#
    {
        let mut s = src.to_owned();
        s.replace_range(a..=a + b, "");
        s.into()
    } else {
        src.into()
    }
}
pub(super) fn read(bytes: &[u8]) -> R<Page> {
    if bytes.len() > PART {
        return Err(BIG.into());
    }
    let root = xml::parse(&source(std::str::from_utf8(bytes).map_err(|_| BAD)?))?;
    if tag(&root) != "svg" {
        return Err(BAD.into());
    }
    let vb: Vec<_> = root
        .a("viewBox")
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(n)
        .collect();
    let (w, h) = if vb.len() == 4 && vb[2] > 0. && vb[3] > 0. {
        (vb[2], vb[3])
    } else {
        (
            unit(root.a("width")).unwrap_or(300.),
            unit(root.a("height")).unwrap_or(150.),
        )
    };
    if w <= 0. || h <= 0. {
        return Err(BAD.into());
    }
    let name = child(&root, "title")
        .map(text)
        .transpose()?
        .filter(|s| !s.is_empty())
        .unwrap_or("Рисунок SVG".into());
    let mut p = Page::new(&name)?;
    let mut clean = String::new();
    walk(&root, &mut clean, &mut p, 0)?;
    let (left, top) = if vb.len() == 4 {
        (vb[0], vb[1])
    } else {
        (0., 0.)
    };
    // Cap the intrinsic image allocation independently of the visible zoom.
    let scale = (4096. / f64::max(w, h)).min(1.0);
    if clean.starts_with("<svg ") {
        clean.insert_str(
            4,
            &format!(
                " width=\"{}\" height=\"{}\" viewBox=\"{left} {top} {w} {h}\"",
                (scale * w).max(1.),
                (scale * h).max(1.)
            ),
        );
    }

    if let Some(mut graph) = graphviz(&root)? {
        graph.notes.extend(p.notes);
        p = graph;
    }
    p.notes.insert("SVG показывает геометрию рисунка. Соприкосновение линий с фигурами не считается доказанной логической связью.");
    p.vector = Some((clean, w, h));
    Ok(p)
}
