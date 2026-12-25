//! В просмотр передаются не строки SVG/XML, а только ограниченное описание геометрии DrawingML.
use super::{El, Json};

const MAX_PATHS: usize = 96;
const MAX_COMMANDS: usize = 4096;
const MAX_GUIDES: usize = 2048;

fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b'_'))
}

fn guides(geo: &El, list: &str) -> Option<Vec<String>> {
    let Some(list) = geo.kid(list) else {
        return Some(vec![]);
    };
    let mut result = Vec::new();
    for g in list.kids_named("gd") {
        let name = g.attr("name")?;
        let f = g.attr("fmla")?;
        if result.len() >= MAX_GUIDES || !token(&name) || f.len() > 190 {
            return None;
        }
        let mut parts = f.split_ascii_whitespace();
        let op = parts.next()?;
        let arity = match op {
            "val" | "abs" | "sqrt" => 1,
            "at2" | "cos" | "sin" | "tan" | "min" | "max" => 2,
            "*/" | "+-" | "+/" | "?:" | "cat2" | "sat2" | "mod" | "pin" => 3,
            _ => return None,
        };
        let args: Vec<_> = parts.collect();
        if args.len() != arity || !args.iter().all(|s| token(s)) {
            return None;
        }
        result.push(format!("{name} {op} {}", args.join(" ")));
    }
    Some(result)
}

fn coord(e: &El, attr: &str) -> Option<String> {
    e.attr(attr).filter(|s| token(s))
}

fn command(e: &El) -> Option<String> {
    if e.local() == "arcTo" {
        return Some(format!(
            "A {} {} {} {}",
            coord(e, "wR")?,
            coord(e, "hR")?,
            coord(e, "stAng")?,
            coord(e, "swAng")?
        ));
    }
    let (op, count) = match e.local() {
        "moveTo" => ("M", 1),
        "lnTo" => ("L", 1),
        "quadBezTo" => ("Q", 2),
        "cubicBezTo" => ("C", 3),
        "close" => ("Z", 0),
        _ => return None,
    };
    let mut s = op.to_string();
    let mut n = 0;
    for pt in e.kids_named("pt") {
        n += 1;
        if n > count {
            return None;
        }
        s.push(' ');
        s.push_str(&coord(pt, "x")?);
        s.push(' ');
        s.push_str(&coord(pt, "y")?);
    }
    (n == count).then_some(s)
}

fn custom(g: &El) -> Option<Json> {
    let mut paths = Vec::new();
    let mut ncmd = 0;
    for path in g.kid("pathLst")?.kids_named("path") {
        if paths.len() >= MAX_PATHS {
            return None;
        }
        let mut commands = Vec::new();
        for cmd in path.els() {
            ncmd += 1;
            if ncmd > MAX_COMMANDS {
                return None;
            }
            commands.push(command(cmd)?);
        }
        let size = |key| match path.attr(key) {
            None => Some(0.0),
            Some(s) => s
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.0 && *n <= 1e16),
        };
        let fill = path.attr("fill").unwrap_or_else(|| "norm".into());
        if !matches!(
            fill.as_str(),
            "norm" | "none" | "lighten" | "lightenLess" | "darken" | "darkenLess"
        ) {
            return None;
        }
        let stroke = !matches!(path.attr("stroke").as_deref(), Some("0" | "false" | "off"));
        paths.push(Json::Arr(vec![
            size("w")?.into(),
            size("h")?.into(),
            fill.into(),
            stroke.into(),
            commands.into(),
        ]));
    }
    // Text rectangle is separate from path viewport dimensions. An invalid
    // or absent optional text rectangle does not invalidate a valid contour.
    let bounds = g
        .kid("rect")
        .and_then(|e| {
            Some(vec![
                coord(e, "l")?,
                coord(e, "t")?,
                coord(e, "r")?,
                coord(e, "b")?,
            ])
        })
        .map_or(Json::Null, Json::from);
    (!paths.is_empty()).then_some(Json::Arr(vec![
        guides(g, "avLst")?.into(),
        guides(g, "gdLst")?.into(),
        paths.into(),
        bounds,
    ]))
}

/// Используется для фигур слайда, темы и сохранённой отрисовки SmartArt.
pub(super) fn set(j: &mut Json, sppr: Option<&El>) {
    let Some(sppr) = sppr else { return };
    if let Some(g) = sppr.kid("custGeom") {
        j.set("geom", "custom"); // неподдержанная геометрия не подменяется прямоугольником
        if let Some(data) = custom(g) {
            j.set("customGeom", data);
        }
    } else if let Some(g) = sppr.kid("prstGeom") {
        let name = g
            .attr("prst")
            .filter(|s| token(s))
            .unwrap_or_else(|| "unknown".into());
        j.set("geom", name);
        match guides(g, "avLst") {
            Some(a) if !a.is_empty() => j.set("adjust", a),
            None => j.set("geom", "unknown"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_and_adjustments_are_data() {
        let t = super::super::tree(
            r#"<spPr><custGeom><avLst/><gdLst><gd name="cx" fmla="*/ w 1 4"/></gdLst><rect l="cx" t="t" r="r" b="b"/><pathLst><path w="200" h="100"><moveTo><pt x="0" y="0"/></moveTo><quadBezTo><pt x="cx" y="80"/><pt x="200" y="40"/></quadBezTo><close/></path></pathLst></custGeom></spPr>"#,
        );
        let mut j = Json::obj();
        set(&mut j, t.kid("spPr"));
        assert_eq!(j.get("geom").as_str(), Some("custom"));
        assert_eq!(
            j.get("customGeom").idx(2).idx(0).idx(4).idx(1).as_str(),
            Some("Q cx 80 200 40")
        );
        assert_eq!(j.get("customGeom").idx(3).idx(0).as_str(), Some("cx"));
        let t = super::super::tree(
            r#"<spPr><prstGeom prst="hexagon"><avLst><gd name="adj" fmla="val 40000"/></avLst></prstGeom></spPr>"#,
        );
        let mut j = Json::obj();
        set(&mut j, t.kid("spPr"));
        assert_eq!(j.get("adjust").idx(0).as_str(), Some("adj val 40000"));
    }
}
