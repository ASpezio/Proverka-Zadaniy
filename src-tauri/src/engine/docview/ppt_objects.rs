//! Пассивное чтение объектов PowerPoint: график из сохранённых данных, SmartArt
//! из модели и, при наличии, из последнего сохранённого чертежа Office.
//! Текст для преподавателя и для модели строится из одной и той же части файла.

use super::*;
use std::collections::{HashMap, HashSet};

const MAX_PART: usize = 2 * 1024 * 1024;
const MAX_LABELS: usize = 512;
const MAX_TEXT: usize = 32_768;

fn clip(s: &str, chars: usize) -> String {
    let v: String = s.chars().take(chars).collect();
    if v.len() != s.len() {
        format!("{v}…")
    } else {
        v
    }
}

fn read_xml(zip: &ZipArchive<'_>, path: &str, budget: &mut usize) -> Option<String> {
    let b = zip.read_exact_bounded(path, MAX_PART.min(*budget))?;
    *budget -= b.len();
    String::from_utf8(b).ok()
}

fn label_of(pt: &El) -> String {
    let mut paragraphs = Vec::new();
    if let Some(body) = pt.kid("t") {
        for p in body.kids_named("p") {
            let mut s = String::new();
            for run in p.els() {
                if run.local() == "br" {
                    s.push(' ');
                } else if let Some(t) = run.kid("t") {
                    s.push_str(&t.text());
                }
            }
            if !s.trim().is_empty() {
                paragraphs.push(s);
            }
        }
    }
    clip(&paragraphs.join(" "), 1024)
}

struct Diagram {
    items: Vec<Json>,
    text: String,
}

fn diagram(data: &El) -> Diagram {
    let mut pts: Vec<(String, String, String)> = Vec::new();
    if let Some(list) = data.kid("ptLst") {
        for pt in list.kids_named("pt").take(MAX_LABELS * 4) {
            let Some(id) = pt.attr("modelId") else {
                continue;
            };
            let kind = pt.attr("type").unwrap_or_else(|| "node".to_string());
            if matches!(kind.as_str(), "doc" | "node" | "asst") {
                pts.push((id, kind, label_of(pt)));
            }
        }
    }
    let indices: HashMap<_, _> = pts
        .iter()
        .enumerate()
        .map(|(i, p)| (p.0.as_str(), i))
        .collect();
    let mut edges = vec![vec![]; pts.len()];
    let mut incoming = vec![0usize; pts.len()];
    let mut links = HashSet::new();
    let mut lost_parent = false;
    if let Some(list) = data.kid("cxnLst") {
        for cx in list.kids_named("cxn").take(MAX_LABELS * 8) {
            if cx.attr("type").as_deref().is_some_and(|s| s != "parOf") {
                continue;
            }
            let (Some(a), Some(b)) = (cx.attr("srcId"), cx.attr("destId")) else {
                lost_parent = true;
                continue;
            };
            if let (Some(&a), Some(&b)) = (indices.get(a.as_str()), indices.get(b.as_str())) {
                if links.insert((a, b)) {
                    edges[a].push((cx.num("srcOrd") as usize, b));
                    incoming[b] += 1;
                }
            } else {
                lost_parent = true;
            }
        }
    }
    for e in &mut edges {
        e.sort_by_key(|x| x.0);
    }
    // Сначала корни в порядке файла, затем несвязанные точки. Циклы, повторы
    // связей и повреждённые идентификаторы не размножают подписи.
    let mut degree = incoming.clone();
    let mut queue: Vec<usize> = (0..degree.len()).filter(|&i| degree[i] == 0).collect();
    let mut visited = 0;
    while let Some(i) = queue.pop() {
        visited += 1;
        for &(_, j) in &edges[i] {
            degree[j] -= 1;
            if degree[j] == 0 {
                queue.push(j);
            }
        }
    }
    let tree_known = !lost_parent
        && visited == pts.len()
        && indices.len() == pts.len()
        && incoming.iter().all(|n| *n <= 1);
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut text = if tree_known {
        "Схема SmartArt:"
    } else {
        "Схема SmartArt: иерархия неоднозначна; ниже перечислены подписи без уровней:"
    }
    .to_string();
    let roots = (0..pts.len())
        .filter(|&i| tree_known && incoming[i] == 0)
        .chain(0..pts.len());
    for r in roots {
        let mut stack = vec![(r, 0usize)];
        while let Some((i, d)) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            let (_, kind, s) = &pts[i];
            let has = kind != "doc" && !s.trim().is_empty();
            if has {
                if items.len() >= MAX_LABELS || text.len() + s.len() > MAX_TEXT {
                    text.push_str("\n… список сокращён");
                    return Diagram { items, text };
                }
                // Grading normalizes leading whitespace, so keep the hierarchy
                // explicit in text as well as in the visual node model.
                if tree_known {
                    text.push_str(&format!("\n• Уровень {}: {}", d + 1, s.trim()));
                } else {
                    text.push_str(&format!("\n• {}", s.trim()));
                }
                items.push(Json::obj().with("d", d.min(12)).with("t", s.trim()));
            }
            if !tree_known {
                continue;
            }
            stack.extend(
                edges[i]
                    .iter()
                    .rev()
                    .map(|&(_, j)| (j, d + usize::from(has))),
            );
        }
    }
    if items.is_empty() {
        text.push_str(" в модели нет текстовых узлов.");
    }
    Diagram { items, text }
}

/// Only geometry explicitly stored on this slide. Shapes from the master,
/// background, SmartArt cache and alternative copies are not student evidence.
pub(in super::super) fn shape_inventory(xml: &str) -> String {
    use std::collections::BTreeMap;
    type Counts = BTreeMap<String, usize>;

    fn hidden(el: &El, nv: &str) -> bool {
        el.path(&[nv, "cNvPr"])
            .and_then(|p| p.attr("hidden"))
            .is_some_and(|s| matches!(s.as_str(), "1" | "true" | "on"))
    }
    fn walk(tree: &El, counts: &mut Counts, remaining: &mut usize) {
        for s in tree.els() {
            if *remaining == 0 {
                break;
            }
            match s.local() {
                "grpSp" if !hidden(s, "nvGrpSpPr") => walk(s, counts, remaining),
                "AlternateContent" => {
                    if let Some(branch) = s.kid("Choice").or_else(|| s.kid("Fallback")) {
                        walk(branch, counts, remaining);
                    }
                }
                "sp" | "cxnSp" => {
                    let connector = s.local() == "cxnSp";
                    let nv = if connector { "nvCxnSpPr" } else { "nvSpPr" };
                    if hidden(s, nv) {
                        continue;
                    }
                    let explicit = s
                        .path(&["spPr", "prstGeom"])
                        .and_then(|e| e.attr("prst"))
                        .filter(|s| {
                            !s.is_empty()
                                && s.len() <= 64
                                && s.bytes().all(|c| c.is_ascii_alphanumeric())
                        });
                    let label = if let Some(preset) = explicit {
                        if connector {
                            format!("соединитель ({preset})")
                        } else {
                            preset
                        }
                    } else if s.path(&["spPr", "custGeom"]).is_some() {
                        if connector {
                            "соединитель (произвольная геометрия)"
                        } else {
                            "произвольная геометрия"
                        }
                        .into()
                    } else if connector {
                        "соединитель".into()
                    } else {
                        continue;
                    };
                    // Textboxes often contain an automatic rect preset. Do not
                    // communicate it as a student-drawn diagram shape.
                    let label = if s
                        .path(&["nvSpPr", "cNvSpPr"])
                        .and_then(|e| e.attr("txBox"))
                        .is_some_and(|s| matches!(s.as_str(), "1" | "true" | "on"))
                    {
                        format!("текстовое поле ({label})")
                    } else {
                        label
                    };
                    let label = if counts.len() >= 48 && !counts.contains_key(&label) {
                        "другие типы".into()
                    } else {
                        label
                    };
                    *counts.entry(label).or_default() += 1;
                    *remaining -= 1;
                }
                _ => {}
            }
        }
    }
    if !["prstGeom", "custGeom", "cxnSp"]
        .iter()
        .any(|name| xml.contains(name))
    {
        return String::new();
    }
    // A very large or malformed slide still goes through the streaming text
    // reader. Do not silently call it empty just because geometry was skipped.
    if xml.len() > 8 << 20 {
        return "Геометрия слайда не проверена: превышен предел размера XML.".into();
    }
    let Ok(slide) = checked_tree(xml) else {
        return "Не удалось проверить геометрию слайда по XML.".into();
    };
    let Some(tree) = slide.path(&["sld", "cSld", "spTree"]) else {
        return String::new();
    };
    let mut counts = Counts::new();
    let mut remaining = 2048;
    walk(tree, &mut counts, &mut remaining);
    if counts.is_empty() {
        return String::new();
    }
    let list = counts
        .into_iter()
        .map(|(k, n)| format!("{k}: {n}"))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "Фигуры, явно заданные на слайде (тип и количество): {list}{}.",
        if remaining == 0 {
            "; предел описания: 2048 фигур"
        } else {
            ""
        }
    )
}

fn fallback(kind: char, message: &str) -> Json {
    let caption = if kind == 'C' {
        "Диаграмма"
    } else {
        "SmartArt"
    };
    Json::obj()
        .with("t", "objectText")
        .with("objectText", format!("{caption}: {message}"))
}

/// The chart lives in a separate part but inherits the slide's theme. Prefer
/// authored series colours; a pie's explicit point styling is indexed by idx.
fn chart_style(model: &mut Json, chart: &El, colors: &HashMap<String, String>) {
    const DEFAULTS: [&str; 6] = ["4472c4", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47"];
    let accents: Vec<String> = DEFAULTS
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let c = colors
                .get(&format!("accent{}", i + 1))
                .map(String::as_str)
                .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .unwrap_or(f);
            format!("#{}", c.to_ascii_lowercase())
        })
        .collect();
    let mut palette = accents.clone();
    let mut i = 0;
    if let Some(plot) = chart.kid("plotArea") {
        for kind in plot.els().filter(|e| e.local().ends_with("Chart")) {
            for ser in kind.kids_named("ser").take(10) {
                if i >= 10 {
                    break;
                }
                let sp = ser.kid("spPr");
                let color = dml_color(sp.and_then(|s| s.kid("solidFill")), colors)
                    .or_else(|| dml_color(sp.and_then(|s| s.path(&["ln", "solidFill"])), colors));
                if palette.len() <= i {
                    palette.push(accents[i % accents.len()].clone());
                }
                if let Some(c) = color {
                    palette[i] = c;
                }
                if matches!(kind.local(), "pieChart" | "doughnutChart") {
                    for dp in ser.kids_named("dPt").take(500) {
                        let Some(idx) = dp
                            .kid("idx")
                            .and_then(|e| e.attr("val"))
                            .and_then(|s| s.parse::<usize>().ok())
                            .filter(|n| *n < 500)
                        else {
                            continue;
                        };
                        if let Some(c) = dml_color(dp.path(&["spPr", "solidFill"]), colors) {
                            while palette.len() <= idx {
                                palette.push(accents[palette.len() % accents.len()].clone());
                            }
                            palette[idx] = c;
                        }
                    }
                }
                i += 1;
            }
        }
    }
    model.set("palette", palette);
    model.set("hasLegend", chart.kid("legend").is_some());
}

/// A chart with two numeric axes (or a logarithmic/reversed one) must not
/// silently plot its values on a single guessed linear scale.
fn chart_axis(plot: &El) -> Result<Option<Json>, ()> {
    let mut axes = plot.kids_named("valAx");
    let Some(a) = axes.next() else {
        return Ok(None);
    };
    if axes.next().is_some() {
        return Err(());
    }
    let scaling = a.kid("scaling");
    if scaling.is_some_and(|s| {
        s.kid("logBase").is_some()
            || s.kid("orientation").and_then(|e| e.attr("val")).as_deref() == Some("maxMin")
    }) {
        return Err(());
    }
    let mut axis = Json::obj();
    let mut range = [None; 2];
    for (i, key) in ["min", "max", "majorUnit"].iter().enumerate() {
        let n = if i < 2 {
            scaling.and_then(|s| s.kid(key))
        } else {
            a.kid(key)
        };
        if let Some(el) = n {
            let v = el
                .attr("val")
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|f| f.is_finite() && f.abs() <= 1e100 && (*f == 0. || f.abs() >= 1e-300))
                .ok_or(())?;
            if i == 2 && v <= 0. {
                return Err(());
            }
            axis.set(key, v);
            if i < 2 {
                range[i] = Some(v);
            }
        }
    }
    if matches!(range,[Some(l),Some(h)] if l>=h) {
        return Err(());
    }
    Ok((!axis.as_obj().is_empty()).then_some(axis))
}

fn basic_chart(xml: &str, root: &El, colors: Option<&HashMap<String, String>>) -> Json {
    let mut pts = vec![];
    root.all("pt", &mut pts);
    if pts.len() > 12000
        || pts.iter().any(|pt| {
            pt.attr("idx")
                .is_some_and(|idx| idx.parse::<usize>().map_or(true, |i| i > 100_000))
        })
    {
        return fallback('C', "данных слишком много для просмотра; сверьте оригинал.");
    }
    let extra = super::super::office::chart_text(xml);
    let mut text = clip(&extra, MAX_TEXT);
    if let Some(data) = root.kid("chartData") {
        // ChartEx: значения в cx:lvl/cx:pt записаны непосредственно текстом,
        // без c:v; разные уровни категорий нельзя соединять по позиции наугад.
        for group in data.kids_named("data").take(32) {
            for dim in group
                .els()
                .filter(|c| matches!(c.local(), "numDim" | "strDim"))
                .take(16)
            {
                for lvl in dim.kids_named("lvl").take(16) {
                    let cells: Vec<String> = lvl
                        .kids_named("pt")
                        .take(60)
                        .map(|p| {
                            let v = clip(&p.text(), 160);
                            match p.attr("idx") {
                                Some(i) => format!("{}: {}", clip(&i, 12), v),
                                None => v,
                            }
                        })
                        .collect();
                    if !cells.is_empty() && text.len() < MAX_TEXT {
                        let name = lvl
                            .attr("name")
                            .or_else(|| dim.attr("type"))
                            .unwrap_or_default();
                        text.push_str(&format!("\n{}: {}", clip(&name, 100), cells.join("; ")));
                    }
                }
            }
        }
        text.push_str("\nПоказаны данные ChartEx, не исходное оформление графика.");
        return Json::obj()
            .with("t", "objectText")
            .with("objectText", clip(&text, MAX_TEXT + 128));
    }
    let mut drawable = true;
    let mut axis = None;
    if let Some(plot) = root.path(&["chart", "plotArea"]) {
        match chart_axis(plot) {
            Ok(a) => axis = a,
            Err(()) => drawable = false,
        }
        for chart in plot.els().filter(|c| c.local().ends_with("Chart")) {
            if !matches!(
                chart.local(),
                "barChart"
                    | "lineChart"
                    | "pieChart"
                    | "doughnutChart"
                    | "areaChart"
                    | "scatterChart"
            ) {
                drawable = false;
            }
            if chart
                .kid("grouping")
                .and_then(|g| g.attr("val"))
                .is_some_and(|v| matches!(v.as_str(), "stacked" | "percentStacked"))
            {
                drawable = false;
            }
            // Текущий SVG-просмотр строит точку по порядку, а не координате X.
            if chart.local() == "scatterChart" {
                drawable = false;
            }
            // Пределы общего построителя — 10 рядов, 500 точек в ряду.
            if chart.kids_named("ser").count() > 10 || pts.iter().any(|pt| pt.num("idx") >= 500.0) {
                drawable = false;
            }
        }
    }
    let mut model = chart_model(xml);
    let series = model.get("series").as_arr();
    let any = series
        .iter()
        .flat_map(|s| s.get("vals").as_arr())
        .any(|x| x.as_f64().is_some_and(f64::is_finite));
    if series.len() > 10
        || series.iter().flat_map(|s| s.get("vals").as_arr()).any(|v| {
            v.as_f64().is_some_and(|x| {
                !x.is_finite() || x.abs() > 1e100 || (x != 0.0 && x.abs() < 1e-300)
            })
        })
    {
        drawable = false;
    }
    if any && drawable {
        if let Some(a) = axis {
            model.set("axis", a);
        }
        if let (Some(c), Some(colors)) = (root.kid("chart"), colors) {
            chart_style(&mut model, c, colors);
        }
        Json::obj()
            .with("t", "chart")
            .with("chart", model)
            .with("objectText", text)
    } else {
        text.push_str(if any {
            "\nПоказаны сохранённые значения, не исходная геометрия графика."
        } else {
            "\nВ файле нет доступных значений для построения графика."
        });
        Json::obj().with("t", "objectText").with("objectText", text)
    }
}

struct ReadObject {
    obj: Json,
    drawing: Option<(String, El)>,
}

fn read_object(
    zip: &ZipArchive<'_>,
    path: &str,
    kind: char,
    budget: &mut usize,
    colors: Option<&HashMap<String, String>>,
    owner: (&str, &HashMap<String, String>),
) -> Option<ReadObject> {
    let xml = read_xml(zip, path, budget)?;
    let tree = checked_tree(&xml).ok()?;
    if kind == 'C' {
        return Some(ReadObject {
            obj: basic_chart(&xml, tree.kid("chartSpace")?, colors),
            drawing: None,
        });
    }
    let root = tree.kid("dataModel")?;
    let Diagram {
        mut items,
        mut text,
    } = diagram(root);
    // MS-ODRAWXML 2.1.3: relId может принадлежать слайду/макету/образцу,
    // а у других производителей — самому diagramData. rId локален для части:
    // не берём произвольный drawing по имени, номеру или первой найденной связи.
    let mut extensions = Vec::new();
    if let Some(list) = root.kid("extLst") {
        list.all("dataModelExt", &mut extensions);
    }
    let ids: HashSet<_> = extensions
        .into_iter()
        .filter(|e| e.attr("_pvDiagramDrawing").as_deref() == Some("true"))
        .filter_map(|e| e.attr("relId"))
        .filter(|v| !v.is_empty() && v.len() <= 256)
        .collect();
    let drawing = (ids.len() == 1)
        .then(|| ids.into_iter().next())
        .flatten()
        .and_then(|id| {
            let (dir, rp) = rels_path(path);
            let local = super::super::office::ppt_rels(zip, &rp);
            let mut found = None;
            let mut seen = HashSet::new();
            for (dir, rels) in [owner, (dir.as_str(), &local)] {
                let Some(p) = rels
                    .get(&id)
                    .and_then(|target| super::super::office::ppt_part(dir, target))
                else {
                    continue;
                };
                if !p.to_ascii_lowercase().ends_with(".xml") || !seen.insert(p.clone()) {
                    continue;
                }
                let Some(tree) = read_xml(zip, &p, budget).and_then(|xml| checked_tree(&xml).ok())
                else {
                    continue;
                };
                let Some(st) = tree
                    .kid("drawing")
                    .filter(|d| d.attr("_pvDiagramDrawing").as_deref() == Some("true"))
                    .and_then(|d| d.kid("spTree"))
                else {
                    continue;
                };
                // При коллизии rId разные объекты на одном слайде не должны
                // получить рисунок соседа. modelId связывает чертёж с точками
                // его собственной модели. При отсутствии меток остаётся явная связь.
                let ids: HashSet<_> = root
                    .kid("ptLst")
                    .into_iter()
                    .flat_map(|l| l.kids_named("pt"))
                    .take(MAX_LABELS * 8)
                    .filter_map(|pt| pt.attr("modelId"))
                    .map(|id| id.to_ascii_lowercase())
                    .collect();
                let mut shapes = Vec::new();
                st.all("sp", &mut shapes);
                let mut tagged = shapes
                    .into_iter()
                    .take(MAX_LABELS * 4)
                    .filter_map(|s| s.attr("modelId"))
                    .peekable();
                if !ids.is_empty()
                    && tagged.peek().is_some()
                    && !tagged.any(|v| ids.contains(&v.to_ascii_lowercase()))
                {
                    continue;
                }
                if found.is_some() {
                    return None;
                } // два разных кэша с одинаковым rId — не угадываем
                found = Some((p, tree));
            }
            found
        });
    if items.is_empty() {
        if let Some((_, tree)) = &drawing {
            let mut labels = Vec::new();
            tree.all("txBody", &mut labels);
            text = "SmartArt (подписи из сохранённого рисунка):".into();
            for body in labels.into_iter().take(MAX_LABELS) {
                let mut pars = Vec::new();
                body.all("p", &mut pars);
                for p in pars {
                    let mut ts = Vec::new();
                    p.all("t", &mut ts);
                    let label = clip(&ts.iter().map(|t| t.text()).collect::<String>(), 1024);
                    if !label.trim().is_empty()
                        && text.len() + label.len() < MAX_TEXT
                        && items.len() < MAX_LABELS
                    {
                        text.push_str(&format!("\n• {label}"));
                        items.push(Json::obj().with("d", 0).with("t", label));
                    }
                }
            }
            if items.is_empty() {
                text.push_str(" нет доступных подписей.");
            }
        }
    }
    let obj = if items.is_empty() && drawing.is_none() {
        fallback(
            'D',
            "текст и сохранённый рисунок недоступны; сверьте оригинал.",
        )
    } else {
        Json::obj()
            .with("t", "smart")
            .with("smart", Json::obj().with("items", items))
            .with("objectText", text)
    };
    Some(ReadObject { obj, drawing })
}

pub(in super::super) fn evidence(
    zip: &ZipArchive<'_>,
    dir: &str,
    rels: &HashMap<String, String>,
    rid: &str,
    kind: char,
    budget: &mut usize,
) -> String {
    rels.get(rid)
        .and_then(|t| super::super::office::ppt_part(dir, t))
        .and_then(|path| read_object(zip, &path, kind, budget, None, (dir, rels)))
        .map_or_else(
            || fallback(kind, "нет доступной внутренней части; сверьте оригинал."),
            |o| o.obj,
        )
        .get("objectText")
        .str_or("")
}

fn children(ctx: &mut PCtx, drawing: &El, part: &str, frame: &El) -> Vec<Json> {
    let Some(st) = drawing.path(&["drawing", "spTree"]) else {
        return vec![];
    };
    // Читается только сохранённый пассивный рисунок, без повторного входа
    // в объект, без OLE/ActiveX и без подмены текста исходного слайда при правке.
    if st.deep("graphicFrame").is_some() || st.deep("oleObj").is_some() {
        return vec![];
    }
    let Some((_, _, frame_w, frame_h)) = xfrm_of(frame) else {
        return vec![];
    };
    let gx = st.path(&["grpSpPr", "xfrm"]);
    let orig = gx.and_then(|g| g.kid("chOff"));
    let ext = gx.and_then(|g| g.kid("chExt"));
    let cw = ext
        .map(|e| e.num("cx"))
        .filter(|v| *v > 0.0)
        .unwrap_or(frame_w)
        .max(1.0);
    let ch = ext
        .map(|e| e.num("cy"))
        .filter(|v| *v > 0.0)
        .unwrap_or(frame_h)
        .max(1.0);
    let x = Xf {
        sx: 1.,
        sy: 1.,
        dx: -orig.map(|v| v.num("x")).unwrap_or(0.),
        dy: -orig.map(|v| v.num("y")).unwrap_or(0.),
    };
    let (dir, rp) = rels_path(part);
    let rels = super::super::office::ppt_rels(ctx.media.zip, &rp);
    let template = std::mem::replace(&mut ctx.template, true);
    let pi = std::mem::take(&mut ctx.pi);
    let rels = std::mem::replace(&mut ctx.rels, rels);
    let dir = std::mem::replace(&mut ctx.dir, dir);
    let cw = std::mem::replace(&mut ctx.cw, cw);
    let ch = std::mem::replace(&mut ctx.ch, ch);
    let mut items = Vec::new();
    p_shapes(ctx, st, x, &mut items);
    ctx.cw = cw;
    ctx.ch = ch;
    ctx.dir = dir;
    ctx.rels = rels;
    ctx.pi = pi;
    ctx.template = template;
    items
}

pub(super) fn object(ctx: &mut PCtx, frame: &El) -> Json {
    let (k, id) = if let Some(c) = frame.deep("chart") {
        ('C', c.attr("r:id"))
    } else if let Some(d) = frame.deep("relIds") {
        ('D', d.attr("_pvResolvedDm").filter(|id| !id.is_empty()))
    } else {
        return Json::obj().with("t", "obj").with(
            "objectText",
            "Этот тип объекта можно проверить в оригинале.",
        );
    };
    let p = id
        .and_then(|id| ctx.rels.get(&id))
        .and_then(|t| super::super::office::ppt_part(&ctx.dir, t));
    let Some(mut view) = p.and_then(|p| {
        read_object(
            ctx.media.zip,
            &p,
            k,
            &mut ctx.object_budget,
            Some(&ctx.colors),
            (&ctx.dir, &ctx.rels),
        )
    }) else {
        return fallback(k, "нет доступной внутренней части; сверьте оригинал.");
    };
    if let Some((p, tree)) = view.drawing {
        let items = children(ctx, &tree, &p, frame);
        if !items.is_empty() {
            view.obj.set("children", items);
        }
    }
    view.obj
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{docx, zip::ZipWriter};

    const DIAGRAM: &str = r#"<dgm:dataModel><dgm:ptLst>
       <dgm:pt modelId="root" type="doc"/>
       <dgm:pt modelId="n2"><dgm:t><a:p><a:r><a:t>Результат</a:t></a:r></a:p></dgm:t></dgm:pt>
       <dgm:pt modelId="n1"><dgm:t><a:p><a:r><a:t>Исходные</a:t></a:r><a:r><a:t> данные</a:t></a:r></a:p></dgm:t></dgm:pt>
       <dgm:pt modelId="decoration" type="pres"><dgm:t><a:p><a:r><a:t>Служебное имя</a:t></a:r></a:p></dgm:t></dgm:pt>
    </dgm:ptLst><dgm:cxnLst>
       <dgm:cxn srcId="root" destId="n1" srcOrd="0"/><dgm:cxn srcId="n1" destId="n2"/>
    </dgm:cxnLst><dgm:extLst><a:ext><dsp:dataModelExt relId="layout"/></a:ext></dgm:extLst></dgm:dataModel>"#;
    const DRAW: &str = r#"<dsp:drawing><dsp:spTree><dsp:grpSpPr><a:xfrm><a:chOff x="20" y="12"/><a:chExt cx="90000" cy="50000"/></a:xfrm></dsp:grpSpPr>
      <dsp:sp><dsp:spPr><a:xfrm><a:off x="9020" y="10012"/><a:ext cx="22500" cy="15000"/></a:xfrm><a:prstGeom prst="hexagon"/><a:solidFill><a:srgbClr val="00AAAA"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr/><a:p><a:r><a:t>Исходные данные</a:t></a:r></a:p></dsp:txBody></dsp:sp>
     </dsp:spTree></dsp:drawing>"#;
    const CHART: &str = r#"<c:chartSpace><c:chart><c:plotArea><c:barChart><c:ser><c:tx><c:v>Стоимость</c:v></c:tx>
      <c:cat><c:strLit><c:pt idx="0"><c:v>Вариант А</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:pt idx="0"><c:v>73</c:v></c:pt></c:numLit></c:val>
      </c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;
    const EX: &str = r#"<cx:chartSpace><cx:chartData><cx:data id="1"><cx:strDim type="cat"><cx:lvl><cx:pt idx="0">Первая категория</cx:pt></cx:lvl></cx:strDim>
     <cx:numDim type="val"><cx:lvl name="Площадь"><cx:pt idx="0">64</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea>
     <cx:series layoutId="treemap"><cx:dataId val="1"/></cx:series></cx:plotArea></cx:chart></cx:chartSpace>"#;

    fn package(drawing: bool) -> Vec<u8> {
        let mut z = ZipWriter::new();
        z.add_str("ppt/presentation.xml",r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="slide"/></p:sldIdLst><p:sldSz cx="12000000" cy="6750000"/></p:presentation>"#);
        z.add_str("ppt/_rels/presentation.xml.rels",r#"<Relationships><Relationship Id="slide" Target="slides/slide1.xml"/></Relationships>"#);
        let frame = |g: &str| {
            format!(
                r#"<p:graphicFrame><p:xfrm><a:off x="200" y="200"/><a:ext cx="2000000" cy="1000000"/></p:xfrm><a:graphic><a:graphicData>{g}</a:graphicData></a:graphic></p:graphicFrame>"#
            )
        };
        let frames = [
            r#"<c:chart r:id="c"/>"#,
            r#"<dgm:relIds r:dm="d"/>"#,
            r#"<cx:chart r:id="e"/>"#,
            r#"<c:chart r:id="external"/>"#,
        ]
        .map(frame)
        .join("");
        z.add_str(
            "ppt/slides/slide1.xml",
            &format!("<p:sld><p:cSld><p:spTree>{frames}</p:spTree></p:cSld></p:sld>"),
        );
        z.add_str("ppt/slides/_rels/slide1.xml.rels",r#"<Relationships>
          <Relationship Id="d" Target="../diagrams/data1.xml"/><Relationship Id="c" Target="../charts/c.xml"/>
          <Relationship Id="e" Target="/ppt/charts/chartEx1.xml"/>
          <Relationship Id="external" TargetMode="External" Target="../charts/other.xml"/></Relationships>"#);
        z.add_str("ppt/charts/c.xml", CHART);
        z.add_str("ppt/charts/chartEx1.xml", EX);
        z.add_str(
            "ppt/charts/other.xml",
            &CHART.replace("Стоимость", "Посторонняя подпись"),
        );
        z.add_str("ppt/diagrams/data1.xml", DIAGRAM);
        if drawing {
            z.add_str("ppt/diagrams/_rels/data1.xml.rels",r#"<Relationships><Relationship Id="layout" Target="drawing1.xml"/></Relationships>"#);
            z.add_str("ppt/diagrams/drawing1.xml", DRAW);
        }
        z.finish()
    }

    #[test]
    fn presentation_objects_visible_and_available_as_evidence() {
        for has_drawing in [false, true] {
            let bytes = package(has_drawing);
            let model = super::super::model("пример.pptx", &bytes).unwrap();
            let shapes = model.get("slides").idx(0).get("shapes").as_arr();
            assert_eq!(shapes.len(), 4);
            let (c, d, e, external) = (&shapes[0], &shapes[1], &shapes[2], &shapes[3]);
            assert_eq!(c.get("t").as_str(), Some("chart"));
            assert_eq!(
                c.get("chart")
                    .get("series")
                    .idx(0)
                    .get("vals")
                    .idx(0)
                    .as_f64(),
                Some(73.)
            );
            assert_eq!(d.get("t").as_str(), Some("smart"));
            assert_eq!(
                d.get("smart").get("items").idx(1).get("d").as_f64(),
                Some(1.)
            );
            if has_drawing {
                let sh = d.get("children").idx(0);
                assert_eq!(sh.get("geom").as_str(), Some("hexagon"));
                assert_eq!(
                    (sh.get("x").as_f64(), sh.get("y").as_f64()),
                    (Some(10.), Some(20.))
                );
                assert_eq!(sh.get("paras").idx(0).get("pi").as_f64(), Some(-1.));
            } else {
                assert!(d.get("children").is_null());
            }
            assert_eq!(e.get("t").as_str(), Some("objectText"));
            assert!(e.get("objectText").str_or("").contains("64"));
            assert!(external
                .get("objectText")
                .str_or("")
                .contains("нет доступной"));
            let visible = docx::extract("пример.pptx", &bytes).visible();
            for expected in [
                "Стоимость",
                "Вариант А = 73",
                "Исходные данные",
                "Уровень 2: Результат",
                "Первая категория",
                "Площадь",
                "64",
                "нет доступной",
            ] {
                assert!(visible.contains(expected), "нет «{expected}»: {visible}");
            }
            assert!(!visible.contains("Посторонняя подпись") && !visible.contains("Служебное имя"));
        }
    }

    #[test]
    fn slide_owned_smartart_cache_keeps_original_grid_and_semantics() {
        let bytes = package(false);
        let source = ZipArchive::open(&bytes).unwrap();
        let mut out = ZipWriter::new();
        for path in source.names() {
            if path == "ppt/slides/_rels/slide1.xml.rels" {
                let s = source.read_string(path).unwrap().replace("</Relationships>", r#"<Relationship Id="layout" Target="../diagrams/foreign-name.xml" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing"/></Relationships>"#);
                out.add_str(path, &s);
            } else {
                out.add(path, &source.read(path).unwrap());
            }
        }
        let cells = [(0,0),(500,0),(0,500),(500,500)].map(|(x,y)|format!(r#"<x:sp><x:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="450" cy="450"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="BC3310"/></a:solidFill></x:spPr></x:sp>"#)).join("");
        out.add_str("ppt/diagrams/foreign-name.xml",&format!(r#"<x:drawing xmlns:x="http://schemas.microsoft.com/office/drawing/2008/diagram"><x:spTree><x:grpSpPr><a:xfrm><a:chOff x="0" y="0"/><a:chExt cx="1000" cy="1000"/></a:xfrm></x:grpSpPr>{cells}</x:spTree></x:drawing>"#));
        let out = out.finish();
        let model = super::super::model("grid.pptx", &out).unwrap();
        let smart = model.get("slides").idx(0).get("shapes").idx(1);
        assert!(smart.get("objectText").str_or("").contains("Результат"));
        let shapes = smart.get("children").as_arr();
        assert_eq!(shapes.len(), 4);
        for (s, (x, y)) in shapes
            .iter()
            .zip([(0., 0.), (50., 0.), (0., 50.), (50., 50.)])
        {
            assert_eq!(s.get("geom").as_str(), Some("rect"));
            assert_eq!(s.get("fill").str_or("").to_ascii_lowercase(), "#bc3310");
            assert_eq!(
                (s.get("x").as_f64(), s.get("y").as_f64()),
                (Some(x), Some(y))
            );
        }
        assert!(docx::extract("grid.pptx", &out)
            .visible()
            .contains("Уровень 2: Результат"));
    }

    #[test]
    fn alternate_saved_art_is_visual_only_and_keeps_model_labels() {
        let bytes = package(false);
        let source = ZipArchive::open(&bytes).unwrap();
        let mut out = ZipWriter::new();
        for path in source.names() {
            if path == "ppt/slides/slide1.xml" {
                let s = source.read_string(path).unwrap();
                let pivot = s.find("<dgm:relIds").unwrap();
                let first = s[..pivot].rfind("<p:graphicFrame>").unwrap();
                let last = pivot
                    + s[pivot..].find("</p:graphicFrame>").unwrap()
                    + "</p:graphicFrame>".len();
                let shape = r#"<p:sp><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="200"/></a:xfrm><a:prstGeom prst="roundRect"/></p:spPr></p:sp>"#;
                let wrapped=format!("<mc:AlternateContent><mc:Choice>{}</mc:Choice><mc:Fallback>{shape}{shape}</mc:Fallback></mc:AlternateContent>",&s[first..last]);
                out.add_str(path, &format!("{}{wrapped}{}", &s[..first], &s[last..]));
            } else {
                out.add(path, &source.read(path).unwrap());
            }
        }
        let bytes = out.finish();
        let model = super::super::model("alternate.pptx", &bytes).unwrap();
        let group = model.get("slides").idx(0).get("shapes").idx(1);
        assert!(group
            .get("objectText")
            .str_or("")
            .contains("Исходные данные"));
        assert_eq!(group.get("children").as_arr().len(), 2);
        assert!(group
            .get("children")
            .as_arr()
            .iter()
            .all(
                |c| c.get("geom").as_str() == Some("roundRect") && c.get("template").bool_or(false)
            ));
        assert!(!docx::extract("alternate.pptx", &bytes)
            .visible()
            .contains("roundRect"));
    }

    #[test]
    fn two_diagrams_do_not_borrow_geometry_even_when_relation_ids_collide() {
        let bytes = package(false);
        let source = ZipArchive::open(&bytes).unwrap();
        for local_cache in [true, false] {
            let mut out = ZipWriter::new();
            for path in source.names() {
                let original = source.read_string(path).unwrap();
                let s=match path {
                    "ppt/slides/slide1.xml"=>{
                        let at=original.find("<dgm:relIds").unwrap();let a=original[..at].rfind("<p:graphicFrame>").unwrap();let b=at+original[at..].find("</p:graphicFrame>").unwrap()+"</p:graphicFrame>".len();
                        let dup=original[a..b].replace(r#"<dgm:relIds r:dm="d"/>"#,r#"<alt:relIds xmlns:alt="http://purl.oclc.org/ooxml/drawingml/diagram" xmlns:rels="http://purl.oclc.org/ooxml/officeDocument/relationships" rels:dm="two"/>"#);
                        format!("{}{}{}",&original[..b],dup,&original[b..])
                    },
                    "ppt/slides/_rels/slide1.xml.rels"=>original.replace("</Relationships>",r#"<Relationship Id="layout" Target="../diagrams/one.xml"/><Relationship Id="two" Target="../diagrams/two-data.xml"/></Relationships>"#),
                    _=>original
                };
                out.add_str(path, &s);
            }
            out.add_str(
                "ppt/diagrams/one.xml",
                &DRAW.replace("<dsp:sp>", r#"<dsp:sp modelId="n1">"#),
            );
            out.add_str(
                "ppt/diagrams/two-data.xml",
                &DIAGRAM
                    .replace("n1", "two1")
                    .replace("n2", "two2")
                    .replace("Результат", "Другой результат"),
            );
            if local_cache {
                out.add_str("ppt/diagrams/_rels/two-data.xml.rels",r#"<Relationships><Relationship Id="layout" Target="different.xml"/></Relationships>"#);
                out.add_str(
                    "ppt/diagrams/different.xml",
                    &DRAW
                        .replace("<dsp:sp>", r#"<dsp:sp modelId="two1">"#)
                        .replace("hexagon", "ellipse"),
                );
            }
            let bytes = out.finish();
            let model = super::super::model("две схемы.pptx", &bytes).unwrap();
            let shapes = model.get("slides").idx(0).get("shapes");
            assert_eq!(
                shapes.idx(1).get("children").idx(0).get("geom").as_str(),
                Some("hexagon")
            );
            let second = shapes.idx(2);
            assert!(second
                .get("objectText")
                .str_or("")
                .contains("Другой результат"));
            assert_eq!(
                second.get("children").idx(0).get("geom").as_str(),
                if local_cache { Some("ellipse") } else { None }
            );
            let visible = docx::extract("две схемы.pptx", &bytes).visible();
            assert!(visible.contains("Уровень 2: Другой результат"));
        }
    }

    #[test]
    fn nested_cached_group_positions_are_not_slide_absolute() {
        let bytes = package(true);
        let source = ZipArchive::open(&bytes).unwrap();
        let mut out = ZipWriter::new();
        for path in source.names() {
            if path == "ppt/diagrams/drawing1.xml" {
                let xfrm = |offx: i32, offy: i32, w: i32, h: i32, cw: i32, ch: i32| {
                    format!(
                        r#"<dsp:grpSpPr><a:xfrm><a:off x="{offx}" y="{offy}"/><a:ext cx="{w}" cy="{h}"/><a:chOff x="0" y="0"/><a:chExt cx="{cw}" cy="{ch}"/></a:xfrm></dsp:grpSpPr>"#
                    )
                };
                let sp = r#"<dsp:sp><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="rect"/></dsp:spPr></dsp:sp>"#;
                out.add_str(path,&format!("<dsp:drawing><dsp:spTree>{}<dsp:grpSp>{}<dsp:grpSp>{}{sp}</dsp:grpSp></dsp:grpSp></dsp:spTree></dsp:drawing>",xfrm(0,0,1000,1000,1000,1000),xfrm(100,200,600,400,300,200),xfrm(50,50,100,100,100,100)));
            } else {
                out.add(path, &source.read(path).unwrap());
            }
        }
        let m = super::super::model("группы.pptx", &out.finish()).unwrap();
        let smart = m.get("slides").idx(0).get("shapes").idx(1);
        let sh = smart.get("children").idx(0);
        assert_eq!(
            (
                sh.get("x").as_f64(),
                sh.get("y").as_f64(),
                sh.get("w").as_f64(),
                sh.get("h").as_f64()
            ),
            (Some(20.), Some(30.), Some(20.), Some(20.))
        );
        assert!(smart.get("objectText").str_or("").contains("Результат"));
    }

    #[test]
    fn uncertain_hierarchy_does_not_invent_depth_or_repeat_nodes() {
        let read = |graph: &str| diagram(checked_tree(graph).unwrap().kid("dataModel").unwrap());
        for graph in [
            DIAGRAM.replace(
                "</dgm:cxnLst>",
                r#"<dgm:cxn srcId="n2" destId="n1"/></dgm:cxnLst>"#,
            ),
            DIAGRAM.replace(
                "</dgm:cxnLst>",
                r#"<dgm:cxn srcId="root" destId="n2"/></dgm:cxnLst>"#,
            ),
            DIAGRAM.replace(r#"modelId="n2""#, r#"modelId="n1""#),
        ] {
            let result = read(&graph);
            assert_eq!(result.items.len(), 2);
            assert!(!result.text.contains("Уровень"));
            assert!(result.text.contains("иерархия неоднозначна"));
            assert_eq!(result.text.matches("Результат").count(), 1);
        }
        let dup = read(&DIAGRAM.replace(
            "</dgm:cxnLst>",
            r#"<dgm:cxn srcId="n1" destId="n2"/></dgm:cxnLst>"#,
        ));
        assert!(dup.text.contains("Уровень 2: Результат"));
    }

    #[test]
    fn alternate_prefix_or_duplicate_foreign_attr_does_not_fake_a_relationship() {
        use super::super::ppt_namespaces::Scopes;
        let xml = r#"<p:sld xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:x="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><d:relIds x:dm="correct"/><d:relIds xmlns:x="urn:other" x:dm="foreign"/><d:relIds x:dm="restored"/><junk:relIds xmlns:junk="urn:other" x:dm="foreign"/><d:relIds xmlns:y="http://schemas.openxmlformats.org/officeDocument/2006/relationships" x:dm="ambiguous" y:dm="another"/></p:sld>"#;
        let mut sc = Scopes::default();
        let mut result = Vec::new();
        for t in xml_iter(xml) {
            if let Tok::Tag(t) = t {
                sc.tag(&t);
                if ln(t.name) == "relIds" {
                    result.push(sc.data_id(&t));
                }
            }
        }
        assert_eq!(
            result,
            vec![
                Some("correct".into()),
                None,
                Some("restored".into()),
                None,
                None
            ]
        );
    }

    #[test]
    fn chart_respects_series_and_point_colours_and_authored_legend() {
        let colors = HashMap::from([
            ("accent1".into(), "9AB123".into()),
            ("accent3".into(), "297FF2".into()),
        ]);
        let xml=CHART.replace("<c:ser>","<c:ser><c:spPr><a:ln><a:solidFill><a:schemeClr val=\"accent3\"/></a:solidFill></a:ln></c:spPr>").replace("</c:plotArea>","</c:plotArea><c:legend/>");
        let chart = |xml: &str| {
            basic_chart(
                xml,
                checked_tree(xml).unwrap().kid("chartSpace").unwrap(),
                Some(&colors),
            )
            .get("chart")
            .clone()
        };
        let c = chart(&xml);
        assert!(c.get("hasLegend").bool_or(false));
        assert_eq!(
            c.get("palette").idx(0).str_or("").to_ascii_lowercase(),
            "#297ff2"
        );
        let p=CHART.replace("barChart","pieChart").replace("<c:ser>","<c:ser><c:dPt><c:idx val=\"1\"/><c:spPr><a:solidFill><a:srgbClr val=\"EE6633\"/></a:solidFill></c:spPr></c:dPt>");
        let c = chart(&p);
        assert_eq!(c.get("hasLegend").as_bool(), Some(false));
        assert_eq!(
            c.get("palette").idx(0).str_or("").to_ascii_lowercase(),
            "#9ab123"
        );
        assert_eq!(
            c.get("palette").idx(1).str_or("").to_ascii_lowercase(),
            "#ee6633"
        );
    }

    #[test]
    fn chart_only_reports_scales_stored_in_the_file() {
        let with_axis = |a: &str| {
            let xml = CHART.replace("</c:plotArea>", &format!("{a}</c:plotArea>"));
            basic_chart(
                &xml,
                checked_tree(&xml).unwrap().kid("chartSpace").unwrap(),
                None,
            )
        };
        let c = with_axis(
            r#"<c:valAx><c:scaling><c:min val="30"/><c:max val="90"/></c:scaling><c:majorUnit val="15"/></c:valAx>"#,
        );
        let a = c.get("chart").get("axis");
        assert_eq!(
            (
                a.get("min").as_f64(),
                a.get("max").as_f64(),
                a.get("majorUnit").as_f64()
            ),
            (Some(30.), Some(90.), Some(15.))
        );
        assert!(with_axis("<c:valAx/>").get("chart").get("axis").is_null());
        let c = with_axis(r#"<c:valAx><c:scaling><c:logBase val="10"/></c:scaling></c:valAx>"#);
        assert_eq!(c.get("t").as_str(), Some("objectText"));
    }

    #[test]
    fn slide_geometry_is_not_a_blank_slide_or_template_content() {
        let visible =
            |p: &str| format!(r#"<p:sp><p:spPr><a:prstGeom prst="{p}"/></p:spPr></p:sp>"#);
        let hidden = r#"<p:sp><p:nvSpPr><p:cNvPr hidden="1"/></p:nvSpPr><p:spPr><a:prstGeom prst="parallelogram"/></p:spPr></p:sp>"#;
        let tb = r#"<p:sp><p:nvSpPr><p:cNvSpPr txBox="1"/></p:nvSpPr><p:spPr><a:prstGeom prst="rect"/></p:spPr></p:sp>"#;
        let mut z = ZipWriter::new();
        z.add_str("ppt/slides/slide1.xml", &format!("<p:sld><p:cSld><p:spTree><p:grpSp>{}</p:grpSp><mc:AlternateContent><mc:Choice>{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>{hidden}{tb}<p:cxnSp><p:spPr><a:prstGeom prst=\"bentConnector3\"/></p:spPr></p:cxnSp><p:sp><p:spPr><a:custGeom/></p:spPr></p:sp></p:spTree></p:cSld></p:sld>",visible("hexagon"),visible("hexagon"),visible("triangle")));
        z.add_str(
            "ppt/slideMasters/slideMaster1.xml",
            &format!(
                "<p:sldMaster><p:cSld><p:spTree>{}</p:spTree></p:cSld></p:sldMaster>",
                visible("arc")
            ),
        );
        let text = docx::extract("фигуры.pptx", &z.finish()).visible();
        assert!(
            text.contains("hexagon: 2")
                && text.contains("текстовое поле (rect): 1")
                && text.contains("произвольная геометрия: 1")
                && text.contains("соединитель (bentConnector3): 1"),
            "{text}"
        );
        for absent in [
            "пустых слайдов",
            "параллелограмм",
            "parallelogram",
            "triangle",
            "arc:",
        ] {
            assert!(!text.contains(absent), "{text}");
        }
    }

    #[test]
    fn limits_and_chart_without_cache_are_reported() {
        let no_cache = CHART.replace(
            r#"<c:numLit><c:pt idx="0"><c:v>73</c:v></c:pt></c:numLit>"#,
            "<c:numRef><c:f>Лист1!B2</c:f></c:numRef>",
        );
        let (tree, xml) = (checked_tree(&no_cache).unwrap(), &no_cache);
        let c = basic_chart(xml, tree.kid("chartSpace").unwrap(), None);
        assert_eq!(c.get("t").as_str(), Some("objectText"));
        assert!(
            c.get("objectText").str_or("").contains("Лист1!B2")
                && c.get("objectText")
                    .str_or("")
                    .contains("нет доступных значений")
        );
        let z = package(false);
        let archive = ZipArchive::open(&z).unwrap();
        let s = evidence(
            &archive,
            "ppt/slides",
            &HashMap::from([("c".into(), "../charts/c.xml".into())]),
            "c",
            'C',
            &mut 4usize,
        );
        assert!(s.contains("нет доступной") && !s.contains("73"));
    }
}
