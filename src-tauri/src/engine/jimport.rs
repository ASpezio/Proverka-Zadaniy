//! Журнал из Excel: оценки и посещаемость из готовой таблицы (своей выгрузки или журнала
//! преподавателя) — в журнал группы. Блоки на листе ищутся по шапке «Студент» / «ФИО»:
//! первый блок оценок — оценки, блок под строкой «…несданные работы — это 2» пропускается,
//! блок с датами в шапке — посещаемость.

use super::journal::{att_norm, auto_kind, Entry, Journal};
use super::json::Json;

#[derive(Debug, Default, Clone)]
pub struct Block {
    /// grades | attendance
    pub kind: String,
    pub sheet: String,
    pub title: String,
    pub heads: Vec<String>,
    pub name_col: usize,
    pub group_col: Option<usize>,
    pub rows: Vec<Vec<String>>,
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace('ё', "е").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_name_head(h: &str) -> bool {
    let h = norm(h);
    h == "студент" || h == "фио" || h == "ф.и.о." || h == "ф. и. о." || h == "ученик" || h.starts_with("фамилия") || h == "студенты" || h == "обучающийся"
}

/// Столбцы, которые считает журнал — их не загружаем.
pub fn is_computed_head(h: &str) -> bool {
    let h = norm(h);
    h.is_empty()
        || h == "№"
        || h == "n"
        || h == "группа"
        || h.starts_with("средний")
        || h.starts_with("среднее")
        || h.starts_with("долг")
        || h.starts_with("нарушени")
        || h == "ии"
        || h == "списано"
        || h.starts_with("в сумме")
        || h.starts_with("посещ")
        || h.starts_with("пропущ")
        || h.starts_with("оценок")
        || h == "итог"
        || h.starts_with("итог ")
        || h.starts_with("итог(")
        || h.starts_with("итоговая оценка")
        || h.starts_with("медиана")
        || h.starts_with("сдано")
}

/// Дата занятия из шапки: «23.10», «27.11 (Д)», «23.10.2026» → (дата, пометка).
pub fn head_date(h: &str, start_year: i64) -> Option<(String, String)> {
    let h = h.trim();
    let (d, note) = match h.find('(') {
        Some(i) => (h[..i].trim(), h[i + 1..].trim_end_matches(')').trim().to_string()),
        None => (h, String::new()),
    };
    if !d.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) || d.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    super::schedule::parse_date(d, start_year).map(|x| (x, note))
}

/// Блоки всех листов книги.
pub fn blocks(bytes: &[u8], start_year: i64) -> Vec<Block> {
    let mut out = Vec::new();
    for (sheet, rows) in super::schedule::xlsx_all(bytes) {
        let mut i = 0;
        let mut last_text = String::new();
        while i < rows.len() {
            let r = &rows[i];
            let filled: Vec<&String> = r.iter().filter(|c| !c.trim().is_empty()).collect();
            let name_col = r.iter().take(4).position(|c| is_name_head(c));
            let Some(nc) = name_col else {
                if filled.len() == 1 {
                    last_text = filled[0].clone();
                } else if !filled.is_empty() {
                    last_text.clear();
                }
                i += 1;
                continue;
            };
            let heads = r.clone();
            let group_col = heads.iter().position(|h| norm(h) == "группа");
            let dates = heads.iter().skip(nc + 1).filter(|h| head_date(h, start_year).is_some()).count();
            let mut body = Vec::new();
            let mut k = i + 1;
            while k < rows.len() {
                let x = &rows[k];
                let nonempty = x.iter().filter(|c| !c.trim().is_empty()).count();
                if nonempty == 0 || x.iter().take(4).any(|c| is_name_head(c)) || (nonempty == 1 && x.get(nc).map(|c| c.trim().is_empty()).unwrap_or(true)) {
                    break;
                }
                body.push(x.clone());
                k += 1;
            }
            out.push(Block { kind: if dates > 0 { "attendance".into() } else { "grades".into() }, sheet: sheet.clone(), title: last_text.clone(), heads, name_col: nc, group_col, rows: body });
            last_text.clear();
            i = k;
        }
    }
    out
}

/// Оценка из ячейки: «4», «4,5», «2*», «2•» → число; пусто и текст — None.
pub fn cell_grade(s: &str) -> Option<f64> {
    let t: String = s.trim().trim_end_matches(['*', '•', ' ']).replace(',', ".");
    t.parse::<f64>().ok().filter(|x| x.is_finite() && (0.0..=100.0).contains(x))
}

fn looks_like_student(name: &str) -> bool {
    let n = name.trim();
    let low = norm(n);
    // пояснения под таблицей («• — „2“ за ИИ…», «В ячейках +- …») — не студенты
    !n.is_empty() && n.chars().count() <= 80 && n.split_whitespace().count() <= 5 && !n.chars().any(|c| c.is_ascii_digit() || "+«»;:=•*()".contains(c)) && n.chars().any(|c| c.is_alphabetic()) && !low.starts_with("было") && !low.starts_with("итого") && !low.starts_with("всего") && !low.starts_with("средн")
}

/// Найти студента в списке группы: совпадение без учёта регистра и «ё», или по фамилии и имени.
fn match_student(roster: &[String], name: &str) -> Option<String> {
    let n = norm(name);
    if let Some(x) = roster.iter().find(|r| norm(r) == n) {
        return Some(x.clone());
    }
    let two: Vec<&str> = n.split(' ').take(2).collect();
    if two.len() == 2 {
        let hits: Vec<&String> = roster.iter().filter(|r| { let rr = norm(r); let p: Vec<&str> = rr.split(' ').take(2).collect(); p == two }).collect();
        if hits.len() == 1 {
            return Some(hits[0].clone());
        }
    }
    None
}

#[derive(Default, Debug)]
pub struct Opts {
    pub group: String,
    pub add_students: bool,
    pub overwrite: bool,
    pub grades: bool,
    pub attendance: bool,
}

/// Разобрать (и при `apply` — записать) книгу. Возвращает сводку по группам.
pub fn run(j: &mut Journal, bytes: &[u8], o: &Opts, apply: bool, start_year: i64, now: u64) -> Result<Json, String> {
    let bl = blocks(bytes, start_year);
    if bl.is_empty() {
        return Err("В файле не нашлось таблицы со столбцом «Студент» или «ФИО».".into());
    }
    // первый блок оценок на листе — настоящие оценки; блок «…несданные — это 2» пропускаем
    let mut used_sheets: Vec<String> = Vec::new();
    let mut per: std::collections::BTreeMap<String, Json> = std::collections::BTreeMap::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let stat = |per: &mut std::collections::BTreeMap<String, Json>, g: &str, k: &str, n: i64| {
        let e = per.entry(g.to_string()).or_insert_with(Json::obj);
        let v = e.get(k).i64_or(0) + n;
        e.set(k, v);
    };
    for b in &bl {
        let tl = norm(&b.title);
        if b.kind == "grades" {
            if !o.grades || tl.contains("несданн") || tl.contains("не сданн") || used_sheets.contains(&b.sheet) {
                skipped.push(format!("{}: {}", b.sheet, if b.title.is_empty() { "повтор оценок" } else { &b.title }));
                continue;
            }
            used_sheets.push(b.sheet.clone());
        } else if !o.attendance {
            continue;
        }
        let mut new_topics: Vec<(String, String)> = Vec::new();
        // столбцы не с оценками: числа больше 5 (проценты, суммы) или расчётные столбцы журнала
        let calc_names: Vec<String> = j.calcs.values().flatten().map(|c| norm(&c.name)).collect();
        let bad_cols: Vec<usize> = (0..b.heads.len())
            .filter(|&c| calc_names.contains(&norm(&b.heads[c])) || b.rows.iter().any(|r| r.get(c).and_then(|x| cell_grade(x)).map(|v| v > 5.0).unwrap_or(false)))
            .collect();
        for c in &bad_cols {
            if b.kind == "grades" && !is_computed_head(&b.heads[*c]) {
                let note = format!("столбец «{}» — не оценки 2–5 (расчётный или проценты)", b.heads[*c]);
                if !skipped.contains(&note) {
                    skipped.push(note);
                }
            }
        }
        for r in &b.rows {
            let name = r.get(b.name_col).cloned().unwrap_or_default();
            if !looks_like_student(&name) {
                continue;
            }
            let g = b.group_col.and_then(|c| r.get(c)).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| o.group.clone());
            if g.is_empty() {
                return Err("Выберите группу журнала".into());
            }
            let roster = j.rosters.get(&g).cloned().unwrap_or_default();
            let student = match match_student(&roster, &name) {
                Some(s) => s,
                None if o.add_students || roster.is_empty() => {
                    let s = name.split_whitespace().collect::<Vec<_>>().join(" ");
                    if apply {
                        j.ensure_group(&g);
                        let l = j.rosters.entry(g.clone()).or_default();
                        if !l.contains(&s) {
                            l.push(s.clone());
                        }
                    }
                    stat(&mut per, &g, "students_new", 1);
                    s
                }
                None => {
                    if !unknown.contains(&name) {
                        unknown.push(name.clone());
                    }
                    continue;
                }
            };
            stat(&mut per, &g, "students", 1);
            if b.kind == "grades" {
                for (c, h) in b.heads.iter().enumerate() {
                    if c == b.name_col || Some(c) == b.group_col || is_computed_head(h) || c >= r.len() || bad_cols.contains(&c) {
                        continue;
                    }
                    let code = h.split_whitespace().collect::<Vec<_>>().join(" ");
                    // расчётные столбцы журнала этой группы не загружаем
                    if j.calcs.get(&g).map(|l| l.iter().any(|x| norm(&x.name) == norm(&code))).unwrap_or(false) {
                        continue;
                    }
                    let Some(v) = cell_grade(&r[c]) else { continue };
                    let exists = j.codes_of(&g).contains(&code);
                    if !exists && !new_topics.iter().any(|(x, _)| x == &code) {
                        new_topics.push((code.clone(), auto_kind(&code, "").to_string()));
                        stat(&mut per, &g, "topics_new", 1);
                    }
                    let old = j.entries.iter().find(|e| e.group == g && e.student == student && e.code == code).cloned();
                    match &old {
                        Some(e) if e.grade.map(|x| (x - v).abs() < 1e-9).unwrap_or(false) => {
                            stat(&mut per, &g, "same", 1);
                            continue;
                        }
                        Some(e) if e.grade.is_some() && !o.overwrite => {
                            stat(&mut per, &g, "kept", 1);
                            continue;
                        }
                        Some(_) => stat(&mut per, &g, "changed", 1),
                        None => stat(&mut per, &g, "grades_new", 1),
                    }
                    if apply {
                        j.ensure_group(&g);
                        if !exists {
                            j.touch_topic(&g, &code, auto_kind(&code, ""), "", "");
                        }
                        let mut e = old.unwrap_or(Entry { group: g.clone(), student: student.clone(), code: code.clone(), date: now, ..Default::default() });
                        e.grade = Some(v);
                        if e.date == 0 {
                            e.date = now;
                        }
                        j.upsert(e);
                    }
                }
            } else {
                for (c, h) in b.heads.iter().enumerate() {
                    if c <= b.name_col {
                        continue;
                    }
                    let Some((date, note)) = head_date(h, start_year) else { continue };
                    let m = att_norm(r.get(c).map(|x| x.as_str()).unwrap_or(""));
                    if apply {
                        j.add_lessons(&g, &[(date.clone(), note.clone())]);
                    }
                    if m.is_empty() {
                        continue;
                    }
                    if j.mark(&g, &student, &date) != m {
                        stat(&mut per, &g, "marks", 1);
                        if apply {
                            j.set_mark(&g, &student, &date, &m);
                        }
                    }
                }
                let n = b.heads.iter().skip(b.name_col + 1).filter(|h| head_date(h, start_year).is_some()).count() as i64;
                let e = per.entry(o.group.clone()).or_insert_with(Json::obj);
                e.set("lessons", n);
            }
        }
    }
    let groups = Json::Arr(per.iter().map(|(g, v)| v.clone().with("group", g.as_str())).collect());
    Ok(Json::obj().with("groups", groups).with("unknown", unknown).with("skipped", skipped).with("blocks", bl.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads() {
        assert!(is_computed_head("Средний по работам и тестам"));
        assert!(is_computed_head("Итог (тесты+задания+итоговый тест)"));
        assert!(!is_computed_head("Итоговый тест"));
        assert!(!is_computed_head("ПР4.1"));
        assert_eq!(head_date("27.11 (Д)", 2026), Some(("2026-11-27".into(), "Д".into())));
        assert_eq!(head_date("15.01", 2026).map(|x| x.0), Some("2027-01-15".into()));
        assert_eq!(head_date("ПР1", 2026), None);
        assert_eq!(cell_grade("2•"), Some(2.0));
        assert_eq!(cell_grade("4,5*"), Some(4.5));
        assert_eq!(cell_grade("+"), None);
    }

    #[test]
    fn roundtrip_blocks() {
        use super::super::report::{xlsx_pages, XBlock, XPage};
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let book = xlsx_pages(&[XPage {
            name: "Журнал".into(),
            widths: vec![5, 30],
            frozen: 2,
            blocks: vec![
                XBlock { title: "Журнал группы Т-1".into(), heads: s(&["№", "Студент", "ПР1", "ПР4.1", "Тест 1", "Средний", "Долги", "Итоговый тест", "Итог"]), rows: vec![s(&["1", "Грушин Олег", "5", "4,5", "3", "4,17", "0", "4", "4,1"]), s(&["2", "Сливкина Ада", "", "2•", "4", "3", "1", "", ""])], fills: vec![] },
                XBlock { title: "С учётом того, что несданные работы — это «2»".into(), heads: s(&["№", "Студент", "ПР1"]), rows: vec![s(&["1", "Грушин Олег", "5"]), s(&["2", "Сливкина Ада", "2"])], fills: vec![] },
                XBlock { title: "Посещаемость".into(), heads: s(&["№", "ФИО", "23.10", "27.11 (Д)", "Посещено"]), rows: vec![s(&["1", "Грушин Олег", "+", "+-", "2"]), s(&["2", "Сливкина Ада", "", "н", "0"]), s(&["", "Было на занятии", "1", "1", ""])], fills: vec![] },
            ],
        }]);
        let dir = std::env::temp_dir().join(format!("pv_jimp_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut j = Journal::load(&dir);
        j.ensure_group("Т-1");
        j.rosters.insert("Т-1".into(), vec!["Грушин Олег".into(), "Сливкина Ада".into()]);
        let o = Opts { group: "Т-1".into(), add_students: false, overwrite: true, grades: true, attendance: true };
        let dry = run(&mut j, &book, &o, false, 2026, 1).unwrap();
        let g = &dry.get("groups").as_arr()[0];
        assert_eq!(g.get("grades_new").i64_or(0), 6, "{}", dry.to_string());
        assert_eq!(g.get("topics_new").i64_or(0), 4);
        assert!(j.entries.is_empty());
        run(&mut j, &book, &o, true, 2026, 1).unwrap();
        assert_eq!(j.entries.iter().filter(|e| e.student == "Сливкина Ада" && e.code == "ПР4.1").next().and_then(|e| e.grade), Some(2.0));
        // «2» за несданные из второго блока не попали
        assert!(!j.entries.iter().any(|e| e.student == "Сливкина Ада" && e.code == "ПР1"));
        assert_eq!(j.kind_of("Т-1", "Итоговый тест"), "exam");
        assert!(!j.codes_of("Т-1").contains(&"Итог".to_string()));
        assert_eq!(j.lessons_of("Т-1").len(), 2);
        assert_eq!(j.lessons_of("Т-1")[1].note, "Д");
        assert_eq!(j.mark("Т-1", "Грушин Олег", "2026-11-27"), "+-");
        assert_eq!(j.mark("Т-1", "Сливкина Ада", "2026-11-27"), "н");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
