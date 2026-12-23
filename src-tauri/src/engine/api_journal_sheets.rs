//! Проекция журнала для Excel, Word и предпросмотра; не изменяет данные.
use super::{journal_view, layout, natural_key, Core, Json};
use std::sync::Arc;

/// Одна таблица журнала для выгрузки (Excel/Word): темы — по фильтру семестра/предмета в `p`.
#[derive(Default)]
pub(super) struct JSheet {
    // Merged header bands of the horizontal Excel template: (first, last, caption).
    pub(super) bands: Vec<(usize, usize, String)>,
    // Только содержательные столбцы семестров; общие итоги не привязаны к периоду.
    pub(super) column_periods: std::collections::BTreeMap<usize, String>,
    pub(super) footer: String,
    pub(super) stats: String,
    pub(super) formulas: crate::engine::report::Formulas,
    pub(super) title: String,
    pub(super) legend: String,
    pub(super) heads: Vec<String>,
    pub(super) rows: Vec<Vec<String>>,
    pub(super) fills: Vec<Vec<String>>,
    pub(super) wd: Vec<u32>,
    pub(super) wx: Vec<u32>,
    pub(super) frozen: usize,
}

/// Итоговая оценка по среднему: округление с порога `thr` (0,5 — как в математике, 0,6 —
/// «4,6 → 5»), 2–5; при долгах и `na` — «н/а». Порог 0 — итог не ставится.
pub(super) fn final_grade(avg: Option<f64>, thr: f64, debts: i64, na: bool) -> String {
    if thr <= 0.0 {
        return String::new();
    }
    if na && debts > 0 {
        return "н/а".into();
    }
    match avg {
        Some(a) if a > 0.0 => {
            let base = a.floor();
            let g = if a - base >= thr - 1e-9 {
                base + 1.0
            } else {
                base
            };
            format!("{}", g.clamp(2.0, 5.0) as i64)
        }
        _ => String::new(),
    }
}

pub(super) fn final_thr(p: &Json) -> f64 {
    match p.get("final_round").str_or("0.5").as_str() {
        "none" | "" => 0.0,
        x => x
            .replace(',', ".")
            .parse::<f64>()
            .unwrap_or(0.5)
            .clamp(0.01, 0.99),
    }
}

pub(super) fn journal_average(sum: f64, n: usize) -> Option<f64> {
    (n > 0).then(|| (sum / n as f64 * 100.0).round() / 100.0)
}

/// Итоги студента за семестр.
#[derive(Clone, Default)]
pub(super) struct SemStat {
    sum: f64,
    avg: Option<f64>,
    n: usize,
    debts: i64,
    viol: i64,
    present: i64,
    held: i64,
    exam: Option<f64>,
    seen: bool,
}

type StudentKey = (String, String);
type StudentSemesters = std::collections::HashMap<StudentKey, Vec<SemStat>>;
type SemesterSummary = (JSheet, Vec<StudentKey>, StudentSemesters);

/// Итоги по семестрам: лист «студенты × семестры» (средний, оценок, долги, нарушения,
/// посещаемость, итог; за всё время — средний, итог за год, долги, посещаемость)
/// и сами числа — для общей таблицы.
pub(super) fn semester_summary(core: &Arc<Core>, p: &Json, sems: &[String]) -> SemesterSummary {
    let only = p.get("group").as_str().map(|s| s.to_string());
    let thr = final_thr(p);
    let na = p.get("final_na").bool_or(false);
    let year_by_finals = thr > 0.0 && p.get("year_mode").str_or("grades") == "finals";
    let mut order: Vec<(String, String)> = Vec::new();
    let mut per: StudentSemesters = std::collections::HashMap::new();
    let mut has_att = false;
    let mut has_exam = false;
    for (k, sem) in sems.iter().enumerate() {
        let mut p2 = p.clone();
        p2.set("f_semester", sem.as_str());
        let v = journal_view(core, &p2);
        for g in v.get("groups").as_arr().iter().filter(|g| {
            only.as_ref()
                .map(|o| o == &g.get("name").str_or(""))
                .unwrap_or(true)
        }) {
            let gname = g.get("name").str_or("");
            let held = g.get("lessons_held").i64_or(0);
            has_att |= held > 0
                && (p.get("parts").is_null()
                    || p.get("parts").str_list().iter().any(|k| k == "attendance"));
            has_exam |= g.get("has_exam").bool_or(false);
            for st in g.get("students").as_arr() {
                let key = (gname.clone(), st.get("name").str_or(""));
                if !order.contains(&key) {
                    order.push(key.clone());
                }
                // В ячейках видны и оценки, исключённые из среднего правилами долгов.
                // Вес семестра и сумма берутся из того же расчёта, что и в журнале.
                let result = st.get("semester_result");
                let e = per
                    .entry(key)
                    .or_insert_with(|| vec![SemStat::default(); sems.len()]);
                e[k] = SemStat {
                    sum: result.get("sum").f64_or(0.0),
                    n: result.get("count").i64_or(0) as usize,
                    avg: st.get("avg").as_f64(),
                    debts: st.get("missing").i64_or(0),
                    viol: st.get("violations").i64_or(0),
                    present: st.get("att_present").i64_or(0),
                    held: st.get("att_held").i64_or(held),
                    exam: st.get("avg_exam").as_f64(),
                    seen: true,
                };
            }
        }
    }
    let with_group = only.is_none();
    let short = |s: &str| semester_short(s, p);
    let f2 = |x: f64| {
        if p.get("round_average").bool_or(false) {
            x.round().to_string()
        } else {
            format!("{:.2}", x).replace('.', ",")
        }
    };
    let mut heads: Vec<String> = vec!["№".into(), "Студент".into()];
    if with_group {
        heads.push("Группа".into());
    }
    let base = heads.len();
    let mut avgs = Vec::new();
    let mut grade_cols: Vec<usize> = Vec::new();
    let mut column_periods = std::collections::BTreeMap::new();
    for sem in sems {
        let start = heads.len();
        let sh = short(sem);
        heads.push(format!("{}: средний", sh));
        heads.push(format!("{}: оценок", sh));
        heads.push(format!("{}: долги", sh));
        heads.push(format!("{}: нарушения", sh));
        if has_exam {
            grade_cols.push(heads.len());
            heads.push(format!("{}: итоговая аттестация", sh));
        }
        if has_att {
            heads.push(format!("{}: посещаемость", sh));
        }
        if thr > 0.0 {
            grade_cols.push(heads.len());
            heads.push(format!("{}: итог", sh));
        }
        column_periods.extend((start..heads.len()).map(|i| (i, sem.clone())));
    }
    let year_name = if sems.len() > 1 {
        "за все семестры"
    } else {
        "всего"
    };
    let add_categories = matches!(
        p.get("sem_mode").as_str(),
        Some("joined" | "template_total" | "summary" | "each")
    ) && sems.len() > 1;
    let category_start = heads.len();
    let mut category_values = std::collections::HashMap::new();
    if add_categories {
        let v = journal_view(
            core,
            &p.clone()
                .with("f_semester", "")
                .with("f_semesters", sems.to_vec()),
        );
        let groups: Vec<_> = v
            .get("groups")
            .as_arr()
            .iter()
            .filter(|g| {
                only.as_deref()
                    .is_none_or(|name| g.get("name").as_str() == Some(name))
            })
            .collect();
        let cols = p.get("cols");
        let template = p.get("sem_mode").as_str() == Some("template_total");
        let mut metrics: Vec<(&str, String, String, i64)> = Vec::new();
        for (k, h) in [
            ("avg_works", "Средний по работам"),
            ("avg_tests", "Средний по тестам"),
        ] {
            if template || cols.get(k).bool_or(true) {
                metrics.push((k, String::new(), h.into(), 2));
            }
        }
        // When an annual grade explicitly uses semester finals, the pooled mean remains separately visible.
        if year_by_finals && (template || cols.get("avg").bool_or(true)) {
            metrics.push((
                "avg",
                String::new(),
                "Средний по работам и тестам".into(),
                2,
            ));
        }
        if !template {
            for (list, switch, key) in [
                ("averages", "avg_own", "avg_own"),
                ("calcs", "calc", "calc"),
            ] {
                if !cols.get(switch).bool_or(true) {
                    continue;
                }
                for g in &groups {
                    for def in g.get(list).as_arr() {
                        let name = def.get("name").str_or("");
                        if !metrics.iter().any(|(k, n, _, _)| *k == key && *n == name) {
                            metrics.push((
                                key,
                                name.clone(),
                                name,
                                def.get("digits").i64_or(2).clamp(0, 8),
                            ));
                        }
                    }
                }
            }
        }
        heads.extend(
            metrics
                .iter()
                .map(|(_, _, h, _)| format!("За выбранные семестры: {h}")),
        );
        for g in groups {
            for st in g.get("students").as_arr() {
                let values = metrics
                    .iter()
                    .map(|(key, name, _, digits)| {
                        let v = st.get(key);
                        let value = if name.is_empty() { v } else { v.get(name) };
                        value
                            .as_f64()
                            .map(|n| {
                                if *key == "calc" {
                                    format!("{:.*}", *digits as usize, n).replace('.', ",")
                                } else {
                                    f2(n)
                                }
                            })
                            .unwrap_or_default()
                    })
                    .collect::<Vec<_>>();
                category_values.insert(
                    (g.get("name").str_or(""), st.get("name").str_or("")),
                    values,
                );
            }
        }
    }
    let category_count = heads.len() - category_start;
    heads.push(format!("Средний {}", year_name));
    heads.push("Долги всего".into());
    if has_att {
        heads.push("Посещаемость всего".into());
    }
    if thr > 0.0 {
        grade_cols.push(heads.len());
        heads.push(if sems.len() > 1 {
            "Итог за год".into()
        } else {
            "Итог".into()
        });
    }
    let mut rows = Vec::new();
    for (i, key) in order.iter().enumerate() {
        let v = per.get(key).cloned().unwrap_or_default();
        let mut r = vec![(i + 1).to_string(), key.1.clone()];
        if with_group {
            r.push(key.0.clone());
        }
        let (mut sum, mut cnt, mut debts, mut pres, mut held) = (0.0, 0usize, 0i64, 0i64, 0i64);
        let mut finals: Vec<f64> = Vec::new();
        for s in &v {
            r.push(if s.n > 0 {
                s.avg.map(f2).unwrap_or_default()
            } else {
                String::new()
            });
            r.push(if s.seen {
                s.n.to_string()
            } else {
                String::new()
            });
            r.push(if s.seen {
                s.debts.to_string()
            } else {
                String::new()
            });
            r.push(if s.seen {
                s.viol.to_string()
            } else {
                String::new()
            });
            if has_exam {
                r.push(
                    s.exam
                        .map(crate::engine::core::fmt_grade)
                        .unwrap_or_default(),
                );
            }
            if has_att {
                r.push(if s.held > 0 {
                    format!("{}%", (s.present as f64 * 100.0 / s.held as f64).round())
                } else {
                    String::new()
                });
            }
            let fin = final_grade(s.avg, thr, s.debts, na);
            if let Ok(x) = fin.parse::<f64>() {
                finals.push(x);
            }
            if thr > 0.0 {
                r.push(fin);
            }
            sum += s.sum;
            cnt += s.n;
            debts += s.debts;
            pres += s.present;
            held += s.held;
        }
        let all_avg = if year_by_finals {
            journal_average(finals.iter().sum(), finals.len())
        } else {
            journal_average(sum, cnt)
        };
        avgs.extend(all_avg);
        r.extend(
            category_values
                .remove(key)
                .unwrap_or_else(|| vec![String::new(); category_count]),
        );
        r.push(all_avg.map(f2).unwrap_or_default());
        r.push(debts.to_string());
        if has_att {
            r.push(if held > 0 {
                format!("{}%", (pres as f64 * 100.0 / held as f64).round())
            } else {
                String::new()
            });
        }
        if thr > 0.0 {
            r.push(final_grade(all_avg, thr, debts, na));
        }
        rows.push(r);
    }
    let fills: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            r.iter()
                .enumerate()
                .map(|(i, x)| {
                    if grade_cols.contains(&i) {
                        grade_fill(x).to_string()
                    } else {
                        String::new()
                    }
                })
                .collect()
        })
        .collect();
    let mut wx = vec![5, 34];
    let mut wd = vec![500, 3000];
    if with_group {
        wx.push(10);
        wd.push(1000);
    }
    for h in heads.iter().skip(base) {
        let long =
            h.contains("аттестация") || h.contains("посещаемость") || h.contains("Посещаемость");
        wx.push(if long { 16 } else { 12 });
        wd.push(if long { 1300 } else { 1000 });
    }
    let gtitle = only.as_ref().map(|g| format!(" {}", g)).unwrap_or_default();
    let mut legend = vec![if year_by_finals {
        "средний за год — по числовым итогам выбранных семестров".to_string()
    } else {
        "средний за год — по оценкам выбранных семестров, учтённым по правилам журнала".to_string()
    }];
    if thr > 0.0 {
        legend.push(format!(
            "итог: дробная часть от {} включительно округляется вверх{}",
            thr.to_string().replace('.', ","),
            if na {
                "; при долгах — «н/а»"
            } else {
                ""
            }
        ));
    }
    (
        JSheet {
            column_periods,
            title: format!(
                "Журнал группы{} — итоги по семестрам: {}",
                gtitle,
                sems.iter()
                    .map(|s| layout::semester_label(s, p))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            legend: legend.join("; "),
            heads,
            rows,
            fills,
            wd,
            wx,
            frozen: base,
            stats: layout::summary(&avgs, order.len(), p.get("round_average").bool_or(false)),
            ..Default::default()
        },
        order,
        per,
    )
}

/// Короткое имя семестра для заголовков: «1 семестр 2026/27» → «1 сем. 2026/27».
pub(super) fn semester_short(s: &str, p: &Json) -> String {
    if p.get("hide_semester_year").bool_or(false) {
        return layout::semester_label(s, p).to_owned();
    }
    s.replace("семестр", "сем.").replace("Семестр", "Сем.")
}

pub(super) fn grade_fill(x: &str) -> &'static str {
    match x
        .trim_end_matches(['*', '•'])
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .map(|g| crate::engine::report::grade_bucket(g) as i64)
    {
        Some(5) => "C6EFCE",
        Some(4) => "DDEBF7",
        Some(3) => "FFEB9C",
        Some(0..=2) => "F8CBAD",
        _ => "",
    }
}

/// Все семестры одной таблицей: столбцы каждого семестра (темы и его итоги) подряд,
/// в конце — итог за всё время.
pub(super) fn joined_sheet(
    core: &Arc<Core>,
    p: &Json,
    sems: &[String],
    template: Option<&layout::Attestations>,
) -> JSheet {
    let only = p.get("group").as_str().map(|s| s.to_string());
    let with_group = only.is_none();
    let num = p.get("cols").get("num").bool_or(true);
    let lead = (if num { 1 } else { 0 }) + 1 + if with_group { 1 } else { 0 };
    let (sum_sheet, order, _) = semester_summary(core, p, sems);
    // ключ строки: (группа, студент)
    let key_of = |r: &Vec<String>| -> (String, String) {
        let s = r.get(if num { 1 } else { 0 }).cloned().unwrap_or_default();
        let g = if with_group {
            r.get(lead - 1).cloned().unwrap_or_default()
        } else {
            only.clone().unwrap_or_default()
        };
        (g, s)
    };
    let mut heads: Vec<String> = Vec::new();
    if num {
        heads.push("№".into());
    }
    heads.push("Студент".into());
    if with_group {
        heads.push("Группа".into());
    }
    let mut wd: Vec<u32> = if num { vec![500, 3000] } else { vec![3000] };
    let mut wx: Vec<u32> = if num { vec![5, 34] } else { vec![34] };
    if with_group {
        wd.push(1000);
        wx.push(10);
    }
    let mut rows: Vec<Vec<String>> = order
        .iter()
        .enumerate()
        .map(|(i, (g, s))| {
            let mut r = Vec::new();
            if num {
                r.push((i + 1).to_string());
            }
            r.push(s.clone());
            if with_group {
                r.push(g.clone());
            }
            r
        })
        .collect();
    let mut fills: Vec<Vec<String>> = rows.iter().map(|r| vec![String::new(); r.len()]).collect();
    let idx: std::collections::HashMap<(String, String), usize> = order
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, k)| (k, i))
        .collect();
    let mut legend = String::new();
    let mut formulas = crate::engine::report::Formulas::new();
    let mut column_periods = std::collections::BTreeMap::new();
    let mut bands = Vec::new();
    for sem in sems {
        let mut p2 = p.clone().with("template_grade_columns", template.is_some());
        p2.set("f_semester", sem.as_str());
        let mut sh = journal_sheet(core, &p2);
        if let Some(attestation) = template {
            let before = sh.heads.len();
            attestation.append(&mut sh, &p2, std::slice::from_ref(sem), false);
            if sh.heads.len() == before {
                // Template slot only: no policy/result means no invented plus or minus.
                let label = match core
                    .settings()
                    .get("attestation_rules")
                    .get(&p2.get("f_subject").str_or(""))
                    .get("kind")
                    .as_str()
                {
                    Some("exam") => "Экзамен за семестр (балл)",
                    Some("graded_credit") => "Зачёт с оценкой за семестр (балл)",
                    _ => "Зачёт за семестр (+/-)",
                };
                sh.heads.push(label.into());
                sh.wx.push(24);
                sh.wd.push(1750);
                for (r, f) in sh.rows.iter_mut().zip(&mut sh.fills) {
                    r.push(String::new());
                    f.push(String::new());
                }
            }
            if !bands.is_empty() {
                heads.push(String::new());
                wd.push(300);
                wx.push(3);
                for (r, f) in rows.iter_mut().zip(&mut fills) {
                    r.push(String::new());
                    f.push(String::new());
                }
            }
            let start = if bands.is_empty() { 0 } else { heads.len() };
            // A band includes the two leading identity columns only for the first semester.
            let end = heads.len() + sh.heads.len() - sh.frozen - 1;
            bands.push((start, end, layout::semester_footer(core, &p2)));
        }
        if legend.is_empty() {
            legend = sh.legend.clone();
        }
        let src_lead = (if num { 1 } else { 0 }) + 1 + if with_group { 1 } else { 0 };
        let width = sh.heads.len().saturating_sub(src_lead);
        let short = semester_short(sem, p);
        column_periods.extend((heads.len()..heads.len() + width).map(|i| (i, sem.clone())));
        for h in sh.heads.iter().skip(src_lead) {
            heads.push(if template.is_some() {
                h.clone()
            } else {
                format!("{}: {}", short, h)
            });
        }
        wd.extend(sh.wd.iter().skip(src_lead).copied());
        wx.extend(sh.wx.iter().skip(src_lead).map(|w| (*w).max(8)));
        let mut got = vec![false; rows.len()];
        for (src_row, (r, f)) in sh.rows.iter().zip(&sh.fills).enumerate() {
            if let Some(&i) = idx.get(&key_of(r)) {
                // Возврат и исходный балл записаны в самой ячейке. Формулы
                // итогов со ссылками на старые координаты переносить нельзя.
                for (&(_, col), formula) in sh
                    .formulas
                    .range((src_row, src_lead)..=(src_row, usize::MAX))
                {
                    if !formula.contains('@') {
                        formulas.insert((i, rows[i].len() + col - src_lead), formula.clone());
                    }
                }
                rows[i].extend(r.iter().skip(src_lead).cloned());
                fills[i].extend(f.iter().skip(src_lead).cloned());
                got[i] = true;
            }
        }
        for (i, ok) in got.iter().enumerate() {
            if !ok {
                rows[i].extend(std::iter::repeat_n(String::new(), width));
                fills[i].extend(std::iter::repeat_n(String::new(), width));
            }
        }
    }
    // итог за всё — последние столбцы сводки (после посеместровых)
    let total_band = template.is_some() && p.get("sem_mode").as_str() == Some("template_total");
    let tail_from = if template.is_some() && !total_band {
        sum_sheet.heads.len()
    } else {
        sum_sheet
            .heads
            .iter()
            .position(|h| h.starts_with("За выбранные семестры: ") || h.starts_with("Средний "))
            .unwrap_or(sum_sheet.heads.len())
    };
    if total_band && tail_from < sum_sheet.heads.len() {
        let start = heads.len();
        bands.push((
            start,
            start + sum_sheet.heads.len() - tail_from - 1,
            "Итого за выбранные семестры".into(),
        ));
    }
    let sum_lead = 2 + if with_group { 1 } else { 0 };
    let _ = sum_lead;
    heads.extend(sum_sheet.heads.iter().skip(tail_from).cloned());
    wd.extend(sum_sheet.wd.iter().skip(tail_from).copied());
    wx.extend(sum_sheet.wx.iter().skip(tail_from).copied());
    for (k, r) in sum_sheet.rows.iter().enumerate() {
        rows[k].extend(r.iter().skip(tail_from).cloned());
        fills[k].extend(sum_sheet.fills[k].iter().skip(tail_from).cloned());
    }
    let gtitle = only.as_ref().map(|g| format!(" {}", g)).unwrap_or_default();
    let leg = [legend, sum_sheet.legend.clone()]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    JSheet {
        bands,
        column_periods,
        title: format!(
            "Журнал группы{} — {} (у каждого семестра свои итоги)",
            gtitle,
            sems.iter()
                .map(|s| layout::semester_label(s, p))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        legend: leg,
        heads,
        rows,
        fills,
        wd,
        wx,
        frozen: lead,
        formulas,
        stats: sum_sheet.stats,
        ..Default::default()
    }
}

pub(super) fn journal_sheet(core: &Arc<Core>, p: &Json) -> JSheet {
    let only = p.get("group").as_str().map(|s| s.to_string());
    let cols = p.get("cols").clone();
    let on = |k: &str, d: bool| cols.get(k).bool_or(d);
    let marks = p.get("marks").clone();
    let mark_on = |k: &str, d: bool| marks.get(k).bool_or(d);
    let dot_flags: Vec<&str> = [
        ("ai_text", true),
        ("copy_text", true),
        ("no_variant", false),
    ]
    .iter()
    .filter(|(k, d)| mark_on(k, *d))
    .map(|(k, _)| *k)
    .collect();
    let star = mark_on("violation", true);
    let v = journal_view(core, p);
    let groups: Vec<Json> = v
        .get("groups")
        .as_arr()
        .iter()
        .filter(|g| {
            only.as_ref()
                .map(|o| o == &g.get("name").str_or(""))
                .unwrap_or(true)
        })
        .cloned()
        .collect();
    // темы: из выбранной группы или объединение всех
    let mut codes: Vec<String> = Vec::new();
    let mut code_periods: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut kinds: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut code_subjects = std::collections::HashMap::<String, String>::new();
    for g in &groups {
        for t in g.get("topics").as_arr() {
            let c = t.get("code").str_or("");
            let k = t.get("kind").str_or("work");
            if k == "custom" && !on("custom", true) {
                continue;
            }
            if !codes.contains(&c) {
                codes.push(c.clone());
            }
            // Общий код разных групп не приписываем одному периоду, если семестры различаются.
            let period = t.get("semester").str_or("");
            code_periods
                .entry(c.clone())
                .and_modify(|old| {
                    if *old != period {
                        old.clear();
                    }
                })
                .or_insert(period);
            let subject = t.get("subject").str_or("");
            code_subjects
                .entry(c.clone())
                .and_modify(|old| {
                    if *old != subject {
                        old.clear();
                    }
                })
                .or_insert(subject);
            kinds.insert(c, k);
        }
    }
    // по порядку: работы, тесты, свои столбцы
    let rank = |c: &String| match kinds.get(c).map(|k| k.as_str()) {
        Some("test") => 1u8,
        Some("custom") => 2,
        _ => 0,
    };
    codes.sort_by_key(|c| {
        (
            rank(c),
            natural_key(crate::engine::journal::topic_label(c)),
            code_periods.get(c).cloned().unwrap_or_default(),
        )
    });
    let mut count_by_label = std::collections::HashMap::<String, usize>::new();
    for c in &codes {
        *count_by_label
            .entry(crate::engine::journal::topic_label(c).to_owned())
            .or_default() += 1;
    }
    let heading = |c: &str| {
        let label = crate::engine::journal::topic_label(c);
        // A pooled export has no per-period band. Keep even a unique topic tied to
        // its term when the workbook is later imported into an empty journal.
        let pooled_term = !p.get("f_semesters").as_arr().is_empty()
            && code_periods.get(c).is_some_and(|t| !t.is_empty());
        if pooled_term || count_by_label.get(label).copied().unwrap_or(0) > 1 {
            crate::engine::journal::topic_heading(
                c,
                code_subjects.get(c).map_or("", String::as_str),
                code_periods.get(c).map_or("", String::as_str),
            )
        } else {
            label.to_owned()
        }
    };
    // итоговая аттестация (итоговый тест, зачёт, экзамен) — после средних и долгов, перед расчётными
    let chosen_finals: std::collections::HashSet<String> =
        if p.get("template_grade_columns").bool_or(false) {
            groups
                .iter()
                .flat_map(|g| {
                    g.get("topics")
                        .as_arr()
                        .iter()
                        .filter(|t| t.get("attestation_final").bool_or(false))
                        .map(|t| t.get("code").str_or(""))
                })
                .collect()
        } else {
            Default::default()
        };
    let exam_codes: Vec<String> = codes
        .iter()
        .filter(|c| kinds.get(*c).is_some_and(|k| k == "exam") || chosen_finals.contains(*c))
        .cloned()
        .collect();
    codes.retain(|c| !exam_codes.contains(c));
    let own_names: Vec<String> = {
        let mut n: Vec<String> = Vec::new();
        for g in &groups {
            for a in g.get("averages").as_arr() {
                let x = a.get("name").str_or("");
                if !n.contains(&x) {
                    n.push(x);
                }
            }
        }
        n
    };
    let has_tests = codes
        .iter()
        .any(|c| kinds.get(c).map(|k| k == "test").unwrap_or(false));
    let has_works = codes
        .iter()
        .any(|c| kinds.get(c).map(|k| k == "work").unwrap_or(false));
    let with_group = only.is_none();
    let mut heads: Vec<String> = Vec::new();
    if on("num", true) {
        heads.push("№".into());
    }
    heads.push("Студент".into());
    if with_group {
        heads.push("Группа".into());
    }
    let first_grade = heads.len();
    heads.extend(codes.iter().map(|c| heading(c)));
    let last_grade = heads.len();
    let rounded = p.get("round_average").bool_or(false);
    let fmt2 = |x: &Json| {
        x.as_f64()
            .map(|a| {
                if rounded {
                    a.round().to_string()
                } else {
                    format!("{:.2}", a).replace('.', ",")
                }
            })
            .unwrap_or_default()
    };
    let mut extra: Vec<(&str, String)> = Vec::new();
    if on("avg", true) {
        extra.push((
            "avg",
            if has_works && has_tests {
                "Средний по работам и тестам".into()
            } else {
                "Средний".into()
            },
        ));
    }
    let scoped =
        !p.get("f_semester").str_or("").is_empty() || !p.get("f_semesters").as_arr().is_empty();
    if on("avg_works", true) && has_works && (has_tests || scoped || !on("avg", true)) {
        extra.push(("avg_works", "Средний по работам".into()));
    }
    if on("avg_tests", true) && has_tests {
        extra.push(("avg_tests", "Средний по тестам".into()));
    }
    let thr = final_thr(p);
    let final_na = p.get("final_na").bool_or(false);
    if on("completion", true) {
        extra.push(("completion", "Сдано, %".into()));
    }
    if on("final", true) && thr > 0.0 {
        extra.push(("final", "Итог по среднему".into()));
    }
    if on("avg_own", true) {
        for n in &own_names {
            extra.push(("own", n.clone()));
        }
    }
    if on("viol_ai", false) {
        extra.push(("viol_ai", "ИИ".into()));
    }
    if on("viol_copy", false) {
        extra.push(("viol_copy", "Списано".into()));
    }
    if on("violations", true) {
        extra.push(("violations", "Нарушения".into()));
    }
    if on("missing", true) {
        extra.push(("missing", "Долги".into()));
    }
    for c in &exam_codes {
        extra.push(("exam", c.clone()));
    }
    // расчётные столбцы (формулы) — с их точностью
    let mut calc_digits: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    if on("calc", true) {
        for g in &groups {
            for c in g.get("calcs").as_arr() {
                let x = c.get("name").str_or("");
                if !calc_digits.contains_key(&x) {
                    calc_digits.insert(x.clone(), c.get("digits").i64_or(2));
                    extra.push(("calc", x));
                }
            }
        }
    }
    if p.get("template_grade_columns").bool_or(false) {
        // Template summaries are independent for each period, even if it has no tests yet.
        extra = vec![
            ("avg_works", "Средний по работам".into()),
            ("avg_tests", "Средний по тестам".into()),
            ("missing", "Долги".into()),
            ("avg", "Средний по работам и тестам".into()),
        ];
        if exam_codes.is_empty() {
            extra.push(("empty_test", "Итоговый тест за семестр".into()));
        } else {
            extra.extend(exam_codes.iter().map(|c| ("exam", c.clone())));
        }
    }
    heads.extend(extra.iter().map(|(kind, h)| {
        if *kind == "exam"
            && p.get("template_grade_columns").bool_or(false)
            && exam_codes.len() == 1
        {
            // Standard transfer heading is also how the importer recognizes a yellow automatic
            // grade in a new group with no existing final-test code. The topic itself is untouched.
            "Итоговый тест за семестр".to_string()
        } else if *kind == "exam" {
            heading(h)
        } else {
            h.clone()
        }
    }));
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut n = 0;
    let mut formulas = crate::engine::report::Formulas::new();
    let mut avgs = vec![];
    let mut yellow = std::collections::HashSet::new();
    for g in &groups {
        let gname = g.get("name").str_or("");
        let required = g
            .get("topics")
            .as_arr()
            .iter()
            .filter(|t| !matches!(t.get("kind").str_or("").as_str(), "custom" | "exam"))
            .map(|t| t.get("code").str_or(""))
            .collect::<Vec<_>>();
        for st in g.get("students").as_arr() {
            n += 1;
            let mut r: Vec<String> = Vec::new();
            if on("num", true) {
                r.push(n.to_string());
            }
            r.push(st.get("name").str_or(""));
            if with_group {
                r.push(gname.clone());
            }
            for c in &codes {
                let cell = st.get("cells").get(c);
                let custom = kinds.get(c).map(|k| k == "custom").unwrap_or(false);
                let value = if cell.get("auto_test_grade").as_f64() == Some(5.)
                    && cell.get("raw").as_f64().is_none()
                {
                    yellow.insert((n - 1, r.len()));
                    "5".into()
                } else {
                    match cell.get("grade").as_f64() {
                        Some(x) if custom => {
                            if (x - x.round()).abs() < 1e-9 {
                                format!("{}", x.round() as i64)
                            } else {
                                format!("{}", x).replace('.', ",")
                            }
                        }
                        Some(x) => {
                            let fl = cell.get("flag").str_or("");
                            let dot = fl.split(',').any(|f| dot_flags.contains(&f));
                            format!(
                                "{}{}{}",
                                crate::engine::core::fmt_grade(x),
                                if !star || cell.get("violation").str_or("").is_empty() {
                                    ""
                                } else {
                                    "*"
                                },
                                if dot { "•" } else { "" }
                            )
                        }
                        None => String::new(),
                    }
                };
                r.push(value);
            }
            avgs.extend(st.get("avg").as_f64());
            let submitted = required
                .iter()
                .filter(|c| {
                    let cell = st.get("cells").get(c);
                    cell.get("raw").as_f64().is_some() && !cell.get("returned").bool_or(false)
                })
                .count();
            let refs = codes
                .iter()
                .enumerate()
                .filter(|(_, c)| required.contains(c))
                .map(|(i, _)| format!("{}@", crate::engine::report::col(first_grade + i)))
                .collect::<Vec<_>>();
            // Связанные формулы только там, где Excel может в точности повторить расчёт журнала.
            // При текстовых пометках, замене пропусков и правилах долгов оставляем значение ядра.
            let simple = !refs.is_empty()
                && refs.len() == required.len()
                && refs.len() <= 200
                && required.iter().all(|c| {
                    let cell = st.get("cells").get(c);
                    !cell.get("rule_debt").bool_or(false)
                        && !cell.get("viol_debt").bool_or(false)
                        && cell.get("grade").as_f64().is_some()
                            == cell.get("raw").as_f64().is_some()
                })
                && codes.iter().zip(&r[first_grade..]).all(|(code, x)| {
                    let grade = st.get("cells").get(code).get("grade").as_f64();
                    !required.contains(code)
                        || (x.is_empty() && grade.is_none())
                        || (grade.is_some() && x.replace(',', ".").parse::<f64>().ok() == grade)
                });
            let args = refs.join(",");
            let mean = format!("ROUND(AVERAGE({args}),2)");
            for (k, name) in &extra {
                if simple {
                    let formula = match *k {
                        "completion" => {
                            Some(format!("ROUND(COUNT({args})*100/{},0)", required.len()))
                        }
                        "avg" if submitted > 0 => Some(if rounded {
                            format!("ROUND({mean},0)")
                        } else {
                            mean.clone()
                        }),
                        "final"
                            if st.get("avg").f64_or(0.0) > 0.0
                                && !(final_na && st.get("missing").i64_or(0) > 0) =>
                        {
                            Some(format!(
                                "MAX(2,MIN(5,INT({mean}+{}+0.000000001)))",
                                1.0 - thr
                            ))
                        }
                        _ => None,
                    };
                    if let Some(f) = formula {
                        formulas.insert((n - 1, r.len()), f);
                    }
                }
                let cell_column = r.len();
                r.push(match *k {
                    "empty_test" => {
                        // Only a unique course may provide a synthetic final exam value.
                        let mut terms = st
                            .get("attestations")
                            .as_arr()
                            .iter()
                            .flat_map(|course| course.get("semesters").as_arr())
                            .filter(|t| t.get("semester") == p.get("f_semester"));
                        let auto = terms
                            .next()
                            .is_some_and(|t| t.get("auto_test_grade").as_f64() == Some(5.))
                            && terms.next().is_none();
                        if auto {
                            yellow.insert((n - 1, cell_column));
                            "5".into()
                        } else {
                            String::new()
                        }
                    }
                    "completion" if required.is_empty() => String::new(),
                    "completion" => (submitted as f64 * 100.0 / required.len() as f64)
                        .round()
                        .to_string(),
                    "avg" | "avg_works" | "avg_tests" => fmt2(st.get(k)),
                    "own" => fmt2(st.get("avg_own").get(name)),
                    "final" => final_grade(
                        st.get("avg").as_f64(),
                        thr,
                        st.get("missing").i64_or(0),
                        final_na,
                    ),
                    "exam" => {
                        let cell = st.get("cells").get(name);
                        if cell.get("auto_test_grade").as_f64() == Some(5.)
                            && cell.get("raw").as_f64().is_none()
                        {
                            yellow.insert((n - 1, cell_column));
                            "5".into()
                        } else {
                            cell.get("grade")
                                .as_f64()
                                .map(|x| {
                                    format!(
                                        "{}{}",
                                        crate::engine::core::fmt_grade(x),
                                        if !star || cell.get("violation").str_or("").is_empty() {
                                            ""
                                        } else {
                                            "*"
                                        }
                                    )
                                })
                                .unwrap_or_default()
                        }
                    }
                    "calc" => st
                        .get("calc")
                        .get(name)
                        .as_f64()
                        .map(|x| {
                            let d = calc_digits.get(name).copied().unwrap_or(2).max(0) as usize;
                            format!("{:.*}", d, x).replace('.', ",")
                        })
                        .unwrap_or_default(),
                    other => st.get(other).i64_or(0).to_string(),
                });
            }
            rows.push(r);
        }
    }
    let filt = v.get("filter");
    let mut sub_title: Vec<String> = Vec::new();
    for k in ["subject", "semester"] {
        let x = filt.get(k).str_or("");
        if !x.is_empty() {
            sub_title.push(if k == "semester" {
                layout::semester_label(&x, p).to_owned()
            } else {
                x
            });
        }
    }
    if !p.get("f_semesters").as_arr().is_empty() {
        sub_title.push(
            p.get("f_semesters")
                .str_list()
                .iter()
                .map(|s| layout::semester_label(s, p))
                .collect::<Vec<_>>()
                .join(" + "),
        );
    }
    let title = format!(
        "Журнал группы{}{}",
        only.as_ref().map(|g| format!(" {}", g)).unwrap_or_default(),
        if sub_title.is_empty() {
            String::new()
        } else {
            format!(" — {}", sub_title.join(", "))
        }
    );
    let mut legend_parts: Vec<String> = Vec::new();
    if star {
        legend_parts.push("* — отметка о нарушении (ИИ или списывание)".into());
    }
    if !dot_flags.is_empty() {
        let what: Vec<&str> = dot_flags
            .iter()
            .map(|f| match *f {
                "ai_text" => "упоминается ИИ",
                "copy_text" => "говорится о списывании",
                _ => "не указан вариант",
            })
            .collect();
        legend_parts.push(format!("• — в отзыве {}", what.join(" или ")));
    }
    legend_parts.push("пустая клетка — оценки нет".into());
    let legend = legend_parts.join("; ");
    // цвет — только у оценок; дробные («3,5») — по ближайшей целой
    let fill_of = |i: usize, x: &str| -> &'static str {
        let exam_col = i >= last_grade
            && (extra.get(i - last_grade).is_some_and(|(k, _)| *k == "exam")
                || heads[i] == "Итог по среднему");
        let custom = i >= first_grade
            && i < last_grade
            && kinds
                .get(&codes[i - first_grade])
                .is_some_and(|k| k == "custom");
        if (!exam_col && (i < first_grade || i >= last_grade)) || custom {
            return "";
        }
        match x
            .trim_end_matches(['*', '•'])
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .map(|g| crate::engine::report::grade_bucket(g) as i64)
        {
            Some(5) => "C6EFCE",
            Some(4) => "DDEBF7",
            Some(3) => "FFEB9C",
            Some(0..=2) => "F8CBAD",
            _ => "",
        }
    };
    let fills: Vec<Vec<String>> = rows
        .iter()
        .enumerate()
        .map(|(row, r)| {
            r.iter()
                .enumerate()
                .map(|(i, x)| {
                    if yellow.contains(&(row, i)) {
                        "FFFF00"
                    } else {
                        fill_of(i, x)
                    }
                    .to_string()
                })
                .collect()
        })
        .collect();
    let mut wd: Vec<u32> = Vec::new();
    let mut wx: Vec<u32> = Vec::new();
    if on("num", true) {
        wd.push(500);
        wx.push(5);
    }
    wd.push(3400);
    wx.push(34);
    if with_group {
        wd.push(1100);
        wx.push(10);
    }
    wd.extend(codes.iter().map(|_| 900u32));
    wx.extend(
        heads[first_grade..last_grade]
            .iter()
            .map(|h| (h.chars().count() as u32 + 2).clamp(8, 22)),
    );
    wd.extend(extra.iter().map(|_| 1100u32));
    wx.extend(
        heads[last_grade..]
            .iter()
            .map(|h| (h.chars().count() as u32 + 4).clamp(11, 24)),
    );
    let footer = layout::block_footer(
        core,
        p,
        groups.iter().flat_map(|g| g.get("topics").as_arr().iter()),
    );
    let column_periods = codes
        .iter()
        .enumerate()
        .map(|(i, c)| (first_grade + i, c))
        .chain(
            extra
                .iter()
                .enumerate()
                .filter(|(_, (k, _))| *k == "exam")
                .map(|(i, (_, c))| (last_grade + i, c)),
        )
        .map(|(i, c)| (i, code_periods[c].clone()))
        .collect();
    JSheet {
        bands: vec![],
        column_periods,
        title,
        legend,
        heads,
        rows,
        fills,
        wd,
        wx,
        frozen: first_grade,
        formulas,
        stats: layout::summary(&avgs, n, rounded),
        footer,
    }
}

/// Посещаемость для выгрузки: по листу на группу — даты занятий, отметки, итоги по студенту и по дню.
pub(super) fn attendance_sheets(
    core: &Arc<Core>,
    p: &Json,
    attestation: Option<&layout::Attestations>,
) -> Vec<JSheet> {
    let only = p.get("group").as_str().map(|s| s.to_string());
    let v = journal_view(core, p);
    let excel = p.get("format").as_str() != Some("docx");
    // свои подписи отметок в выгрузке («у» → «Уваж»): из запроса или из настроек
    let saved = core
        .settings()
        .get("journal_opts")
        .get("att_labels")
        .clone();
    let label = |m: &str| -> String {
        let x = p
            .get("att_labels")
            .get(m)
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| saved.get(m).as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        if x.trim().is_empty() {
            if m == "у" {
                "Уваж".to_string()
            } else {
                m.to_owned()
            }
        } else {
            x.trim().to_string()
        }
    };
    let mut out = Vec::new();
    for g in v.get("groups").as_arr().iter().filter(|g| {
        only.as_ref()
            .map(|o| o == &g.get("name").str_or(""))
            .unwrap_or(true)
    }) {
        let lessons = g.get("lessons").as_arr().to_vec();
        if lessons.is_empty() {
            continue;
        }
        let gname = g.get("name").str_or("");
        let dm = |d: &str| {
            if d.len() >= 10 {
                format!("{}.{}", &d[8..10], &d[5..7])
            } else {
                d.to_string()
            }
        };
        let mut heads = vec!["№".to_string(), "ФИО".to_string()];
        for l in &lessons {
            let note = l.get("note").str_or("");
            let note = if l.get("makeup").bool_or(false) {
                if note.is_empty() {
                    "отработка".to_string()
                } else {
                    format!("отработка, {}", note)
                }
            } else {
                note
            };
            heads.push(if note.is_empty() {
                dm(&l.get("date").str_or(""))
            } else {
                format!("{} ({})", dm(&l.get("date").str_or("")), note)
            });
        }
        heads.extend([
            "Посещено".to_string(),
            "Пропущено".to_string(),
            "Посещаемость, %".to_string(),
        ]);
        let mut rows = Vec::new();
        let mut fills = Vec::new();
        let mut marks = std::collections::BTreeSet::new();
        let mut has_closed = false;
        for (i, st) in g.get("students").as_arr().iter().enumerate() {
            let mut r = vec![(i + 1).to_string(), st.get("name").str_or("")];
            let mut f = vec![String::new(), String::new()];
            for l in &lessons {
                let d = l.get("date").str_or("");
                let m = st.get("att").get(&d).str_or("");
                // пропуск, закрытый отработкой: «н (отр. 28.11)», зелёным
                let by = st.get("att_closed").get(&d).str_or("");
                // В шаблоне серый столбец — занятие ещё не состоялось.
                // Пустая ячейка на прошедшем занятии остаётся без заливки.
                let fill = if !by.is_empty() {
                    "E2F0D9"
                } else {
                    match m.as_str() {
                        "+" => "C6EFCE",
                        "+-" => "FFEB9C",
                        "н" => "F8CBAD",
                        "у" => "DDEBF7",
                        "" if excel && l.get("held").as_bool() == Some(false) => "808080",
                        _ => "",
                    }
                };
                f.push(fill.to_owned());
                has_closed |= !by.is_empty();
                let shown = if m.is_empty() {
                    if !by.is_empty() {
                        marks.insert("н".to_owned());
                    }
                    String::new()
                } else {
                    marks.insert(m.clone());
                    label(&m)
                };
                r.push(if by.is_empty() {
                    shown
                } else {
                    format!(
                        "{} (отр. {})",
                        if shown.is_empty() { label("н") } else { shown },
                        dm(&by)
                    )
                });
            }
            r.push(st.get("att_present").i64_or(0).to_string());
            r.push(st.get("att_missed").i64_or(0).to_string());
            r.push(
                st.get("att_pct")
                    .as_f64()
                    .map(|x| format!("{}", x.round() as i64))
                    .unwrap_or_default(),
            );
            f.extend([String::new(), String::new(), String::new()]);
            rows.push(r);
            fills.push(f);
        }
        // итог по дням: сколько было
        let mut tot = vec![String::new(), "Было на занятии".to_string()];
        for l in &lessons {
            tot.push(if l.get("held").bool_or(false) {
                l.get("present").i64_or(0).to_string()
            } else {
                String::new()
            });
        }
        tot.extend([String::new(), String::new(), String::new()]);
        fills.push(tot.iter().map(|_| "HEAD".to_string()).collect());
        rows.push(tot);
        let held = g.get("lessons_held").i64_or(0);
        let mut wx = vec![5u32, 34];
        let mut wd = vec![500u32, 3400];
        for h in &heads[2..] {
            wx.push((h.chars().count() as u32 + 4).clamp(8, 18));
            wd.push(800);
        }
        let filter = p.clone().with("group", &gname);
        let mut sh = JSheet {
            column_periods: lessons
                .iter()
                .enumerate()
                .map(|(i, l)| (i + 2, l.get("semester").str_or("")))
                .collect(),
            title: format!("Посещаемость группы {}", gname),
            footer: layout::block_footer(core, &filter, lessons.iter()),
            legend: if marks.is_empty() {
                String::new()
            } else {
                let excused = match g.get("att_excused_mode").str_or("").as_str() {
                    "skip" => "по уважительной причине (занятие не учитывается)",
                    "present" => "по уважительной причине (считается присутствием)",
                    _ => "по уважительной причине (считается пропуском)",
                };
                let mut notes = [
                    ("+", "был"),
                    ("+-", "опоздал или ушёл раньше"),
                    ("н", "не был"),
                    ("у", excused),
                ]
                .into_iter()
                .filter(|(mark, _)| marks.contains(*mark))
                .map(|(mark, desc)| format!("«{}» — {desc}", label(mark)))
                .collect::<Vec<_>>();
                if has_closed {
                    notes.push("«отр. дата» — пропуск закрыт отработкой".into());
                }
                format!(
                    "Занятий: {}, проведено {held}. {}.",
                    lessons
                        .iter()
                        .filter(|l| !l.get("makeup").bool_or(false))
                        .count(),
                    notes.join("; ")
                )
            },
            heads,
            rows,
            fills,
            wd,
            wx,
            frozen: 2,
            ..Default::default()
        };
        if let Some(table) = attestation {
            let selected: Vec<_> = p
                .get("f_semester")
                .as_str()
                .filter(|s| !s.is_empty())
                .map(String::from)
                .into_iter()
                .collect();
            table.append(&mut sh, &filter, &selected, true);
        }
        out.push(sh);
    }
    out
}
