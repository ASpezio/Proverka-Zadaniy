//! Оформление PowerPoint. Цвета берутся из темы конкретного образца, а не из
//! оформления приложения. В UI уходят только типизированные числа, цвета и растры.
use super::*;

pub(super) fn related(zip: &ZipArchive, part: &str, kind: &str) -> Option<String> {
    let (dir, rel) = rels_path(part);
    let rels = zip.read_exact_bounded(&rel, 2 << 20)?;
    for tok in xml_iter(std::str::from_utf8(&rels).ok()?) {
        if let Tok::Tag(t) = tok {
            if ln(t.name) == "Relationship"
                && !t.closing
                && t.attr("TargetMode").as_deref() != Some("External")
                && t.attr("Type").as_deref().and_then(|v| v.rsplit('/').next()) == Some(kind)
            {
                let target = t.attr("Target")?;
                if !target.contains([':', '\\', '?', '#']) {
                    return super::super::office::ppt_part(&dir, &target);
                }
            }
        }
    }
    None
}

/// Cache the common master/layout/theme. Charge XML per *use*, even when
/// cached: decks that repeat a large master must not produce unbounded output.
pub(super) struct Parts {
    cache: HashMap<String, std::rc::Rc<El>>,
    remaining: usize,
}
impl Parts {
    pub(super) fn new() -> Self {
        Self {
            cache: HashMap::new(),
            remaining: 96 << 20,
        }
    }
    pub(super) fn get(
        &mut self,
        zip: &ZipArchive,
        path: &str,
        cache: bool,
    ) -> Result<std::rc::Rc<El>, String> {
        if path.is_empty() {
            return Ok(std::rc::Rc::new(root("")));
        }
        let size = zip
            .raw(path)
            .ok_or("Не найдена внутренняя часть презентации")?
            .2;
        if size > 8 << 20 || size > self.remaining {
            return Err(
                "Слишком сложная презентация: предел 8 МБ XML на часть и 96 МБ на представление"
                    .into(),
            );
        }
        self.remaining -= size;
        if let Some(tree) = self.cache.get(path) {
            return Ok(tree.clone());
        }
        let bytes = zip
            .read_exact_bounded(path, size)
            .ok_or("Не удалось прочитать часть презентации")?;
        let tree = std::rc::Rc::new(checked_tree(
            std::str::from_utf8(&bytes).map_err(|_| "Некорректная кодировка XML презентации")?,
        )?);
        if cache && self.cache.len() < 96 {
            self.cache.insert(path.to_owned(), tree.clone());
        }
        Ok(tree)
    }
}

pub(super) fn colors(theme: &El, master: &El, layout: &El, slide: &El) -> HashMap<String, String> {
    let mut m: HashMap<String, String> = [
        ("lt1", "FFFFFF"),
        ("dk1", "000000"),
        ("lt2", "EEECE1"),
        ("dk2", "1F497D"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect();
    if let Some(cs) = theme.deep("clrScheme") {
        for c in cs.els() {
            if let Some(v) = dml_color(Some(c), &m) {
                m.insert(c.local().into(), v[1..].into());
            }
        }
    }
    let master_map = master.deep("clrMap");
    fn override_map(part: &El) -> Option<&El> {
        part.deep("clrMapOvr")
            .and_then(|o| o.kid("overrideClrMapping"))
    }
    let mut remap = HashMap::new();
    for (n, d) in [
        ("bg1", "lt1"),
        ("bg2", "lt2"),
        ("tx1", "dk1"),
        ("tx2", "dk2"),
        ("accent1", "accent1"),
        ("accent2", "accent2"),
        ("accent3", "accent3"),
        ("accent4", "accent4"),
        ("accent5", "accent5"),
        ("accent6", "accent6"),
        ("hlink", "hlink"),
        ("folHlink", "folHlink"),
    ] {
        let map = if slide.deep("masterClrMapping").is_some() {
            master_map
        } else {
            override_map(slide)
                .or_else(|| override_map(layout))
                .or(master_map)
        };
        let k = map.and_then(|m| m.attr(n)).unwrap_or_else(|| d.into());
        if let Some(v) = m.get(&k) {
            remap.insert(n.to_string(), v.clone());
        }
    }
    m.extend(remap);
    m
}

// Preserve opacity independently of the theme RGB (which is also used to
// decide text visibility). A shape with a translucent fill is not itself
// translucent: its text, outline and the objects below it stay independent.
fn color_alpha(holder: &El, inherited: f64) -> f64 {
    let Some(c) = holder
        .els()
        .find(|c| matches!(c.local(), "srgbClr" | "schemeClr" | "sysClr" | "prstClr"))
    else {
        return 1.;
    };
    let mut a = if c.local() == "schemeClr" && c.attr("val").as_deref() == Some("phClr") {
        inherited
    } else {
        1.
    };
    for m in c.els() {
        let v = m.num("val") / 100000.;
        a = match m.local() {
            "alpha" => v,
            "alphaMod" => a * v,
            "alphaOff" => a + v,
            _ => continue,
        }
        .clamp(0., 1.);
    }
    a
}

fn paint_color(e: &El, colors: &HashMap<String, String>, inherited: f64) -> Option<String> {
    let mut rgb = dml_color(Some(e), colors)?;
    let alpha = (255. * color_alpha(e, inherited)).round() as u8;
    if alpha != 255 {
        rgb.push_str(&format!("{alpha:02x}"));
    }
    Some(rgb)
}

fn fill(e: &El, colors: &HashMap<String, String>, inherited: f64) -> Json {
    match e.local() {
        "noFill" => Json::obj().with("none", true),
        "solidFill" => paint_color(e, colors, inherited)
            .map(|v| Json::obj().with("color", v))
            .unwrap_or(Json::Null),
        "gradFill" => {
            let Some(gs) = e.kid("gsLst") else {
                return Json::Null;
            };
            let mut stops: Vec<_> = gs
                .kids_named("gs")
                .take(64)
                .filter_map(|s| {
                    Some((
                        s.num("pos").clamp(0., 100000.) / 1000.,
                        paint_color(s, colors, inherited)?,
                    ))
                })
                .collect();
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            if stops.is_empty() {
                return Json::Null;
            }
            Json::obj()
                .with("color", stops[0].1.clone())
                .with(
                    "stops",
                    Json::Arr(
                        stops
                            .into_iter()
                            .map(|(p, c)| Json::obj().with("pos", p).with("color", c))
                            .collect(),
                    ),
                )
                .with(
                    "angle",
                    e.kid("lin").map(|l| l.num("ang") / 60000.).unwrap_or(0.),
                )
                .with("radial", e.kid("path").is_some())
        }
        "pattFill" => e
            .kid("bgClr")
            .or_else(|| e.kid("fgClr"))
            .and_then(|x| paint_color(x, colors, inherited))
            .map(|v| Json::obj().with("color", v))
            .unwrap_or(Json::Null),
        _ => Json::Null,
    }
}

fn paint_element(e: &El) -> Option<&El> {
    e.els().find(|c| {
        matches!(
            c.local(),
            "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill"
        )
    })
}

fn ref_paint(e: &El, ctx: &PCtx, line: bool) -> Json {
    let idx = e.num("idx") as usize;
    let (list, n) = match idx {
        1..=999 => (if line { "lnStyleLst" } else { "fillStyleLst" }, idx - 1),
        1001..=2000 if !line => ("bgFillStyleLst", idx - 1001),
        _ => return Json::Null,
    };
    let base = dml_color(Some(e), &ctx.colors);
    let Some(node) = ctx.theme.deep(list).and_then(|l| l.els().nth(n)) else {
        return base
            .map(|c| Json::obj().with("color", c))
            .unwrap_or(Json::Null);
    };
    let mut c = ctx.colors.clone();
    if let Some(v) = base {
        c.insert("phClr".into(), v[1..].into());
    }
    if line {
        paint_element(node)
            .map(|el| fill(el, &c, color_alpha(e, 1.)))
            .unwrap_or(Json::Null)
    } else {
        fill(node, &c, color_alpha(e, 1.))
    }
}

// Only uniform group paint can be reused as individual shape paint. An
// image/gradient mapped to the whole group must not be repeated in every child.
pub(super) fn group_fill(shape: &El, ctx: &PCtx) -> Json {
    match shape.kid("grpSpPr").and_then(paint_element) {
        Some(p) if p.local() == "grpFill" => ctx.group_fill.clone(),
        Some(p) if matches!(p.local(), "solidFill" | "noFill") => fill(p, &ctx.colors, 1.),
        _ => Json::Null,
    }
}

pub(super) fn shape_stroke(j: &mut Json, shape: &El, ctx: &PCtx) {
    let style = shape
        .path(&["style", "lnRef"])
        .map(|r| r.num("idx") as usize)
        .filter(|i| (1..=999).contains(i))
        .and_then(|i| ctx.theme.deep("lnStyleLst")?.els().nth(i - 1));
    for ln in [style, shape.path(&["spPr", "ln"])].into_iter().flatten() {
        if ln.attr("w").is_some() {
            j.set("linePt", (ln.num("w") / 12700.).clamp(0., 512.));
        }
        if let Some(v) = ln.kid("prstDash").and_then(|d| d.attr("val")) {
            j.set("dash", v);
        }
        for (src, key) in [("headEnd", "head"), ("tailEnd", "tail")] {
            if let Some(end) = ln.kid(src) {
                if let Some(v) = end.attr("type") {
                    j.set(key, v);
                }
                for (attr, suffix) in [("w", "Width"), ("len", "Length")] {
                    if let Some(v) = end
                        .attr(attr)
                        .filter(|v| matches!(v.as_str(), "sm" | "med" | "lg"))
                    {
                        j.set(&format!("{key}{suffix}"), v);
                    }
                }
            }
        }
    }
}

pub(super) fn shape_paint(shape: &El, ctx: &PCtx, line: bool) -> Json {
    let direct = shape
        .kid("spPr")
        .and_then(|p| if line { p.kid("ln") } else { Some(p) })
        .and_then(paint_element);
    if let Some(p) = direct {
        return if p.local() == "grpFill" {
            ctx.group_fill.clone()
        } else {
            fill(p, &ctx.colors, 1.)
        };
    }
    shape
        .kid("style")
        .and_then(|s| s.kid(if line { "lnRef" } else { "fillRef" }))
        .map(|e| ref_paint(e, ctx, line))
        .unwrap_or(Json::Null)
}

pub(super) fn background(ctx: &mut PCtx, part: &str, el: &El) -> Option<Json> {
    let bg = el.els().next()?.path(&["cSld", "bg"])?;
    if let Some(r) = bg.kid("bgRef") {
        let e = ref_paint(r, ctx, false);
        if !e.is_null() {
            return Some(e);
        }
        // В матрице фонов возможен и встроенный растр; связь относительно темы.
        let idx = r.num("idx") as usize;
        let f = if idx > 1000 {
            ctx.theme.deep("bgFillStyleLst")?.els().nth(idx - 1001)?
        } else {
            ctx.theme
                .deep("fillStyleLst")?
                .els()
                .nth(idx.checked_sub(1)?)?
        };
        return image_bg(ctx.media.zip, &ctx.theme_path, f, &mut ctx.media.budget);
    }
    let f = paint_element(bg.kid("bgPr")?)?;
    if f.local() == "blipFill" {
        image_bg(ctx.media.zip, part, f, &mut ctx.media.budget)
    } else {
        Some(fill(f, &ctx.colors, 1.))
    }
}

fn image_bg(zip: &ZipArchive, part: &str, fill: &El, budget: &mut usize) -> Option<Json> {
    let rid = fill.kid("blip")?.attr("r:embed")?;
    let (dir, path) = rels_path(part);
    let rels = super::super::office::ppt_rels(zip, &path);
    let path = super::super::office::ppt_part(&dir, rels.get(&rid)?)?;
    raster_part(zip, &path, budget).map(|url| Json::obj().with("image", url))
}

pub(super) fn raster_part(zip: &ZipArchive, path: &str, budget: &mut usize) -> Option<String> {
    let bytes = zip.read_exact_bounded(path, (*budget).min(10 << 20))?;
    let url = raster_url(&bytes).ok()?;
    *budget -= bytes.len();
    Some(url)
}

pub(super) fn placeholder<'a>(root: &'a El, ph: &(String, String), by_idx: bool) -> Option<&'a El> {
    let st = root.els().next()?.path(&["cSld", "spTree"])?;
    if by_idx {
        // По спецификации при отсутствии idx подразумевается 0.
        let idx = if ph.1.is_empty() { "0" } else { ph.1.as_str() };
        if let Some(m) = st.els().find(|s| {
            ph_of(s).is_some_and(|p| {
                if p.1.is_empty() {
                    idx == "0" && ph_norm(&p.0) == ph_norm(&ph.0)
                } else {
                    p.1 == idx
                }
            })
        }) {
            return Some(m);
        }
    }
    st.els()
        .find(|s| ph_of(s).is_some_and(|p| ph_norm(&p.0) == ph_norm(&ph.0)))
}

pub(super) fn tx_font(theme: &El, family: &str) -> String {
    let kind = match family {
        "+mj-lt" => "majorFont",
        "+mn-lt" => "minorFont",
        s => return s.chars().take(96).collect(),
    };
    theme
        .deep("fontScheme")
        .and_then(|f| f.path(&[kind, "latin"]))
        .and_then(|l| l.attr("typeface"))
        .unwrap_or_default()
}

pub(super) fn text_props(r: &mut Json, pr: &El, ctx: &PCtx, scale: f64) {
    for k in ["b", "i", "u", "strike"] {
        if let Some(v) = pr.attr(k) {
            r.set(
                if k == "strike" { "s" } else { k },
                !matches!(v.as_str(), "0" | "false" | "none" | "noStrike"),
            );
        }
    }
    let sz = pr.num("sz") / 100.;
    if sz > 0. {
        r.set("sz", (sz.clamp(1., 4000.) * scale * 10.).round() / 10.);
    }
    if let Some(c) = dml_color(pr.kid("solidFill"), &ctx.colors) {
        r.set("color", c);
    }
    if let Some(font) = pr.kid("latin").and_then(|e| e.attr("typeface")) {
        r.set("font", tx_font(ctx.theme, &font));
    }
}

pub(super) fn transform(j: &mut Json, shape: &El) {
    if let Some(x) = shape
        .kid("xfrm")
        .or_else(|| shape.path(&["spPr", "xfrm"]))
        .or_else(|| shape.path(&["grpSpPr", "xfrm"]))
    {
        let r = (x.num("rot") / 60000.) % 360.;
        if r != 0. {
            j.set("rot", r);
        }
        for (attr, key) in [("flipH", "flipH"), ("flipV", "flipV")] {
            if matches!(x.attr(attr).as_deref(), Some("1" | "true")) {
                j.set(key, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_master_theme_are_read_without_decorations_becoming_editable() {
        let mut zip = ZipWriter::new();
        let link = |id: &str, kind: &str, target: &str| {
            format!(
                r#"<Relationships><Relationship Id="{id}" Type="pkg/{kind}" Target="{target}"/></Relationships>"#
            )
        };
        zip.add_str("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId r:id="s"/></p:sldIdLst><p:sldSz cx="1000000" cy="500000"/></p:presentation>"#);
        zip.add_str(
            "ppt/_rels/presentation.xml.rels",
            &link("s", "slide", "slides/slide2.xml"),
        );
        zip.add_str(
            "ppt/slides/_rels/slide2.xml.rels",
            &link("l", "slideLayout", "../slideLayouts/l.xml"),
        );
        zip.add_str(
            "ppt/slideLayouts/_rels/l.xml.rels",
            &link("m", "slideMaster", "../slideMasters/m.xml"),
        );
        zip.add_str(
            "ppt/slideMasters/_rels/m.xml.rels",
            &link("t", "theme", "../theme/custom.xml"),
        );
        zip.add_str("ppt/theme/custom.xml", r#"<a:theme><a:themeElements><a:clrScheme><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:accent1><a:srgbClr val="316288"/></a:accent1></a:clrScheme><a:fontScheme><a:majorFont><a:latin typeface="Carlito"/></a:majorFont></a:fontScheme></a:themeElements></a:theme>"#);
        let xfrm =
            r#"<a:xfrm><a:off x="100000" y="50000"/><a:ext cx="800000" cy="300000"/></a:xfrm>"#;
        let ph = r#"<p:nvSpPr><p:nvPr><p:ph type="title" idx="4"/></p:nvPr></p:nvSpPr>"#;
        let decoration = format!(
            r#"<p:sp><p:spPr>{xfrm}<a:prstGeom prst="hexagon"/><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></p:spPr><p:txBody><a:p><a:r><a:t>Знак образца</a:t></a:r></a:p></p:txBody></p:sp>"#
        );
        zip.add_str("ppt/slideMasters/m.xml",&format!(r#"<p:sldMaster><p:cSld><p:bg><p:bgPr><a:gradFill><a:gsLst><a:gs pos="0"><a:schemeClr val="accent1"/></a:gs><a:gs pos="100000"><a:srgbClr val="17243C"/></a:gs></a:gsLst><a:lin ang="5400000"/></a:gradFill></p:bgPr></p:bg><p:spTree>{decoration}<p:sp>{ph}<p:spPr>{xfrm}<a:prstGeom prst="roundRect"/><a:solidFill><a:schemeClr val="accent1"><a:alpha val="40000"/></a:schemeClr></a:solidFill></p:spPr><p:txBody><a:p><a:r><a:t>НЕ показывать текст образца</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap tx1="lt1"/><p:txStyles><p:titleStyle><a:lvl1pPr algn="ctr"><a:defRPr sz="3600" b="1"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle></p:txStyles></p:sldMaster>"#));
        zip.add_str("ppt/slideLayouts/l.xml",&format!("<p:sldLayout><p:cSld><p:spTree><p:sp>{ph}<p:spPr/></p:sp></p:spTree></p:cSld></p:sldLayout>"));
        zip.add_str("ppt/slides/slide2.xml",r#"<p:sld><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph idx="4"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:p><a:r><a:t>Отчёт</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#);
        let bytes = zip.finish();
        let m = pptx_model(&bytes).unwrap();
        let slide = &m.get("slides").as_arr()[0];
        let bg = slide.get("background");
        assert_eq!(bg.get("angle").f64_or(-1.), 90.);
        assert_eq!(
            bg.get("stops").as_arr()[0].get("color").as_str(),
            Some("#316288")
        );
        let shapes = slide.get("shapes").as_arr();
        assert_eq!(shapes.len(), 2);
        let decoration = &shapes[0];
        assert_eq!(decoration.get("geom").as_str(), Some("hexagon"));
        let templ = &decoration.get("paras").as_arr()[0];
        assert_eq!(templ.get("pi").f64_or(0.), -1.);
        assert!(templ.get("locked").bool_or(false));
        let shape = &shapes[1];
        assert_eq!(shape.get("geom").as_str(), Some("roundRect"));
        assert_eq!(shape.get("fill").as_str(), Some("#31628866"));
        assert_eq!(shape.get("x").f64_or(0.), 10.);
        let para = &shape.get("paras").as_arr()[0];
        let run = &para.get("runs").as_arr()[0];
        assert_eq!(para.get("pi").f64_or(-1.), 0.);
        assert_eq!(para.get("align").as_str(), Some("center"));
        assert_eq!(run.get("sz").f64_or(0.), 36.);
        assert_eq!(run.get("color").as_str(), Some("#ffffff"));
        assert!(run.get("b").bool_or(false));
        assert!(!run.get("hidden").bool_or(false));
        assert_eq!(run.get("font").as_str(), Some("Carlito"));
        let input = super::super::super::office::from_pptx(&bytes);
        assert!(input.marked.contains("Отчёт"));
        assert!(!input.marked.contains("Знак образца"));
        assert!(!input.marked.to_lowercase().contains("скрыт"));
    }
}
