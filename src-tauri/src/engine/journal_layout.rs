//! Общая разметка предпросмотра, печатной ведомости и книги Excel.
use super::{journal_view, Core, JSheet, Json};
use crate::engine::{
    crypto, pedagogy,
    report::{self, Block, XBlock, XPage},
};
use std::sync::Arc;

/// Режим «все вместе»: подпись только при единственном фактическом
/// периоде всего блока. У одного предмета может быть правило лишь на осень,
/// а в таблице одновременно лежать и весенние работы другого предмета.
pub(super) fn block_footer<'a>(core: &Arc<Core>, p: &Json, mut records: impl Iterator<Item=&'a Json>) -> String {
    if !p.get("f_semester").str_or("").is_empty() {
        return semester_footer(core, p);
    }
    let Some(name) = records.next().and_then(|r| r.get("semester").as_str()) else {
        return String::new();
    };
    if name.is_empty() || records.any(|r| r.get("semester").as_str() != Some(name)) {
        return String::new();
    }
    semester_footer(core, &p.clone().with("f_semester", name))
}

// Не сокращаем произвольные названия, коды тем и даты занятий.
fn without_year(label: &str) -> &str {
    let Some((prefix, year)) = label.trim().rsplit_once(' ') else { return label };
    let Some((a, b)) = year.split_once('/') else { return label };
    let (Ok(y), Ok(next)) = (a.parse::<u32>(), b.parse::<u32>()) else { return label };
    if (1900..9999).contains(&y) && (next == y+1 || next == (y+1)%100)
        && matches!(prefix.trim().to_lowercase().as_str(), "1 семестр" | "2 семестр" | "1-й семестр" | "2-й семестр") {
        prefix.trim()
    } else { label }
}

pub(super) fn distinct_short_periods(terms: &[String]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    terms.iter().all(|s| seen.insert(without_year(s)))
}

pub(super) fn semester_label<'a>(label: &'a str, p: &Json) -> &'a str {
    if p.get("hide_semester_year").bool_or(false) { without_year(label) } else { label }
}

/// Полная подпись периода для выгрузки. У произвольных
/// названий берём год из календаря только при однозначном совпадении.
pub(super) fn semester_footer(core: &Arc<Core>, p: &Json) -> String {
    let label = p.get("f_semester").str_or("");
    if label.trim().is_empty() {
        return String::new();
    }
    let semester = |name: &str| {
        let n = name.split_whitespace().next()?.trim_end_matches("-й").parse::<u32>().ok()?;
        (1..=2).contains(&n).then_some(n)
    };
    let year = |name: &str| {
        let (start, end) = name.split_whitespace().find_map(|part| part.split_once('/'))?;
        let start = start.parse::<u32>().ok()?;
        let end = end.parse::<u32>().ok()?;
        if (1900..9999).contains(&start) && (end == start + 1 || end == (start + 1) % 100) {
            Some(start)
        } else {
            None
        }
    };
    let format_label = |n, y| {
        if p.get("hide_semester_year").bool_or(false) { format!("{n} семестр") }
        else { format!("{n} семестр {y}/{}", y + 1) }
    };
    if let (Some(n), Some(y)) = (semester(&label), year(&label)) {
        return format_label(n, y);
    }
    let j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    let group = p.get("group").as_str().filter(|s| !s.is_empty());
    let from_calendar = j.sem_periods.iter()
        .filter(|sp| sp.name == label && group.is_none_or(|g| sp.groups.is_empty() || sp.groups.iter().any(|name| name == g)))
        .filter_map(|sp| {
            let from_date = super::super::journal::semester_of_date(&sp.start);
            Some(format_label(semester(&label).or_else(|| semester(&from_date))?, year(&from_date)?))
        }).collect::<std::collections::BTreeSet<_>>();
    if from_calendar.len() == 1 { from_calendar.into_iter().next().unwrap_or(label) } else { label }
}


/// Единый снимок фактической аттестации. Условные двойки в альтернативном
/// блоке отчёта влияют на средние, но не на зачёты и результаты экзаменов.
#[derive(Default)]
pub(super) struct Attestations {
    // предмет → (группа, студент) → результат расчёта по этому предмету
    subjects: std::collections::BTreeMap<(String,String), std::collections::BTreeMap<(String, String), Json>>,
}

// Один и тот же порядок в предпросмотре и файле. Переставляем не только
// значения, но и стили и ссылки в формулах вида AA@.
// Формулы ядра ссылаются только на столбцы текущей строки (@).
fn order_periods(sh: &mut JSheet, periods: &std::collections::BTreeMap<String, (String, i64)>) {
    if periods.len() < 2 { return; }
    let mut order: Vec<_> = (0..sh.heads.len()).collect();
    order[sh.frozen..].sort_by_key(|i| {
        let period = sh.column_periods.get(i).and_then(|s| periods.get(s));
        (period.is_none(), period)
    });
    if order.iter().copied().eq(0..order.len()) { return; }
    let mut to = vec![0; order.len()];
    let mut labels = std::collections::HashMap::new();
    for (new, &old) in order.iter().enumerate() {
        to[old] = new;
        labels.insert(report::col(old), report::col(new));
    }
    for ((row, old), mut formula) in std::mem::take(&mut sh.formulas) {
        if formula.contains('@') {
            let mut mapped = String::new();
            for chunk in formula.split_inclusive('@') {
                if let Some(text) = chunk.strip_suffix('@') {
                    let prefix = text.trim_end_matches(|c: char| c.is_ascii_uppercase());
                    let label = &text[prefix.len()..];
                    mapped.push_str(prefix);
                    mapped.push_str(labels.get(label).map(String::as_str).unwrap_or(label));
                    mapped.push('@');
                } else {
                    mapped.push_str(chunk);
                }
            }
            formula = mapped;
        }
        sh.formulas.insert((row, to[old]), formula);
    }
    fn reorder<T: Default>(row: &mut Vec<T>, order: &[usize]) {
        *row = order.iter().map(|&i| std::mem::take(&mut row[i])).collect();
    }
    reorder(&mut sh.heads, &order);
    reorder(&mut sh.wx, &order);
    reorder(&mut sh.wd, &order);
    for row in sh.rows.iter_mut().chain(&mut sh.fills) { reorder(row, &order); }
    sh.column_periods = std::mem::take(&mut sh.column_periods).into_iter()
        .map(|(old, period)| (to[old], period)).collect();
}

impl Attestations {
    pub(super) fn read(core: &Arc<Core>, p: &Json) -> Self {
        if core.settings().get("attestation_rules").as_obj().is_empty() && core.journal.lock().unwrap_or_else(|e|e.into_inner()).unassigned_rules.is_empty() {
            return Self::default();
        }
        let v = journal_view(core, &p.clone().with("f_semester", "").with("missing_two", false));
        Self::from_view(&v, p)
    }

    fn from_view(v: &Json, p: &Json) -> Self {
        let mut table = Self::default();
        for g in v.get("groups").as_arr() {
            let group = g.get("name").str_or("");
            if p.get("group").as_str().is_some_and(|x| x != group) {
                continue;
            }
            for student in g.get("students").as_arr() {
                let key = (group.clone(), student.get("name").str_or(""));
                for a in student.get("attestations").as_arr() {
                    let subject = a.get("subject").str_or("");
                    if p.get("f_subject").as_str().is_none_or(|s| s.is_empty() || s == subject) {
                        let scope=if subject.is_empty(){group.clone()}else{String::new()};
                        table.subjects.entry((subject,scope)).or_default().insert(key.clone(), a.clone());
                    }
                }
            }
        }
        table
    }

    /// Совпадение по названию периода, а не позиции в отфильтрованном списке.
    /// При выгрузке одного периода не показываем итог за другой или весь год.
    pub(super) fn append(&self, sh: &mut JSheet, p: &Json, selected: &[String], attendance: bool) {
        if self.subjects.is_empty() { return; }
        let group = p.get("group").as_str();
        let name_col = usize::from(sh.heads.first().is_some_and(|x| x == "№"));
        let keys: Vec<_> = sh.rows.iter().map(|r| {
            let g = group.unwrap_or_else(|| r.get(name_col + 1).map(String::as_str).unwrap_or(""));
            (g.to_string(), r.get(name_col).cloned().unwrap_or_default())
        }).collect();
        let mut footer_labels = std::collections::BTreeSet::new();
        let mut periods = std::collections::BTreeMap::new();
        let mut used = false;
        for ((subject,local_group), data) in &self.subjects {
            let Some(policy) = keys.iter().find_map(|k| data.get(k)) else { continue };
            let (kind, heading, credit) = match policy.get("kind").as_str() {
                Some("credit") if attendance => ("зачёт", "Итог по семестру (+/-)", true),
                Some("credit") => ("зачёт (+/-)", "Зачёт за семестр (+/-)", true),
                Some("graded_credit") => ("зачёт с оценкой", "Зачёт с оценкой за семестр (балл)", false),
                Some("exam") => ("экзамен", "Экзамен за семестр (балл)", false),
                _ => continue,
            };
            let template = p.get("template_grade_columns").bool_or(false);
            let suffix = if subject.is_empty() {
                if group.is_some(){ " · Без привязки к предмету".into() }else{format!(" · Без привязки к предмету · группа {local_group}")}
            } else if p.get("f_subject").str_or("").is_empty() && !(template && self.subjects.len() == 1) {
                format!(" · {subject}")
            } else { String::new() };
            let terms = policy.get("semesters").as_arr();
            let shown: Vec<_> = terms.iter().filter(|term| {
                selected.is_empty() || selected.iter().any(|s| term.get("semester").as_str() == Some(s.as_str()))
            }).collect();
            if shown.is_empty() { continue; }
            let mut add = |title: String, term: Option<&str>| {
                sh.wx.push((title.chars().count() as u32 + 3).clamp(18, 35));
                sh.wd.push(1750);
                if let Some(name) = term {
                    sh.column_periods.insert(sh.heads.len(), name.to_owned());
                }
                sh.heads.push(title);
                for ((row, fills), key) in sh.rows.iter_mut().zip(&mut sh.fills).zip(&keys) {
                    let result = data.get(key).and_then(|a| match term {
                        Some(name) => a.get("semesters").as_arr().iter()
                            .find(|t| t.get("semester").as_str() == Some(name)),
                        None => Some(a)
                    });
                    let value = result.map(|x| x.get("result"));
                    let (value, fill) = match value {
                        Some(Json::Str(s)) if credit && s == "+" => ("+".to_string(), "C6EFCE"),
                        Some(Json::Str(s)) if credit && s == "-" => ("-".to_string(), "F8CBAD"),
                        Some(Json::Num(g)) if !credit && g.is_finite() => {
                            let s = crate::engine::core::fmt_grade(*g);
                            let fill = super::grade_fill(&s);
                            (s, fill)
                        }
                        _ if template && credit && result.is_some_and(|t|
                            t.get("result").as_str() == Some("-") || t.get("test_debt").bool_or(false)
                                || matches!(t.get("status").as_str(), Some("test_rejected" | "retake" | "debtor"))
                        ) => ("-".to_string(), "F8CBAD"),
                        _ => (String::new(), ""),
                    };
                    row.push(value);
                    fills.push(fill.into());
                }
            };
            for term in &shown {
                let Some(name) = term.get("semester").as_str() else { continue };
                let n = term.get("number").i64_or(0);
                let label = if shown.len() > 1 || selected.len() != 1 {
                    format!(" · {}", super::semester_short(name, p))
                } else { String::new() };
                let rank = (policy.get("academic_year").str_or(""), n);
                periods.entry(name.to_owned()).and_modify(|old| {
                    if *old < rank { *old = rank.clone(); }
                }).or_insert(rank);
                // В общем журнале разных групп период может начаться не у всех.
                if template || keys.iter().filter_map(|k| data.get(k)).any(|a| {
                    a.get("semesters").as_arr().iter().any(|t| t.get("semester").as_str() == Some(name)
                        && t.get("show_column").bool_or(true))
                }) {
                    add(format!("{heading}{label}{suffix}"), Some(name));
                }
                if let Some(y) = policy.get("academic_year").as_str().filter(|s| !s.is_empty()) {
                    if n > 0 {
                        let label = format!("{n} семестр {y}");
                        footer_labels.insert(semester_label(&label, p).to_owned());
                    }
                }
            }
            if shown.len() > 1 && shown.len() == terms.len() && !attendance {
                add(format!("Итог по предмету: {kind}{suffix}"), None);
            }
            used = true;
        }
        if !used { return; }
        order_periods(sh, &periods);
        if selected.len() == 1 && footer_labels.len() == 1 && !sh.footer.contains('/')
            && !sh.footer.ends_with(" семестр") {
            sh.footer = footer_labels.into_iter().next().unwrap_or_default();
        }
        if !attendance {
            for head in sh.heads.iter_mut().skip(sh.frozen) {
                if head == "Итог по среднему" || head == "Итог за год" {
                    *head = "Округлённый средний".into();
                } else if let Some(prefix) = head.strip_suffix(": итог").or_else(|| head.strip_suffix(": Итог по среднему")) {
                    *head = format!("{prefix}: округлённый средний");
                }
            }
        }

    }
}

pub(super) fn competencies(core: &Arc<Core>, p: &Json) -> Vec<JSheet> {
    let v = journal_view(core, &p.clone().with("learning", true));
    let mut out = vec![];
    for group in v.get("groups").as_arr() {
        let name = group.get("name").str_or("");
        if p.get("group").as_str().is_some_and(|g| g != name) {
            continue;
        }
        let Ok(m) = pedagogy::from_journal(&v, &Json::obj().with("group", &name)) else {
            continue;
        };
        let codes = m.get("codes").str_list();
        let scores = m.get("total").get("cells").as_arr();
        let indices: Vec<_> = codes.iter().enumerate()
            .filter(|(i, _)| scores.get(*i).is_some_and(|c| c.get("pct").as_f64().is_some()))
            .collect();
        // Связь с темой не равна оценке компетенции. Не печатаем
        // пустые колонки/разделы, но оставляем действительные нули и архив.
        if indices.is_empty() {
            continue;
        }
        let mut sh = JSheet {
            title: format!("Компетенции · {}", name),
            heads: vec!["Результаты обучения".into()],
            wx: vec![34],
            wd: vec![3400],
            frozen: 1,
            legend: "Баллы по критериям, % · пусто — нет данных · архив — без подтверждения критерием".into(),
            ..Default::default()
        };
        for (_, code) in &indices {
            sh.heads.push((*code).clone());
            sh.wx.push(15);
            sh.wd.push(1300);
        }
        for student in m.get("rows").as_arr().iter().chain([m.get("total")]) {
            let mut row = vec![student.get("name").str_or("")];
            row.extend(indices.iter().map(|(i, _)| {
                let x = student.get("cells").idx(*i);
                x.get("pct").as_f64().map(|n| {
                    let prefix = if x.get("archived").bool_or(false) { "архив: " } else { "" };
                    format!("{prefix}{}", n.to_string().replace('.', ","))
                }).unwrap_or_default()
            }));
            sh.fills.push(vec![
                if std::ptr::eq(student, m.get("total")) { "HEAD".into() } else { String::new() };
                row.len()
            ]);
            sh.rows.push(row);
        }
        out.push(sh)
    }
    out
}

pub(super) fn summary(avgs: &[f64], count: usize, rounded: bool) -> String {
    if avgs.is_empty() {
        return format!("Студентов: {count}. Нет оценок для расчёта успеваемости.");
    }
    let pass = avgs.iter().filter(|x| **x >= 3.).count();
    let mean = avgs.iter().sum::<f64>() / avgs.len() as f64;
    let display = if rounded {
        mean.round().to_string()
    } else {
        format!("{mean:.2}").replace('.', ",")
    };
    format!("Студентов: {count}   ·   С оценками: {}   ·   Средний балл: {}   ·   Успеваемость (средний ≥ 3): {pass} из {} ({:.0}%)",
        avgs.len(), display,avgs.len(),100.*pass as f64/avgs.len() as f64)
}

fn matrix(rows: &[Vec<String>]) -> Json {
    Json::Arr(rows.iter().map(|r| Json::from(r.as_slice())).collect())
}
fn sizes(w: &[u32]) -> Json {
    Json::Arr(w.iter().map(|x| Json::from(*x)).collect())
}

pub(super) fn excel(pages: &[XPage]) -> Json {
    let mut used = vec![];
    let pages = pages
        .iter()
        .map(|pg| {
            let mut rn = 0;
            let blocks = pg
                .blocks
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let start = b.data_start(rn, i > 0);
                    let mut formulas = Json::obj();
                    for ((r, c), v) in &b.formulas {
                        formulas.set(&format!("{r}:{c}"), v.replace('@', &(start + r).to_string()));
                    }
                    rn = start - 1 + b.rows.len() + b.tail_rows();
                    Json::obj()
                        .with("title", &b.title)
                        .with("heads", b.heads.as_slice())
                        .with("rows", matrix(&b.rows))
                        .with("fills", matrix(&b.fills))
                        .with("formulas", formulas)
                        .with("lead", b.lead)
                        .with("width", b.width())
                        .with("header_height", b.header_height(&pg.widths))
                        .with("notes", b.notes.iter().map(|n| Json::obj().with("text", n)
                            .with("height", b.note_height(n, &pg.widths))).collect::<Vec<_>>())
                        .with("bands", b.bands.iter().map(|(first,last,label)| Json::obj()
                            .with("first",*first).with("last",*last).with("label",label)).collect::<Vec<_>>())
                        .with("period", &b.period)
                })
                .collect::<Vec<_>>();
            Json::obj()
                .with("name", report::sheet_name(&pg.name, &mut used))
                .with("widths", sizes(&pg.widths))
                .with("frozen", pg.frozen)
                .with("blocks", blocks)
        })
        .collect::<Vec<_>>();
    Json::from(pages)
}

/// В A1 — семестр, если он известен; у таблиц одного периода общая подпись.
pub(super) fn page(name: String, sheets: &[&JSheet], period_heads: &[(usize, &str)]) -> XPage {
    let count = sheets.iter().map(|s| s.wx.len()).max().unwrap_or(0);
    let widths = (0..count)
        .map(|i| sheets.iter().filter_map(|s| s.wx.get(i)).copied().max().unwrap_or(10))
        .collect();
    let blocks = sheets.iter().enumerate().map(|(i, sh)| {
        // Начало следующего блока настоящих оценок распознаётся и при импорте.
        // Не повторяем семестр в отдельном заголовке или под таблицей.
        let grade_head = period_heads.iter().find(|(pos, _)| *pos == i);
        let period = if let Some((_, name)) = grade_head {
            let label = if sh.footer.is_empty() { *name } else { &sh.footer };
            format!("Оценки · {label}")
        } else if i == 0 || sheets[i - 1].footer != sh.footer {
            sh.footer.clone()
        } else {
            String::new()
        };
        let title = if sh.title.starts_with("С учётом") {
            // Начало этой надписи ещё и не даёт импорту принять условные двойки за реальные.
            "С учётом того, что несданные работы — это «2»".into()
        } else if i > 0 && grade_head.is_none() {
            sh.title.clone()
        } else {
            String::new()
        };
        let mut notes = Vec::new();
        let attendance = sh.title.starts_with("Посещаемость");
        if attendance {
            if !sh.legend.is_empty() {
                let marks = sh.legend.strip_prefix("Занятий: ").and_then(|s| s.split_once(". "))
                    .map_or(sh.legend.as_str(), |(_, marks)| marks);
                notes.push(marks.to_owned());
            }
        } else {
            // В Excel остаются только пояснения к реально встречающимся пометкам.
            // Это сохраняет их смысл и при обратном импорте книги.
            let has_mark = |mark| sh.rows.iter().flat_map(|r| r.iter().skip(sh.frozen)).any(|v| {
                let score = v.trim_end_matches(['*', '•']);
                v[score.len()..].contains(mark) && score.replace(',', ".").parse::<f64>().is_ok()
            });
            let explanations = sh.legend.split("; ").filter(|s| {
                s.starts_with("* —") && has_mark('*') || s.starts_with("• —") && has_mark('•')
            }).collect::<Vec<_>>();
            if !explanations.is_empty() { notes.push(format!("Пояснение: {}", explanations.join("; "))); }
        }
        XBlock {
            bands: sh.bands.clone(),
            title,
            period,
            notes,
            lead: sh.frozen,
            heads: sh.heads.clone(),
            rows: sh.rows.clone(),
            fills: sh.fills.clone(),
            formulas: sh.formulas.clone(),
        }
    }).collect();
    XPage { name, widths, frozen: sheets.first().map_or(0, |s| s.frozen), blocks }
}

// Альбомная A4, отступы по 720 твипов. На продолжениях повторяем ФИО и шапку.
pub(super) fn word(all: &[&JSheet], meta: &str, teacher: &str) -> (Json, Vec<Block>) {
    const WIDTH: u32 = 16838 - 1440;
    let mut pages = vec![];
    let mut blocks = vec![];
    let signature = format!("Преподаватель  ____________________  / {teacher} /");
    for sh in all {
        let lead = sh.frozen.max(1).min(sh.heads.len());
        let mut start = lead;
        loop {
            let mut ids: Vec<usize> = (0..lead).collect();
            let mut total: u32 = sh.wd[..lead].iter().sum();
            while start < sh.wd.len() && (ids.len() == lead || total + sh.wd[start] <= WIDTH) {
                total += sh.wd[start];
                ids.push(start);
                start += 1;
            }
            let widths = ids
                .iter()
                .map(|i| sh.wd[*i] * WIDTH / total.max(1))
                .collect::<Vec<_>>();
            let select = |r: &Vec<String>| {
                ids.iter()
                    .map(|i| r.get(*i).cloned().unwrap_or_default())
                    .collect::<Vec<_>>()
            };
            let heads = select(&sh.heads);
            // Оцениваем переносы в узких заголовках и длинных ФИО. Word тоже повторяет заголовки.
            let lines = |r: &[String]| {
                r.iter()
                    .zip(&widths)
                    .map(|(s, w)| {
                        s.lines()
                            .map(|l| {
                                l.chars()
                                    .count()
                                    .max(1)
                                    .div_ceil((w.saturating_sub(215) / 115).max(1) as usize)
                            })
                            .sum::<usize>()
                    })
                    .max()
                    .unwrap_or(1)
                    .max(1)
            };
            let budget = 24usize.saturating_sub(lines(&heads) + usize::from(!sh.footer.is_empty())).max(4);
            let mut at = 0;
            loop {
                let mut rows = vec![];
                let mut fills = vec![];
                let mut used = 0;
                while at < sh.rows.len() {
                    let r = select(&sh.rows[at]);
                    let h = lines(&r);
                    if !rows.is_empty() && used + h > budget {
                        break;
                    }
                    let f = select(&sh.fills[at])
                        .into_iter()
                        .map(|v| if v == "HEAD" { "D9E1F2".into() } else { v })
                        .collect::<Vec<_>>();
                    rows.push(r);
                    fills.push(f);
                    at += 1;
                    used += h;
                }
                let title = format!("ВЕДОМОСТЬ УСПЕВАЕМОСТИ · {}", sh.title);
                if !pages.is_empty() {
                    blocks.push(Block::PageBreak);
                }
                blocks.push(Block::Title(title.clone()));
                blocks.push(Block::SubBold(meta.into()));
                if !sh.legend.is_empty() {
                    blocks.push(Block::Sub(sh.legend.clone()));
                }
                blocks.push(Block::Table {
                    heads: heads.clone(),
                    widths: widths.clone(),
                    rows: rows
                        .iter()
                        .zip(&fills)
                        .map(|(r, f)| r.iter().cloned().zip(f.iter().cloned()).collect())
                        .collect(),
                });
                if !sh.stats.is_empty() {
                    blocks.push(Block::Para(sh.stats.clone()));
                }
                if !sh.footer.is_empty() { blocks.push(Block::SubBold(sh.footer.clone())); }
                blocks.push(Block::Para(signature.clone()));
                pages.push(
                    Json::obj()
                        .with("title", title)
                        .with("meta", meta)
                        .with("legend", &sh.legend)
                        .with("heads", heads.as_slice())
                        .with("widths", sizes(&widths))
                        .with("rows", matrix(&rows))
                        .with("fills", matrix(&fills))
                        .with("stats", &sh.stats)
                        .with("signature", &signature)
                        .with("footer", &sh.footer),
                );
                if at == sh.rows.len() {
                    break;
                }
            }
            if start == sh.wd.len() {
                break;
            }
        }
    }
    (Json::from(pages), blocks)
}

// Не даём незаметно выгрузить изменившиеся после открытия окна оценки.
pub(super) fn snapshot(layout: Json, p: &Json) -> Result<Json, String> {
    let digest = crypto::sha256(layout.to_string().as_bytes())
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    if p.get("snapshot")
        .as_str()
        .is_some_and(|expected| expected != digest)
    {
        return Err("Журнал изменился. Обновите предпросмотр перед сохранением.".into());
    }
    Ok(Json::obj().with("pages", layout).with("snapshot", digest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{api::handle, http::StdHttp, jimport, journal::{Entry, Journal}, zip::ZipArchive};

    fn fixture(name: &str) -> (std::path::PathBuf, Arc<Core>) {
        let dir = std::env::temp_dir().join(format!(
            "pv-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        (dir, core)
    }

    #[test]
    fn four_period_scopes_ignore_unselected_periods_and_pool_marks_not_means() {
        let (dir, core) = fixture("period-averages");
        let s1 = "Осень"; let s2 = "Весна";
        let p = Json::obj().with("group","Учебная группа").with("f_subject","ИТ")
            .with("parts",vec!["grades".to_owned()]).with("round_average",false);
        for (code,kind,sem,subject,grade) in [
            ("ПР1","work",s1,"ИТ",Some(5.)), ("Т1","test",s1,"ИТ",Some(5.)), ("Т2","test",s1,"ИТ",Some(4.)),
            ("ПР2","work",s2,"ИТ",Some(3.)), ("ПР3","work",s2,"ИТ",Some(3.)), ("ПР4","work",s2,"ИТ",Some(3.)),
            ("Т3","test",s2,"ИТ",Some(1.7)), ("Возврат","work",s2,"ИТ",Some(0.)),
            ("Не сдано","work",s2,"ИТ",None), ("Другой год","work","Давний","ИТ",Some(2.)),
            ("Другой предмет","work",s1,"Физика",Some(2.)), ("Экзамен","exam",s2,"ИТ",Some(5.))] {
            handle(&core,"journal_topic",&p.clone().with("code",code)
                .with("topic",Json::obj().with("kind",kind).with("semester",sem).with("subject",subject)
                    .with("deadline","2020-03-03"))).unwrap();
            if let Some(grade)=grade { handle(&core,"journal_set",&p.clone().with("code",code).with("student","Учебный Студент").with("grade",grade)).unwrap(); }
        }
        handle(&core,"journal_averages",&p.clone().with("averages",vec![Json::obj().with("name","Лабораторные").with("codes",["ПР1","ПР2","ПР3","ПР4","Другой год"].map(String::from).to_vec())])).unwrap();
        handle(&core,"journal_calcs",&p.clone().with("calcs",vec![Json::obj().with("name","С весами").with("expr","работы * 0.6 + тесты * 0.4").with("digits",2)])).unwrap();
        let sems = [s1,s2].map(String::from).to_vec();
        let make = |mode: &str| p.clone().with("sem_mode",mode).with("semesters",sems.clone());
        let preview = |req: &Json| handle(&core,"journal_preview",req).unwrap();
        let vals = |view: &Json, name: &str| {
            let mut found = vec![];
            for page in view.get("pages").as_arr() {
                let blocks = if page.get("blocks").is_null() { vec![page] } else { page.get("blocks").as_arr().iter().collect() };
                for b in blocks {
                    for (i,h) in b.get("heads").as_arr().iter().enumerate() {
                        if h.as_str()==Some(name) { found.push(b.get("rows").idx(0).idx(i).str_or("")); }
                    }
                }
            }
            found
        };
        for fmt in ["xlsx","docx"] {
            let one=preview(&p.clone().with("format",fmt).with("f_semester",s1));
            assert_eq!(vals(&one,"Средний по работам и тестам"),["4,67"]);
            let pooled=preview(&make("pooled").with("format",fmt));
            assert_eq!(vals(&pooled,"ПР1 [предмет: ИТ; семестр: Осень]"),["5"]);
            assert_eq!(vals(&pooled,"Средний по работам"),["3,50"]);
            assert_eq!(vals(&pooled,"Средний по тестам"),["3,67"]);
            assert_eq!(vals(&pooled,"Средний по работам и тестам"),["3,57"]);
            assert_eq!(vals(&pooled,"Лабораторные"),["3,50"]);
            assert!(!pooled.to_string().contains("Другой год") && !pooled.to_string().contains("Другой предмет"));
            let separate=preview(&make("split").with("format",fmt).with("summary",true));
            assert_eq!(vals(&separate,"Средний по работам и тестам"),["4,67","2,75"]);
            assert!(vals(&separate,"Средний за все семестры").is_empty());
            for mode in ["joined","template_total"] {
                let opts=make(mode).with("format",fmt);
                let both=preview(&opts);
                assert_eq!(vals(&both,"За выбранные семестры: Средний по тестам"),["3,67"]);
                assert_eq!(vals(&both,"За выбранные семестры: Средний по работам"),["3,50"]);
                assert_eq!(vals(&both,"Средний за все семестры"),["3,57"]);
                if mode=="joined" {
                    assert_eq!(vals(&both,"За выбранные семестры: Лабораторные"),["3,50"]);
                    assert_eq!(vals(&both,"За выбранные семестры: С весами"),["3,57"]);
                }
                let dest=dir.join(format!("{mode}.{fmt}"));
                handle(&core,"journal_export",&opts.clone().with("path",dest.to_string_lossy().to_string()).with("snapshot",both.get("snapshot").clone())).unwrap();
                let bytes=std::fs::read(dest).unwrap();
                let xml=ZipArchive::open(&bytes).unwrap().read_string(if fmt=="xlsx" {"xl/worksheets/sheet1.xml"} else {"word/document.xml"}).unwrap();
                assert!(xml.contains("За выбранные семестры: Средний по работам"));
            }
            let finals=preview(&make("joined").with("format",fmt).with("year_mode","finals"));
            assert_eq!(vals(&finals,"Средний за все семестры"),["4,00"]);
            assert_eq!(vals(&finals,"За выбранные семестры: Средний по работам и тестам"),["3,57"]);
            let twos=preview(&make("pooled").with("format",fmt).with("parts",vec!["twos".to_owned()]));
            assert_eq!(vals(&twos,"Средний по работам и тестам"),["3,38"]);
        }
        assert!(handle(&core,"journal_preview",&make("pooled").with("semesters",Vec::<String>::new())).is_err());
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn report_styles_keep_the_generated_five_yellow_and_the_real_one_green() {
        let sh = JSheet { heads: vec!["Итог".into(),"Контроль".into()], wx: vec![18,18],
            rows: vec![vec!["5".into(),"5".into()]], fills: vec![vec!["FFFF00".into(),"C6EFCE".into()]],
            ..Default::default() };
        let pages = [page("Журнал".into(), &[&sh], &[])];
        let bytes = report::xlsx_pages(&pages);
        let zip = ZipArchive::open(&bytes).unwrap();
        let sheet = zip.read_string("xl/worksheets/sheet1.xml").unwrap();
        let styles = zip.read_string("xl/styles.xml").unwrap();
        assert!(sheet.contains("r=\"A2\" s=\"13\"><v>5</v>") && sheet.contains("r=\"B2\" s=\"4\"><v>5</v>"));
        assert!(styles.contains("fgColor rgb=\"FFFFFF00\"") && styles.contains("fgColor rgb=\"FFC6EFCE\""));
    }

    #[test]
    fn template_writes_selected_semester_bands_and_credit_marks_on_one_sheet() {
        let (dir, core) = fixture("horizontal-template");
        let s1 = "1 семестр 2026/27";
        let s2 = "2 семестр 2026/27";
        let sub = "Учебный предмет";
        let p = Json::obj().with("group","Учебная группа").with("f_subject",sub);
        let student = "Учебный Студент";
        let rule = Json::obj().with("kind","credit").with("academic_year","2026/2027")
            .with("semesters",vec![Json::obj().with("semester",s1).with("test_code","И1"),
                                   Json::obj().with("semester",s2).with("test_code","И2")])
            .with("test_requirement","always").with("test_min",2.5);
        handle(&core,"set_settings",&Json::obj().with("settings",Json::obj()
            .with("attestation_rules",Json::obj().with(sub,rule)))).unwrap();
        for (sem,work,test,exam,grade) in [(s1,"Работа А","Тест А","И1",5), (s2,"Работа Б","Тест Б","И2",2)] {
            for (code,k,val) in [(work,"work",4),(test,"test",4),(exam,"exam",grade)] {
                handle(&core,"journal_topic",&p.clone().with("code",code).with("topic",Json::obj()
                    .with("semester",sem).with("kind",k).with("subject",sub))).unwrap();
                handle(&core,"journal_set",&p.clone().with("code",code).with("student",student).with("grade",val)).unwrap();
            }
        }
        let path = dir.join("учебный-журнал.xlsx");
        for (periods, both) in [(vec![s1],false),(vec![s1,s2],true)] {
            let req = p.clone().with("format","xlsx").with("sem_mode","template")
                .with("semesters",periods.iter().map(|s|s.to_string()).collect::<Vec<_>>())
                .with("parts",vec!["grades".to_string()]).with("path",path.to_string_lossy().to_string());
            let preview = handle(&core,"journal_preview",&req).unwrap();
            let b = preview.get("pages").idx(0).get("blocks").idx(0);
            let heads = b.get("heads").as_arr().iter().map(|x| x.str_or("")).collect::<Vec<_>>();
            assert_eq!(&heads[..10], ["№","Студент","Работа А","Тест А","Средний по работам","Средний по тестам",
                "Долги","Средний по работам и тестам","Итоговый тест за семестр","Зачёт за семестр (+/-)"]);
            assert_eq!(b.get("rows").idx(0).idx(9).as_str(),Some("+"));
            assert_eq!(b.get("bands").as_arr().len(),periods.len());
            assert_eq!(heads.iter().filter(|h|h.as_str()=="Студент").count(),1);
            if both {
                assert!(heads[10].is_empty());
                assert_eq!(&heads[11], "Работа Б");
                assert_eq!(heads.last().unwrap(),"Зачёт за семестр (+/-)");
                assert_eq!(b.get("rows").idx(0).idx(18).as_str(),Some("-"));
            } else { assert_eq!(heads.len(),10); }
            handle(&core,"journal_export",&req.with("snapshot",preview.get("snapshot").clone())).unwrap();
            let bytes=std::fs::read(&path).unwrap();
            let archive=ZipArchive::open(&bytes).unwrap();
            let sheet=archive.read_string("xl/worksheets/sheet1.xml").unwrap();
            assert!(archive.read_string("xl/worksheets/sheet2.xml").is_none());
            assert!(sheet.contains("A1:J1") && sheet.contains("1 семестр 2026/2027"));
            assert_eq!(sheet.contains("L1:S1") && sheet.contains("2 семестр 2026/2027"),both);
            assert!(sheet.contains("r=\"J3\" t=\"inlineStr\" s=\"4\""));
            assert!(sheet.contains("r=\"I3\" s=\"4\"><v>5</v>")); // real test: green, numeric, not a formula
            if both { assert!(sheet.contains("r=\"S3\" t=\"inlineStr\" s=\"7\"")); }
        }
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn same_visible_pr_keeps_three_independent_columns_after_reload_and_round_trip() {
        let (dir, core) = fixture("scoped-pr");
        let open = || Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let p = Json::obj().with("group", "Т-1");
        let student = "Тестов Лев";
        let topic = |subject: &str, semester: &str| Json::obj().with("kind", "work")
            .with("subject", subject).with("semester", semester);
        let create = |subject: &str, semester: &str| p.clone().with("code", "ПР1").with("create_only", true)
            .with("topic", topic(subject, semester));
        let find = |state: &Json, subject: &str, term: &str| state.get("groups").idx(0).get("topics")
            .as_arr().iter().find(|t| t.get("subject").as_str() == Some(subject) && t.get("semester").as_str() == Some(term))
            .unwrap().get("code").str_or("");
        let grade = |core: &Arc<Core>, code: &str, value: i32| {
            handle(core, "journal_set", &p.clone().with("code", code).with("student", student).with("grade", value)).unwrap();
        };
        // This is the v2.2.8 representation: literal code used as the persisted key.
        handle(&core, "journal_topic", &p.clone().with("code", "ПР1").with("topic", topic("Excel", "I"))).unwrap();
        grade(&core, "ПР1", 5);
        drop(core);
        let core = open();
        let view = handle(&core, "journal_topic", &create("Excel", "II")).unwrap();
        let second = find(&view, "Excel", "II");
        let view = handle(&core, "journal_topic", &create("Access", "I")).unwrap();
        let third = find(&view, "Access", "I");
        assert_ne!("ПР1", second);
        assert_ne!(second, third);
        assert!(handle(&core, "journal_topic", &create("Excel", "I")).is_err());
        grade(&core, &second, 4);
        grade(&core, &third, 3);

        let edit = p.clone().with("code", &third).with("to", "ПР2").with("topic", topic("Access", "I"));
        let renamed = handle(&core, "journal_topic", &edit).unwrap();
        assert_eq!(find(&renamed, "Access", "I"), "ПР2");
        assert!(handle(&core, "journal_topic", &p.clone().with("code", "ПР2").with("to", "ПР1")
            .with("topic", topic("Excel", "I"))).is_err());
        handle(&core, "journal_topic", &p.clone().with("code", "ПР2").with("to", "ПР1").with("topic", topic("Access", "I"))).unwrap();
        drop(core);
        let core = open();
        let j = core.journal.lock().unwrap().clone();
        assert_eq!(j.codes_of("Т-1").len(), 3);
        assert_eq!(j.entries.iter().find(|e| e.code == "ПР1").unwrap().grade, Some(5.));
        assert_eq!(j.entries.iter().find(|e| e.code == second).unwrap().grade, Some(4.));
        assert_eq!(j.entries.iter().find(|e| j.topic("Т-1", &e.code).subject == "Access").unwrap().grade, Some(3.));
        for format in ["xlsx", "docx"] {
            let path = dir.join(format!("same-code.{format}"));
            let options = p.clone().with("format", format).with("path", path.to_string_lossy().to_string()).with("parts", vec!["grades".to_string()]);
            let preview = handle(&core, "journal_preview", &options).unwrap();
            let contents = preview.get("pages").to_string();
            assert!(contents.contains("ПР1") && !contents.contains("@pv-pr:"), "{contents}");
            handle(&core, "journal_export", &options.with("snapshot", preview.get("snapshot").clone())).unwrap();
            if format == "xlsx" {
                let mut imported = Journal::default();
                let bytes = std::fs::read(path).unwrap();
                jimport::run(&mut imported, &bytes, &jimport::Opts { group: "Т-1".into(), grades: true, add_students: true, ..Default::default() }, true, 2026, 1).unwrap();
                assert_eq!(imported.entries.len(), 3, "{:?}", imported.entries);
                for (subject, sem, value) in [("Excel", "I", 5.), ("Excel", "II", 4.), ("Access", "I", 3.)] {
                    let key = imported.topic_key_in("Т-1", "ПР1", subject, sem, "").unwrap();
                    assert_eq!(imported.entries.iter().find(|e| e.code == key).unwrap().grade, Some(value));
                }
            }
        }
        let mut existing = j;
        let ambiguous = report::xlsx_table_ex("Журнал", "", &["Студент".into(), "ПР1".into()],
            &[vec![student.into(), "2".into()]], &[], &[], 0);
        let opts = jimport::Opts { group: "Т-1".into(), grades: true, overwrite: true, ..Default::default() };
        let report = jimport::run(&mut existing, &ambiguous, &opts, true, 2026, 1).unwrap();
        assert!(report.get("skipped").to_string().contains("неоднозначна"));
        assert_eq!(existing.entries.iter().find(|e| e.code == "ПР1").unwrap().grade, Some(5.));
        jimport::run(&mut existing, &ambiguous, &jimport::Opts { subject: "Excel".into(), semester: "II".into(), ..opts }, true, 2026, 1).unwrap();
        assert_eq!(existing.entries.iter().find(|e| e.code == second).unwrap().grade, Some(2.));
        assert_eq!(existing.entries.iter().find(|e| e.code == "ПР1").unwrap().grade, Some(5.));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn result_columns_follow_their_own_period_without_changing_results_or_formula_links() {
        let (dir, core) = fixture("result-columns");
        let p = Json::obj().with("group", "Группа").with("f_subject", "Предмет")
            .with("parts", vec!["grades".to_owned()]).with("format","xlsx");
        let configure = |mode: &str, count: usize| {
            let terms = vec![
                Json::obj().with("semester", "Осень"),
                Json::obj().with("semester", "Весна").with("result_column", mode),
            ];
            let rule = Json::obj().with("academic_year","2026/2027")
                .with("kind","credit").with("test_requirement","optional")
                .with("semesters",Json::Arr(terms[..count].to_vec()));
            handle(&core,"set_settings",&Json::obj().with("settings",
                Json::obj().with("attestation_rules",Json::obj().with("Предмет",rule))))
        };
        let topic = |code: &str, period: &str| {
            handle(&core,"journal_topic",&p.clone().with("code",code)
                .with("topic",Json::obj().with("kind","work").with("subject","Предмет")
                    .with("semester",period))).unwrap();
        };
        let set = |student: &str, code: &str, grade: i64| {
            handle(&core,"journal_set",&p.clone().with("student",student).with("code",code)
                .with("grade", grade)).unwrap();
        };
        let table = |mode: &str| {
            let mut opts = p.clone().with("sem_mode",mode);
            if mode != "filter" {
                opts.set("semesters",vec!["Осень".to_owned(),"Весна".to_owned()]);
            }
            let view = handle(&core,"journal_preview",&opts).unwrap();
            assert_eq!(view.get("pages").as_arr().len(),1);
            view.get("pages").idx(0).get("blocks").idx(0).clone()
        };
        let credits = |block: &Json| block.get("heads").str_list().into_iter()
            .filter(|s| s.starts_with("Зачёт за семестр")).count();
        topic("ПР2","Осень");
        set("Пример А","ПР2",4);
        set("Пример Б","ПР2",5);
        configure("auto",1).unwrap();
        assert_eq!(credits(&table("filter")),1);
        assert!(configure("unknown",2).is_err());
        configure("auto",2).unwrap();
        topic("ПР1","Весна");
        for mode in ["filter","joined","summary"] {
            assert_eq!(credits(&table(mode)),1,"{mode}");
        }
        configure("show",2).unwrap();
        assert_eq!(credits(&table("filter")),2);
        configure("auto",2).unwrap();
        set("Пример Б","ПР1",3);
        for mode in ["filter","joined","summary"] {
            let b = table(mode);
            let heads = b.get("heads").str_list();
            let pos = |text:&str| heads.iter().position(|v| v.contains(text)).unwrap();
            let first = pos("Зачёт за семестр (+/-) · Осень");
            let second = pos("Зачёт за семестр (+/-) · Весна");
            let autumn = pos(if mode=="summary" {"Осень: средний"} else {"ПР2"});
            let spring = pos(if mode=="summary" {"Весна: средний"} else {"ПР1"});
            assert!(autumn < first && first < spring && spring < second && second < pos("Итог по предмету"),
                    "{mode}: {heads:?}");
            let row = b.get("rows").idx(1);
            assert_eq!(row.idx(first).as_str(),Some("+"));
            assert_eq!(row.idx(second).as_str(),Some("+"));
            assert_eq!(b.get("rows").idx(0).idx(second).as_str(),Some(""));
            assert_eq!(b.get("fills").idx(1).idx(second).as_str(),Some("C6EFCE"));
            if mode == "filter" {
                let f = b.get("formulas").get(&format!("1:{}",pos("Средний"))).str_or("");
                assert!(f.contains("AVERAGE(E3,C3)"),"{f}");
            }
        }
        configure("hide",2).unwrap();
        let hidden = table("filter");
        assert_eq!(credits(&hidden),1);
        assert!(hidden.get("heads").str_list().iter().any(|h|h=="ПР1"));
        let view = journal_view(&core,&p);
        let b = view.get("groups").idx(0).get("students").idx(1).get("attestation");
        assert_eq!(b.get("semesters").idx(1).get("result").as_str(),Some("+"));
        assert_eq!(b.get("result").as_str(),Some("+"));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn attestation_results_follow_period_subject_and_group_in_both_layouts() {
        let term = |name: &str, n: i64, result: Json| Json::obj()
            .with("semester", name).with("number", n).with("result", result);
        let policy = |subject: &str, kind: &str, mark: Json, end: Json| Json::obj()
            .with("subject", subject)
            .with("kind", kind)
            .with("academic_year", "2026/2027")
            .with("semesters", vec![
                term("Осень", 1, mark),
                term("Весна", 2, end.clone()),
            ])
            .with("result", end);
        let group = |name: &str, policies: Vec<Json>| Json::obj().with("name", name)
            .with("students", vec![Json::obj().with("name","Тестов Лев").with("attestations", policies)]);
        let view = Json::obj().with("groups", vec![
            group("А", vec![
                policy("Данные", "credit", "+".into(), "+".into()),
                policy("Сети", "exam", 4.into(), 5.into()),
                policy("Алгоритмы", "graded_credit", 3.into(), Json::Null),
            ]),
            group("Б", vec![policy("Данные", "credit", Json::Null, Json::Null)]),
        ]);
        let build = || JSheet {
            heads: vec!["Студент".into(), "Группа".into()],
            rows: vec![vec!["Тестов Лев".into(), "А".into()],vec!["Тестов Лев".into(), "Б".into()]],
            fills: vec![vec![String::new(); 2]; 2],
            wx: vec![32,12], wd: vec![3400,1100], frozen:2,
            ..Default::default()
        };
        let single = Json::obj().with("f_subject","Данные");
        let mut sh = build();
        Attestations::from_view(&view,&single).append(&mut sh,&single,&["Осень".into()],false);
        assert_eq!(sh.heads, ["Студент", "Группа", "Зачёт за семестр (+/-)"]);
        assert_eq!(sh.rows[0][2], "+");
        assert_eq!(sh.rows[1][2], "");
        assert_eq!(sh.footer, "1 семестр 2026/2027");
        let mut all = build();
        let p = Json::obj();
        Attestations::from_view(&view,&p).append(&mut all,&p,&[],false);
        let cell = |prefix: &str, subject: &str| {
            let at = all.heads.iter().position(|v| v.starts_with(prefix) && v.ends_with(subject)).unwrap();
            all.rows[0][at].as_str()
        };
        assert_eq!(cell("Итог по предмету", "Данные"), "+");
        assert_eq!(cell("Итог по предмету", "Сети"), "5");
        assert_eq!(cell("Итог по предмету", "Алгоритмы"), "");
        assert_eq!(cell("Экзамен за семестр", "Сети"), "4");
        assert_eq!(cell("Зачёт с оценкой за семестр", "Алгоритмы"), "3");
        assert!(all.footer.is_empty());
        for rows in [&all.rows,&all.fills] {
            assert!(rows.iter().all(|r| r.len() == all.heads.len()));
        }
        let output = report::xlsx_pages(&[page("Журнал".into(), &[&all], &[])]);
        let xml = ZipArchive::open(&output).unwrap().read_string("xl/worksheets/sheet1.xml").unwrap();
        assert!(xml.contains("<v>4</v>") && xml.contains("<v>5</v>") && xml.contains(">+</t>"));
        assert!(!xml.contains("результат аттестации") && !xml.contains("Дисциплина:"));
        let (pages, blocks) = word(&[&sh, &all], "", "");
        assert_eq!(pages.idx(0).get("footer").as_str(),Some("1 семестр 2026/2027"));
        let doc = report::docx_blocks("Тест", &blocks, true);
        let xml = ZipArchive::open(&doc).unwrap().read_string("word/document.xml").unwrap();
        for caption in ["Зачёт за семестр (+/-)", "1 семестр 2026/2027", "Итог по предмету", ">+</w:t>"] {
            assert!(xml.contains(caption), "{caption}");
        }
    }

    #[test]
    fn semester_is_first_in_excel_and_last_in_word_and_formulas_match_the_preview() {
        let (dir, core) = fixture("period-caption");
        let term = "1 семестр 2026/27";
        let p = Json::obj().with("group","Тест").with("f_semester",term)
            .with("parts",vec!["grades".to_string(),"twos".into(),"attendance".into()])
            .with("layout","one");
        assert_eq!(semester_footer(&core, &p.clone().with("hide_semester_year",true)), "1 семестр");
        assert!(!distinct_short_periods(&[term.to_owned(), "1 семестр 2027/28".into()]));
        assert_eq!(without_year("Поток 2026/27"), "Поток 2026/27");
        assert_eq!(semester_footer(&core, &p), "1 семестр 2026/2027");
        let records = [Json::obj().with("semester", term), Json::obj().with("semester","2 семестр 2026/27")];
        let no_filter = Json::obj();
        assert_eq!(block_footer(&core, &no_filter, records[..1].iter()), "1 семестр 2026/2027");
        assert!(block_footer(&core, &no_filter, records.iter()).is_empty());
        {
            let mut j = core.journal.lock().unwrap();
            j.rosters.insert("Тест".into(), vec!["Тестов Лев".into()]);
            j.set_lesson("Тест", "", crate::engine::journal::Lesson {
                date:"2026-09-10".into(), ..Default::default()
            });
            j.set_mark("Тест", "Тестов Лев", "2026-09-10", "у");
        }
        handle(&core,"journal_topic",&p.clone().with("code","ПР1")
            .with("topic",Json::obj().with("kind","work").with("semester",term))).unwrap();
        handle(&core,"journal_set",&p.clone().with("student","Тестов Лев")
            .with("code","ПР1").with("grade",4)).unwrap();
        for fmt in ["xlsx","docx"] {
            let path = dir.join(format!("period.{fmt}"));
            let options = p.clone().with("format",fmt).with("path",path.to_string_lossy().to_string());
            let preview = handle(&core,"journal_preview",&options).unwrap();
            let pages = preview.get("pages");
            let tables = if fmt == "xlsx" { pages.idx(0).get("blocks") } else { pages };
            assert!(tables.as_arr().len() >= 3);
            if fmt == "xlsx" {
                assert_eq!(tables.idx(0).get("title").as_str(), Some(""));
                assert_eq!(tables.idx(0).get("period").as_str(), Some("1 семестр 2026/2027"));
                assert!(tables.as_arr().iter().skip(1).all(|t| t.get("period").as_str() == Some("")));
                assert_eq!(tables.idx(2).get("fills").idx(0).idx(2).as_str(), Some("DDEBF7"));
            } else {
                assert!(tables.as_arr().iter().all(|table| table.get("footer").as_str() == Some("1 семестр 2026/2027")));
            }
            handle(&core,"journal_export",&options.with("snapshot",preview.get("snapshot").clone())).unwrap();
            let bytes = std::fs::read(path).unwrap();
            let xml = ZipArchive::open(&bytes).unwrap().read_string(if fmt == "xlsx" {
                "xl/worksheets/sheet1.xml"
            } else { "word/document.xml" }).unwrap();
            if fmt == "xlsx" {
                assert!(xml.contains("<c r=\"A1\" t=\"inlineStr\" s=\"10\"><is><t xml:space=\"preserve\">1 семестр 2026/2027</t>"));
                assert!(xml.contains("<c r=\"A2\" t=\"inlineStr\" s=\"2\"><is><t xml:space=\"preserve\">№</t>"));
                assert!(!xml.contains("ht=\"105\""));
                assert!(!xml.contains("Дисциплина:") && !xml.contains("результат аттестации"));
                assert!(!xml.contains("отметка о нарушении") && !xml.contains("пустая клетка"));
                for (i, cell) in ["C3", "C7"].iter().enumerate() {
                    let formula = format!("ROUND(AVERAGE({cell}),2)");
                    assert!(tables.idx(i).get("formulas").to_string().contains(&formula));
                    assert!(xml.contains(&format!("<f>{formula}</f><v>4</v>")));
                }
                assert_eq!(xml.matches("1 семестр 2026/2027").count(), 1);
                let mut imported = crate::engine::journal::Journal::default();
                let import_opts = crate::engine::jimport::Opts {
                    group: "Выгрузка".into(), grades: true, attendance: true, add_students: true,
                    ..Default::default()
                };
                crate::engine::jimport::run(&mut imported, &bytes, &import_opts, true, 2026, 0).unwrap();
                assert_eq!(imported.rosters["Выгрузка"], vec!["Тестов Лев"]);
                assert_eq!(imported.entries.len(), 1);
                assert_eq!(imported.entries[0].grade, Some(4.));
                assert_eq!(imported.mark("Выгрузка", "Тестов Лев", "2026-09-10"), "у");
            } else {
                assert!(xml.rfind("1 семестр 2026/2027").unwrap() > xml.rfind("Было на занятии").unwrap());
            }
        }
        core.settings.lock().unwrap().set("journal_opts",Json::obj().with("hide_semester_year",true));
        let short = handle(&core,"journal_preview",&p).unwrap();
        let short_table = short.get("pages").idx(0).get("blocks").idx(0);
        assert_eq!(short_table.get("period").as_str(),Some("1 семестр"));
        assert_eq!(short_table.get("rows").idx(0).idx(2).as_str(),Some("4"));
        assert_eq!(journal_view(&core,&p).get("filter").get("semester").as_str(),Some(term));
        let path = dir.join("short.xlsx");
        handle(&core,"journal_export",&p.with("snapshot",short.get("snapshot").clone())
            .with("path",path.to_string_lossy().to_string())).unwrap();
        let bytes = std::fs::read(path).unwrap();
        let xml = ZipArchive::open(&bytes).unwrap().read_string("xl/worksheets/sheet1.xml").unwrap();
        assert!(xml.contains(">1 семестр</t>") && !xml.contains("2026/27") && !xml.contains("2026/2027"));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_worksheet_keeps_both_semesters_attendance_and_real_grades() {
        let (dir, core) = fixture("one-journal-sheet");
        let p = Json::obj().with("group", "Тест").with("f_subject", "Предмет")
            .with("sem_mode", "each").with("layout", "sheets") // старые настройки
            .with("parts", vec!["grades".to_owned(), "twos".into(), "attendance".into()])
            .with("competencies", true);
        let terms = ["1 семестр 2025/26", "2 семестр 2025/26"];
        let dates = ["2025-10-10", "2026-03-10"];
        let name = "Тестов Лев";
        let p = p.with("semesters", terms.iter().map(|t| (*t).to_string()).collect::<Vec<_>>())
            .with("cols", Json::obj().with("num", false));
        handle(&core, "journal_roster", &p.clone().with("names", vec![name.to_owned()])).unwrap();
        for (i, code) in ["ПР1", "ПР2"].iter().enumerate() {
            handle(&core, "journal_topic", &p.clone().with("code", *code).with("topic", Json::obj()
                .with("subject", "Предмет").with("kind", "work").with("semester", terms[i])
                .with("issued", dates[i]))).unwrap();
            handle(&core, "journal_set", &p.clone().with("student", name).with("code", *code)
                .with("grade", if i == 0 { 4 } else { 5 })).unwrap();
            handle(&core, "journal_lesson", &p.clone().with("date", dates[i]).with("subject", "Предмет")).unwrap();
            handle(&core, "journal_marks", &p.clone().with("date", dates[i])
                .with("all", if i == 0 { "у" } else { "+" })).unwrap();
        }
        handle(&core, "journal_topic", &p.clone().with("code", "Не сдана").with("topic", Json::obj()
            .with("subject", "Предмет").with("kind", "work").with("semester", terms[0])
            .with("issued", "2025-10-12").with("deadline", "2025-10-15T20:00"))).unwrap();
        core.journal.lock().unwrap().entries.iter_mut().find(|e| e.code == "ПР1").unwrap().learning = Json::obj()
            .with("scores", vec![Json::obj().with("code", "ПК-1").with("criterion", "Расчёт")
                .with("points", 1).with("max", 2)]);
        let path = dir.join("stacked.xlsx").to_string_lossy().to_string();
        let req = p.clone().with("path", &path);
        let preview = handle(&core, "journal_preview", &req).unwrap();
        let pages = preview.get("pages").as_arr();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].get("name").as_str(), Some("Журнал"));
        let tables = pages[0].get("blocks").as_arr();
        assert_eq!(tables.len(), 8);
        assert_eq!(tables[0].get("title").as_str(), Some(""));
        assert!(tables[1].get("title").str_or("").contains("несданные"));
        assert!(tables[2].get("title").str_or("").contains("Посещаемость"));
        assert!(tables[3].get("title").str_or("").contains("Компетенции"));
        assert_eq!(tables[0].get("period").as_str(), Some("1 семестр 2025/2026"));
        assert_eq!(tables[4].get("period").as_str(), Some("Оценки · 2 семестр 2025/2026"));
        assert_eq!(tables[4].get("title").as_str(), Some(""));
        assert_eq!(tables.iter().filter(|t| !t.get("period").str_or("").is_empty()).count(), 2);
        assert_eq!(tables[6].get("fills").idx(0).idx(2).as_str(), Some("C6EFCE"));
        assert!(tables[7].get("title").str_or("").contains("итоги по семестрам"));
        let year = preview.to_string();
        assert!(!year.contains("Дисциплина:") && !year.contains("Занятий:"));
        assert!(year.contains("«Уваж» —") && year.contains("«+» —") && !year.contains("«н» —"));
        let f = tables[4].get("formulas").get("0:2").str_or("");
        assert!(f.starts_with("ROUND(AVERAGE(B") && !f.contains("@") && !f.contains("B2)"));
        handle(&core, "journal_export", &req.with("snapshot", preview.get("snapshot").clone())).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let zip = ZipArchive::open(&bytes).unwrap();
        let book = zip.read_string("xl/workbook.xml").unwrap();
        let xml = zip.read_string("xl/worksheets/sheet1.xml").unwrap();
        assert_eq!(book.matches("<sheet name=").count(), 1);
        assert!(zip.read_string("xl/worksheets/sheet2.xml").is_none());
        assert!(xml.contains(&format!("<f>{f}</f><v>5</v>")));
        assert_eq!(xml.matches("1 семестр 2025/2026").count(), 1);
        assert_eq!(xml.matches("2 семестр 2025/2026").count(), 1);
        handle(&core, "journal_import_xlsx", &Json::obj().with("group", "Копия").with("path", &path)
            .with("add_students", true).with("dry", false).with("year", 2025)).unwrap();
        {
            let j = core.journal.lock().unwrap();
            assert_eq!(j.rosters["Копия"], vec![name]);
            let found: Vec<_> = j.entries.iter().filter(|e| e.group == "Копия").collect();
            assert_eq!(found.len(), 2);
            assert!(found.iter().any(|e| e.code == "ПР1" && e.grade == Some(4.)));
            assert!(found.iter().any(|e| e.code == "ПР2" && e.grade == Some(5.)));
            assert_eq!(j.mark("Копия", name, dates[0]), "у");
            assert_eq!(j.mark("Копия", name, dates[1]), "+");
        }
        let doc = handle(&core, "journal_preview", &p.with("format", "docx")).unwrap();
        assert!(doc.get("pages").as_arr().len() >= tables.len());
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn year_respects_debt_rules_and_selected_semesters_in_both_grade_blocks() {
        let (dir, core) = fixture("year");
        let p = Json::obj()
            .with("group", "Тест")
            .with("semesters", vec!["I".to_owned(), "II".to_owned()])
            .with("parts", vec!["grades".to_owned(), "twos".to_owned()])
            .with("layout", "one");
        core.settings.lock().unwrap().set(
            "journal_opts",
            Json::obj()
                .with("viol_debt", "all")
                .with("viol_debt_grade", "drop"),
        );
        for (code, term, grade, violation) in [
            ("ПР1", "I", 5, ""),
            ("ПР2", "II", 2, "ai"),
            ("Скрытая", "III", 3, ""),
        ] {
            handle(
                &core,
                "journal_topic",
                &p.clone()
                    .with("code", code)
                    .with("topic", Json::obj().with("kind", "work").with("semester", term)),
            )
            .unwrap();
            handle(
                &core,
                "journal_set",
                &p.clone()
                    .with("student", "Примеров Ян")
                    .with("code", code)
                    .with("grade", grade)
                    .with("violation", violation),
            )
            .unwrap();
        }
        let preview = |options: &Json| handle(&core, "journal_preview", options).unwrap();
        let first = |b: &Json| {
            b.get("rows")
                .idx(0)
                .as_arr()
                .iter()
                .map(|x| x.str_or(""))
                .collect::<Vec<_>>()
        };
        for mode in ["summary", "joined"] {
            let req = p.clone().with("sem_mode", mode);
            let out = preview(&req);
            let blocks = out.get("pages").idx(0).get("blocks").as_arr();
            assert_eq!(blocks.len(), 2);
            for b in blocks {
                let row = first(b);
                assert_eq!(&row[row.len() - 3..], ["5,00", "1", "5"]);
                assert!(!b.to_string().contains("Скрытая"));
            }
            let doc = preview(&req.clone().with("format", "docx"));
            assert!(!doc.to_string().contains("Скрытая"));
            let na = preview(&req.with("final_na", true));
            let b = na.get("pages").idx(0).get("blocks").idx(0);
            let head = if mode == "summary" {
                "II: итог"
            } else {
                "II: Итог по среднему"
            };
            let pos = b.get("heads").str_list().iter().position(|v| v == head).unwrap();
            assert_eq!(b.get("rows").idx(0).idx(pos).as_str(), Some("н/а"));
        }
        // Исключённая двойка не считается нулём и не подменяет отсутствие данных.
        let empty = preview(
            &p.clone()
                .with("sem_mode", "summary")
                .with("semesters", vec!["II".to_owned()]),
        );
        let row = first(empty.get("pages").idx(0).get("blocks").idx(0));
        assert_eq!(&row[row.len() - 3..], ["", "1", ""]);
        // В итог по всем оценкам складываются сами баллы, а не округлённые средние.
        handle(
            &core,
            "journal_set",
            &p.clone()
                .with("student", "Примеров Ян")
                .with("code", "ПР2")
                .with("grade", 4)
                .with("violation", "none"),
        )
        .unwrap();
        handle(
            &core,
            "journal_topic",
            &p.clone()
                .with("code", "ПР4")
                .with("topic", Json::obj().with("kind", "work").with("semester", "II")),
        )
        .unwrap();
        handle(
            &core,
            "journal_set",
            &p.clone()
                .with("student", "Примеров Ян")
                .with("code", "ПР4")
                .with("grade", 4),
        )
        .unwrap();
        let weighted = preview(&p.clone().with("sem_mode", "summary"));
        let row = first(weighted.get("pages").idx(0).get("blocks").idx(0));
        assert_eq!(&row[row.len() - 3..], ["4,33", "0", "4"]);
        let finals = preview(&p.with("sem_mode", "summary").with("year_mode", "finals"));
        let row = first(finals.get("pages").idx(0).get("blocks").idx(0));
        assert_eq!(&row[row.len() - 3..], ["4,50", "0", "5"]);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn attendance_only_keeps_marks_and_does_not_export_a_grade_summary() {
        let (dir, core) = fixture("attendance");
        core.journal.lock().unwrap().rosters.insert("Тест".into(), vec!["Примеров Ян".into()]);
        let p = Json::obj().with("group", "Тест");
        for (date, mark) in [("2025-11-11", "+"), ("2025-11-12", "н")] {
            handle(&core, "journal_lesson", &p.clone().with("date", date)).unwrap();
            let marks = vec![Json::obj()
                .with("date", date)
                .with("student", "Примеров Ян")
                .with("mark", mark)];
            handle(&core, "journal_marks", &p.clone().with("marks", marks)).unwrap();
        }
        let move_req = p.clone().with("old", "2025-11-11").with("date", "2025-11-12");
        assert!(handle(&core, "journal_lesson", &move_req).is_err());
        let v = handle(&core, "journal", &p).unwrap();
        let term = "1 семестр 2025/26";
        assert!(v.get("semesters").str_list().contains(&term.to_owned()));
        let g = v.get("groups").idx(0);
        assert_eq!(g.get("lessons").as_arr().len(), 2);
        let marks = g.get("students").idx(0).get("att");
        assert_eq!(marks.get("2025-11-11").as_str(), Some("+"));
        assert_eq!(marks.get("2025-11-12").as_str(), Some("н"));
        for mode in ["summary", "each", "joined"] {
            let out = handle(
                &core,
                "journal_preview",
                &p.clone()
                    .with("sem_mode", mode)
                    .with("semesters", vec!["Без занятий".to_owned(), term.to_owned()])
                    .with("parts", vec!["attendance".to_owned()]),
            )
            .unwrap();
            let layout = out.get("pages").to_string();
            assert!(layout.contains("Посещаемость, %"));
            assert!(!layout.contains("Итог за год"));
        }
        // Во втором семестре студент пришёл на отработку за первый семестр.
        // Переключение фильтра не должно зачислить её на другой пропуск.
        for (date, makeup, mark) in [("2026-02-01", false, "н"), ("2026-02-02", true, "+")] {
            let lesson = p.clone().with("date", date).with("makeup", makeup).with("for", "2025-11-12");
            handle(&core, "journal_lesson", &lesson).unwrap();
            handle(&core, "journal_marks", &lesson.with("all", mark)).unwrap();
        }
        for (name, pct) in [(term, 100.), ("2 семестр 2025/26", 0.)] {
            let v = handle(&core, "journal", &p.clone().with("f_semester", name)).unwrap();
            let s = v.get("groups").idx(0).get("students").idx(0);
            assert_eq!(s.get("att_pct").as_f64(), Some(pct));
            assert_eq!(s.get("att_closed").get("2025-11-12").as_str(), Some("2026-02-02"));
        }
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn attendance_excel_matches_template_even_with_custom_labels() {
        let (dir, core) = fixture("att-fills");
        let p = Json::obj().with("group", "Тест").with("parts", vec!["attendance".to_owned()])
            .with("att_labels", Json::obj().with("у", "Уваж").with("+-", "Опоздал"));
        let name = "Тестов Марк";
        {
            let mut j = core.journal.lock().unwrap();
            j.rosters.insert("Тест".into(), vec![name.into()]);
            for (day, mark) in [("2025-11-01", "+"), ("2025-11-02", "у"), ("2025-11-03", "+-"),
                                ("2025-11-04", "н"), ("2025-11-05", ""), ("2999-11-06", "")] {
                j.set_lesson("Тест", "", crate::engine::journal::Lesson { date: day.into(), ..Default::default() });
                if !mark.is_empty() { j.set_mark("Тест", name, day, mark); }
            }
        }
        let path = dir.join("attendance.xlsx").to_string_lossy().to_string();
        let req = p.clone().with("path", &path).with("format", "xlsx");
        let preview = handle(&core, "journal_preview", &req).unwrap();
        let table = preview.get("pages").idx(0).get("blocks").idx(0);
        assert_eq!(table.get("period").as_str(), Some("")); // занятия разных лет
        assert_eq!(table.get("rows").idx(0).idx(4).as_str(), Some("Опоздал"));
        handle(&core, "journal_export", &req.with("snapshot", preview.get("snapshot").clone())).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let zip = ZipArchive::open(&bytes).unwrap();
        let xml = zip.read_string("xl/worksheets/sheet1.xml").unwrap();
        let styles = zip.read_string("xl/styles.xml").unwrap();
        for (i, (col, style, color)) in [
            ("C", 4, "C6EFCE"), ("D", 5, "DDEBF7"), ("E", 6, "FFEB9C"),
            ("F", 7, "F8CBAD"), ("G", 11, ""), ("H", 12, "808080"),
        ].iter().enumerate() {
            assert_eq!(table.get("fills").idx(0).idx(i + 2).as_str(), Some(*color));
            let cell = if table.get("rows").idx(0).idx(i + 2).str_or("").is_empty() {
                format!("<c r=\"{col}2\" s=\"{style}\"/>")
            } else {
                format!("<c r=\"{col}2\" t=\"inlineStr\" s=\"{style}\">")
            };
            assert!(xml.contains(&cell));
            if !color.is_empty() { assert!(styles.contains(&format!("rgb=\"FF{color}\""))); }
        }
        let term = p.with("f_semester", "1 семестр 2025/26").with("path", &path);
        handle(&core, "journal_export", &term).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let xml = ZipArchive::open(&bytes).unwrap().read_string("xl/worksheets/sheet1.xml").unwrap();
        assert!(xml.contains("ySplit=\"2\" topLeftCell=\"C3\""));
        assert!(xml.contains("<c r=\"A1\" t=\"inlineStr\" s=\"10\"><is><t xml:space=\"preserve\">1 семестр 2025/2026</t>"));
        assert!(xml.contains("<c r=\"C3\" t=\"inlineStr\" s=\"4\">"));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn attendance_notes_only_describe_labels_that_are_used() {
        let (dir, core) = fixture("att-notes");
        let p = Json::obj().with("group", "Тест")
            .with("parts", vec!["attendance".to_owned()])
            .with("att_labels", Json::obj().with("у", "Уваж").with("н", "Нет").with("+-", "Опоздал"));
        let date = "2025-11-11";
        let name = "Тестов Марк";
        {
            let mut j = core.journal.lock().unwrap();
            j.rosters.insert("Тест".into(), vec![name.into()]);
            for day in [date, "2999-11-12"] {
                j.set_lesson("Тест", "", crate::engine::journal::Lesson { date: day.into(), ..Default::default() });
            }
        }
        let notes = |req: &Json| handle(&core,"journal_preview",req).unwrap()
            .get("pages").idx(0).get("blocks").idx(0).get("notes").clone();
        assert!(notes(&p).as_arr().is_empty(), "Никаких пояснений к пустым ячейкам");
        core.journal.lock().unwrap().set_mark("Тест",name,date,"+");
        let sample = notes(&p);
        assert!(sample.to_string().contains("«+» — был"));
        assert!(!sample.to_string().contains("Занятий:"));
        for absent in ["Уваж", "Нет", "Опоздал", "отр."] { assert!(!sample.to_string().contains(absent)); }
        core.journal.lock().unwrap().set_mark("Тест",name,date,"у");
        for (mode, desc) in [("present", "считается присутствием"),("skip","занятие не учитывается"),("missed","считается пропуском")] {
            core.settings.lock().unwrap().set("journal_opts", Json::obj().with("att_excused", mode));
            let x = notes(&p).to_string();
            assert!(x.contains("«Уваж» — по уважительной причине") && x.contains(desc));
            assert!(!x.contains("«Нет»") && !x.contains("«+»"));
            let doc = handle(&core,"journal_preview",&p.clone().with("format","docx")).unwrap();
            assert!(doc.to_string().contains(desc));
        }
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn debtor_export_distinguishes_a_submitted_two_from_a_missing_submission() {
        use crate::engine::journal::Topic;
        let (dir, core) = fixture("debtor-report");
        let (group, student, sub, sem) = ("Группа A", "Студент A", "Предмет", "1 семестр");
        handle(&core, "set_settings", &Json::obj().with("settings",Json::obj().with("journal_opts",
            Json::obj().with("tests_min2", true).with("viol_debt", "all")
                .with("text_rules", vec![Json::obj().with("text","переделать").with("as","debt")])))).unwrap();
        {
            let mut j = core.journal.lock().unwrap();
            j.rosters.insert(group.into(), vec![student.into()]);
            for (name, kind, grade) in [
                ("Сдано", "work", Some(2.)), ("Возврат", "work", Some(0.)),
                ("Пусто", "work", None), ("Подстановка", "work", None),
                ("Ноль тест", "test", Some(0.)), ("Нарушение", "work", Some(2.)),
                ("Правило", "work", Some(2.)), ("Дробная", "work", Some(2.25)),
                ("Необязательное", "work", None), ("Потом", "work", None),
                ("Чужой семестр", "work", Some(0.)), ("Вне предмета", "work", Some(0.)),
            ] {
                j.set_topic(group,name,Topic {kind:kind.into(), short:name.into(),
                    semester: if name == "Чужой семестр" {"2 семестр"} else {sem}.into(),
                    subject: if name == "Вне предмета" {"Другое"} else {sub}.into(),
                    deadline: if name == "Потом" {""} else {"2000-02-01T10:00"}.into(),
                    no_debt: name == "Необязательное", ..Default::default()});
                if let Some(value) = grade {
                    j.upsert(Entry {group:group.into(), student:student.into(), code:name.into(), grade:Some(value),
                        violation: if name == "Нарушение" {"ai"} else {""}.into(),
                        comment: if name == "Правило" {"переделать"} else {""}.into(), ..Default::default()});
                }
            }
            assert_eq!(j.fill_missing(group, &["Подстановка".into()], 2., 1), 1);
            j.save().unwrap();
        }
        let params = Json::obj().with("group",group).with("f_subject",sub).with("f_semester",sem);
        for skip in [false, true] {
            let p = params.clone().with("exclude_submitted_twos",skip);
            let preview = handle(&core,"journal_debtors",&p.clone().with("preview",true)).unwrap();
            assert_eq!(preview.get("students").i64_or(-1),1);
            let row = preview.get("rows").idx(0);
            let debts = row.idx(3).as_str().unwrap();
            let low = row.idx(4).as_str().unwrap();
            for name in ["Возврат", "Подстановка", "Пусто", "Нарушение (ИИ)", "Правило («переделать»)"] {
                assert!(debts.contains(name),"{debts}");
            }
            assert_eq!(low.contains("Сдано («2»)"), !skip);
            assert!(low.contains("Ноль тест («0»)") && low.contains("Дробная («2,25»)"));
            assert_eq!(row.idx(5).as_str(),Some(if skip {"7"} else {"8"}));
            for name in ["Потом", "Необязательное", "Чужой семестр", "Вне предмета"] {
                assert!(!row.to_string().contains(name));
            }
            let display_twos = handle(&core,"journal_debtors",&p.clone().with("preview",true).with("missing_two",true)).unwrap();
            assert_eq!(display_twos.to_string(),preview.to_string());
            for (ext, entry) in [("docx","word/document.xml"),("xlsx","xl/worksheets/sheet1.xml")] {
                let path = dir.join(format!("debt-{skip}.{ext}"));
                let result = handle(&core,"journal_debtors",&p.clone().with("path",path.to_string_lossy().to_string())).unwrap();
                assert_eq!(result.get("students").as_f64(),Some(1.));
                let bytes = std::fs::read(path).unwrap();
                let xml = ZipArchive::open(&bytes).unwrap().read_string(entry).unwrap();
                assert!(xml.contains(debts) && xml.contains(low));
                assert_eq!(xml.contains("Сдано («2»)"),!skip);
            }
        }
        // После реальной сдачи с ручной оценкой 2 источник «не сдано» больше не действует.
        handle(&core,"journal_set",&params.clone().with("student",student).with("code","Подстановка").with("grade",2)).unwrap();
        let cleared = handle(&core,"journal_debtors",&params.with("exclude_submitted_twos",true).with("preview",true)).unwrap();
        assert!(!cleared.get("rows").to_string().contains("Подстановка"));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reports_export_blank_returns_and_numeric_test_grades_without_formulas() {
        use crate::engine::{jimport, journal::Journal};
        let (dir, core) = fixture("raw-grades");
        let p = Json::obj().with("group","Тест").with("student","Тестов Лев");
        let set = |code: &str, grade: f64| {
            handle(&core,"journal_set",&p.clone().with("code",code).with("grade",grade)).unwrap();
        };
        let topic = |code: &str, kind: &str, optional: bool| {
            handle(&core,"journal_topic",&p.clone().with("code",code).with("topic",
                Json::obj().with("kind",kind).with("no_debt",optional))).unwrap();
        };
        for (code,kind,grade) in [("ПР1","work",0.),("ПР2","work",4.),("Срез","test",1.2),
            ("Тест А","test",0.1),("Тест Б","test",1.9),("Итоговый тест","exam",1.2)] {
            topic(code,kind,false);
            set(code,grade);
        }
        let loaded = Journal::load(&dir);
        for (code, value) in [("ПР1",0.),("Срез",1.2),("Итоговый тест",1.2)] {
            let entry = loaded.entries.iter().find(|e| e.code == code).unwrap();
            assert_eq!(entry.grade, Some(value));
            assert_eq!(loaded.moodle_grade(entry), (code != "ПР1").then_some(value));
        }
        let student = |twos| handle(&core,"journal",&p.clone().with("missing_two",twos)).unwrap()
            .get("groups").idx(0).get("students").idx(0).clone();
        for twos in [false,true] {
            let row = student(twos);
            let work = row.get("cells").get("ПР1");
            assert!(work.get("returned").bool_or(false) && work.get("grade").is_null());
            assert!(!work.get("missing_two").bool_or(true));
            for code in ["Срез","Тест А","Тест Б","Итоговый тест"] {
                assert_eq!(row.get("cells").get(code).get("grade").as_f64(),Some(2.));
            }
            assert_eq!(row.get("missing").i64_or(-1),1);
            assert_eq!(row.get("avg_works").as_f64(),Some(4.));
            assert_eq!(row.get("avg_tests").as_f64(),Some(2.));
            assert_eq!(row.get("avg_exam").as_f64(),Some(2.));
            assert_eq!(row.get("avg").as_f64(),Some(2.5));
            assert_eq!(row.get("semester_result").get("count").i64_or(-1),4);
        }
        for format in ["xlsx","docx"] {
            let path = dir.join(format!("grades.{format}"));
            let options = p.clone().with("format",format).with("path",path.to_string_lossy().to_string())
                .with("parts",vec!["grades".to_string(),"twos".into()]);
            let preview = handle(&core,"journal_preview",&options).unwrap();
            let pages = preview.get("pages");
            let tables = if format == "xlsx" { pages.idx(0).get("blocks") } else { pages };
            let table = tables.idx(0);
            let column = |head| table.get("heads").as_arr().iter().position(|v| v.as_str() == Some(head)).unwrap();
            let row = table.get("rows").idx(0);
            assert_eq!(row.idx(column("ПР1")).as_str(),Some(""));
            assert_eq!(row.idx(column("Срез")).as_str(),Some("2"));
            if format == "xlsx" { assert_eq!(row.idx(column("Сдано, %")).as_str(),Some("80")); }
            handle(&core,"journal_export",&options.with("snapshot",preview.get("snapshot").clone())).unwrap();
            let bytes = std::fs::read(path).unwrap();
            let zip = ZipArchive::open(&bytes).unwrap();
            if format == "docx" {
                assert!(!zip.read_string("word/document.xml").unwrap().contains(">—</w:t>"));
                continue;
            }
            assert!(zip.read_string("xl/worksheets/sheet2.xml").is_none());
            let xml = zip.read_string("xl/worksheets/sheet1.xml").unwrap();
            assert!(!xml.contains("pv."));
            let row_num = 2 + usize::from(!table.get("period").str_or("").is_empty());
            let cell = |head| {
                let address = format!("<c r=\"{}{row_num}\" ", report::col(column(head)));
                xml.split_once(&address).expect("missing cell").1
            };
            let blank = cell("ПР1");
            assert!(blank[..blank.find('>').unwrap()].ends_with('/'));
            for head in ["Срез", "Тест А", "Тест Б", "Итоговый тест"] {
                let value = cell(head).split_once("</c>").unwrap().0;
                assert!(value.ends_with("<v>2</v>") && !value.contains("<f>") && !value.contains(" t="));
            }
            let mut j = Journal::default();
            jimport::run(&mut j,&bytes,&jimport::Opts {
                group: "Приём".into(), add_students: true, grades: true, ..Default::default()
            },true,2026,1).unwrap();
            assert!(!j.entries.iter().any(|e| e.code == "ПР1"));
            for code in ["Срез", "Тест А", "Тест Б", "Итоговый тест"] {
                assert_eq!(j.entries.iter().find(|e| e.code == code).unwrap().grade, Some(2.));
            }
        }
        for (code,kind,term) in [("ПР1","work","I"),("Срез","test","II")] {
            handle(&core,"journal_topic",&p.clone().with("code",code)
                .with("topic",Json::obj().with("kind",kind).with("semester",term))).unwrap();
        }
        let joined = handle(&core,"journal_preview",&p.clone().with("sem_mode","joined")
            .with("semesters",vec!["I".to_string(),"II".to_string()])).unwrap();
        let table = joined.get("pages").idx(0).get("blocks").idx(0);
        for (head,value) in [("I: ПР1",""),("II: Срез","2")] {
            let col = table.get("heads").as_arr().iter().position(|v| v.as_str()==Some(head)).unwrap();
            assert!(table.get("formulas").get(&format!("0:{col}")).is_null());
            assert_eq!(table.get("rows").idx(0).idx(col).as_str(), Some(value));
        }
        topic("ПР1","work",true);
        assert_eq!(student(false).get("missing").i64_or(-1),0);
        topic("Счётчик","custom",false);
        set("Счётчик",0.);
        set("Тест А",0.);
        for code in ["Счётчик","Тест А"] {
            assert_eq!(student(false).get("cells").get(code).get("grade").as_f64(),Some(0.));
        }
        set("ПР1",3.);
        assert_eq!(student(true).get("avg_works").as_f64(),Some(3.5));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exports_only_measured_competencies_and_keeps_real_zero() {
        let (dir, core) = fixture("only-measured");
        let p = Json::obj().with("group","Тест").with("competencies",true).with("layout","one").with("cols",Json::obj().with("num",false));
        let req = p.clone().with("student","Тестов Лев").with("code","ПР1").with("grade",4);
        handle(&core,"journal_set",&req).unwrap();
        core.journal.lock().unwrap().entries[0].learning = Json::obj().with("linked", vec!["ПК-7".to_owned()]);
        for format in ["xlsx","docx"] {
            let view = handle(&core,"journal_preview",&p.clone().with("format",format)).unwrap().to_string();
            assert!(!view.contains("Компетенции") && !view.contains("ПК-7"));
        }
        core.journal.lock().unwrap().entries[0].learning.set("scores", vec![
            Json::obj().with("code","ПК-2").with("criterion","Расчёт").with("points",0).with("max",5),
            Json::obj().with("code","ПК-3").with("points",1).with("max",2),
        ]);
        for format in ["xlsx","docx"] {
            let req = p.clone().with("format",format);
            let view = handle(&core,"journal_preview",&req).unwrap();
            let x = view.to_string();
            assert!(x.contains("Компетенции") && x.contains("ПК-2") && x.contains("ПК-3") && x.contains("архив: 50"));
            assert!(!x.contains("ПК-7"));
            let altitude = if format == "xlsx" { view.get("pages").idx(0).get("blocks").idx(1) } else { view.get("pages").idx(1) };
            assert_eq!(altitude.get("rows").idx(0).idx(1).as_str(), Some("0"));
        }
        let options = p.clone()
            .with("path", dir.join("no-numbers.xlsx").to_string_lossy().to_string())
            .with("marks", Json::obj().with("violation", false).with("ai_text", false).with("copy_text", false));
        handle(&core,"journal_export",&options).unwrap();
        let data = std::fs::read(dir.join("no-numbers.xlsx")).unwrap();
        let mut imported = crate::engine::journal::Journal::default();
        crate::engine::jimport::run(&mut imported, &data, &crate::engine::jimport::Opts {
            group: "Выгрузка".into(), add_students: true, grades: true, ..Default::default()
        }, true, 2026, 0).unwrap();
        assert_eq!(imported.rosters["Выгрузка"], vec!["Тестов Лев"]);
        assert_eq!(imported.entries.len(), 1);
        assert_eq!(imported.entries[0].grade, Some(4.));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn editing_topics_and_lessons_does_not_overwrite_hidden_semesters() {
        let (dir, core) = fixture("topics");
        let p = Json::obj().with("group", "Тест");
        let date = "2025-11-11";
        for (code, term, grade) in [("ПР1", "I", 5), ("ПР2", "II", 4)] {
            let topic = Json::obj()
                .with("kind", "work")
                .with("semester", term)
                .with("issued", date);
            handle(
                &core,
                "journal_topic",
                &p.clone().with("code", code).with("topic", topic),
            )
            .unwrap();
            handle(
                &core,
                "journal_set",
                &p.clone()
                    .with("code", code)
                    .with("student", "Примеров Ян")
                    .with("grade", grade),
            )
            .unwrap();
        }
        let edit = p
            .clone()
            .with("date", date)
            .with("issue_scope", vec!["ПР1".to_string()])
            .with("issue", Json::arr());
        handle(&core, "journal_lesson", &edit).unwrap();
        let rename = p
            .clone()
            .with("code", "ПР1")
            .with("action", "rename")
            .with("to", "ПР2");
        assert!(handle(&core, "journal_topic", &rename).is_err());
        assert!(handle(
            &core,
            "journal_topic",
            &p.clone().with("code", "ПР2").with("create_only", true)
        )
        .is_err());
        {
            let journal = core.journal.lock().unwrap();
            assert_eq!(journal.entries.len(), 2);
            assert!(journal.topic("Тест", "ПР1").issued.is_empty());
            assert_eq!(journal.topic("Тест", "ПР2").issued, date);
        }
        let merged = handle(&core, "journal_topic", &rename.with("merge_existing", true)).unwrap();
        let g = merged.get("groups").idx(0);
        assert_eq!(g.get("topics").as_arr().len(), 1);
        assert_eq!(g.get("topics").idx(0).get("semester").as_str(), Some("II"));
        assert_eq!(g.get("students").idx(0).get("avg").as_f64(), Some(4.));
        handle(&core, "undo", &Json::obj()).unwrap();
        assert_eq!(core.journal.lock().unwrap().entries.len(), 2);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn actual_files_match_preview_and_refuse_stale_grades() {
        let (dir, core) = fixture("export");
        let p = Json::obj()
            .with("group", "Тест")
            .with(
                "parts",
                vec!["grades".to_string(), "attendance".to_string()],
            )
            .with("layout", "one")
            .with("competencies", true);
        {
            let mut j = core.journal.lock().unwrap();
            j.rosters.insert("Тест".into(), vec!["Альфа Бета".into()]);
            j.set_lesson(
                "Тест",
                "",
                crate::engine::journal::Lesson {
                    date: "2026-01-15".into(),
                    ..Default::default()
                },
            );
            for (code, g) in [("ПР1", 4.), ("ПР2", 5.)] {
                j.entries.push(Entry {
                    group: "Тест".into(),
                    code: code.into(),
                    student: "Альфа Бета".into(),
                    grade: Some(g),
                    learning: Json::obj().with(
                        "scores",
                        vec![Json::obj()
                            .with("code", "ОПК-6")
                            .with("points", 3)
                            .with("max", 4)],
                    ),
                    ..Default::default()
                });
            }
        }
        for fmt in ["docx", "xlsx"] {
            let path = dir.join(format!("export.{fmt}"));
            let req = p
                .clone()
                .with("format", fmt)
                .with("path", path.to_string_lossy().to_string());
            let view = handle(&core, "journal_preview", &req).unwrap();
            assert!(!path.exists());
            let layout = view.get("pages").to_string();
            for label in ["Посещаемость", "ОПК-6", "75", "4,50", "Сдано, %"] {
                assert!(layout.contains(label), "{label}: {layout}");
            }
            let saved = req.clone().with("snapshot", view.get("snapshot").clone());
            handle(&core, "journal_export", &saved).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let zip = ZipArchive::open(&bytes).unwrap();
            let xml = zip
                .read_string(if fmt == "docx" {
                    "word/document.xml"
                } else {
                    "xl/worksheets/sheet1.xml"
                })
                .unwrap();
            for label in ["Посещаемость", "ОПК-6", "75", "Сдано, %"] {
                assert!(xml.contains(label));
            }
            if fmt == "xlsx" {
                assert!(xml.contains("<f>ROUND(AVERAGE(C2,D2),2)</f><v>4.5</v>"));
                assert!(xml.contains("COUNT(C2,D2)*100/2"));
                assert!(zip
                    .read_string("xl/styles.xml")
                    .unwrap()
                    .contains("FFC6EFCE"));
            } else {
                assert!(
                    xml.contains("Преподаватель  __")
                        && xml.contains("Успеваемость")
                        && xml.contains("C6EFCE")
                );
            }
            core.journal.lock().unwrap().entries[0].grade = Some(3.);
            assert!(handle(&core, "journal_export", &saved)
                .unwrap_err()
                .contains("изменился"));
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            core.journal.lock().unwrap().entries[0].grade = Some(4.);
            let short = req
                .with("round_average", true)
                .with("competencies", false)
                .with("parts", vec!["grades".to_string()]);
            let layout = handle(&core, "journal_preview", &short)
                .unwrap()
                .get("pages")
                .to_string();
            assert!(
                !layout.contains("ОПК-6")
                    && !layout.contains("Посещаемость")
                    && !layout.contains("4,50")
            );
        }
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
