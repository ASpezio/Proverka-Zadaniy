//! Условия аттестации применяются к фактам журнала, не меняя ни оценок, ни состав группы.
//! Чтение и выгрузка не фиксируют долги; контрольная точка пишется только при изменениях.
#[path = "attestation_auto_source.rs"]
mod auto_source;

use super::{
    core::Core,
    journal::{returned_work, test_grade, Journal},
    json::Json,
};
use std::{collections::HashSet, sync::Arc};

/// Empty subject is only meaningful with the selected group, never in the global directory.
pub(super) fn effective_rules(global: &Json, journal: &Journal, group: &str) -> Json {
    let mut rules=global.clone();
    if rules.is_null(){rules=Json::obj();}
    if let Some(rule)=journal.unassigned_rules.get(group){rules.set("",rule.clone());}
    rules
}

pub(super) fn validate(rule: &Json) -> Result<(), String> {
    let bad = "Проверьте параметры аттестации предмета";
    if !matches!(
        rule.get("kind").as_str(),
        Some("credit" | "graded_credit" | "exam")
    ) {
        return Err(bad.into());
    }
    let year = rule.get("academic_year").str_or("");
    let first = year
        .split('/')
        .next()
        .and_then(|n| n.parse::<u16>().ok())
        .unwrap_or_default();
    if !(1000..=9998).contains(&first) || year != format!("{first}/{}", first + 1) {
        return Err("Укажите учебный год в формате 2026/2027".into());
    }
    let terms = rule.get("semesters").as_arr();
    if !(1..=2).contains(&terms.len())
        || terms.iter().any(|t| {
            t.get("semester")
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
                || !matches!(t.get("test_code"), Json::Null | Json::Str(_))
                || !matches!(t.get("auto"), Json::Null | Json::Bool(_))
                || (!t.get("result_column").is_null()
                    && !matches!(t.get("result_column").as_str(), Some("auto" | "show" | "hide")))
        })
    {
        return Err("Выберите один или два семестра".into());
    }
    for term in terms {
        let v = term.get("auto_source");
        if !v.is_null() && !v.as_str().is_some_and(auto_source::valid_key) {
            return Err("Выберите допустимый столбец для автомата".into());
        }
    }
    if terms.len() == 2 && terms[0].get("semester") == terms[1].get("semester") {
        return Err("Для двух семестров выберите разные периоды".into());
    }
    for (field, allowed) in [
        ("score_mode", &["parts", "all", "final"][..]),
        ("course_mode", &["average", "last"]),
        ("test_requirement", &["always", "except_auto", "optional"]),
        ("cheating", &["all", "retake", "no_retake", "ignore"]),
        ("attendance_mode", &["subject", "group"]),
        ("ordinary_violation_debt", &["journal", "count", "ignore"]),
    ] {
        let x = rule.get(field);
        if !x.is_null() && x.as_str().is_none_or(|v| !allowed.contains(&v)) {
            return Err(bad.into());
        }
    }
    for field in ["require_all", "round_grade", "cumulative", "auto_final_five"] {
        if !matches!(rule.get(field), Json::Null | Json::Bool(_)) {
            return Err(bad.into());
        }
    }
    for (field, max) in [
        ("test_min", 5.),
        ("auto_average", 5.),
        ("auto_attendance", 100.),
        ("accepted_min", 5.),
        ("auto_debts", 10000.),
        ("debt_limit", 10000.),
    ] {
        let v = rule.get(field);
        if !v.is_null()
            && !matches!(v,Json::Num(n) if (0.0..=max).contains(n) && (max<10000. || n.fract()==0.))
        {
            return Err(bad.into());
        }
    }
    Ok(())
}

#[derive(Default, Clone, Copy)]
struct Marks {
    sum: f64,
    n: usize,
}
impl Marks {
    fn add(&mut self, grade: f64) {
        self.sum += grade;
        self.n += 1
    }
    fn mean(self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / self.n as f64)
    }
}
fn round(n: f64) -> f64 {
    (n * 100.0 + 1e-8).round() / 100.0
}
fn score(n: f64, rule: &Json) -> f64 {
    if rule.get("round_grade").bool_or(false) {
        super::calc::grade_of(n)
    } else {
        round(n)
    }
}
fn key<'a>(j: &'a Json, k: &str) -> &'a str {
    j.get(k).as_str().unwrap_or("")
}
// Only alias unambiguous numbered semesters within the separately checked academic year.
fn same_period(a:&str,b:&str,year:&str)->bool {
    a==b || super::journal::numbered_period(a).zip(super::journal::numbered_period(b)).is_some_and(|((i,x),(j,y))|
        i==j && (x.is_empty() || x==year) && (y.is_empty() || y==year))
}
pub(super) fn match_history(row: &Json, student: &str, subject: &str, semester: &str, year: &str) -> bool {
    key(row, "student") == student
        && key(row, "subject") == subject
        && same_period(key(row,"semester"),semester,year)
        && key(row, "academic_year") == year
}

/// Учитываем проведённые занятия, как в журнале. Для старых журналов без привязки
/// допускается однозначное совпадение по выданным темам или единственный предмет группы.
fn attendance(
    group: &Json,
    student: &Json,
    rule: &Json,
    subject: &str,
    terms: &[Json],
) -> (Option<f64>, usize, usize, usize, usize) {
    let lessons = group.get("lessons").as_arr();
    let mode = key(group, "att_excused_mode");
    let relevant = |l: &Json| {
        (subject.is_empty() && key(l,"subject").is_empty() && l.get("subjects").as_arr().is_empty())
            || rule.get("attendance_mode").as_str() == Some("group")
            || l.get("subjects")
                .as_arr()
                .iter()
                .any(|s| s.as_str() == Some(subject))
    };
    let (mut present, mut total, mut unknown, mut excused) = (0, 0, 0, 0);
    for l in lessons.iter().filter(|l| {
        !l.get("makeup").bool_or(false)
            && l.get("held").bool_or(false)
            && relevant(l)
            && terms.iter().any(|t| t.get("semester") == l.get("semester"))
    }) {
        let date = key(l, "date");
        let mark = key(student.get("att"), date);
        let makeup = key(student.get("att_closed"), date);
        let closed = !makeup.is_empty()
            && lessons
                .iter()
                .any(|x| key(x, "date") == makeup && relevant(x));
        // Если проведённую пару пока не отметили даже у всей группы, она
        // остаётся в знаменателе, но пустую ячейку не заменяем отметкой «н».
        if !closed && mark.is_empty() {
            unknown += 1;
        }
        if mark == "у" { excused += 1; }
        if !closed && mark == "у" && mode == "skip" {
            continue;
        }
        total += 1;
        if closed || matches!(mark, "+" | "+-") || (mark == "у" && mode == "present") {
            present += 1
        }
    }
    (
        (total > 0).then(|| 100.0 * present as f64 / total as f64),
        present,
        total,
        unknown,
        excused,
    )
}
fn final_code<'a>(topics: &'a [Json], subject: &str, term: &Json) -> Option<&'a str> {
    let requested = key(term, "test_code");
    let mut codes = topics.iter().filter(|t| {
        key(t, "subject") == subject
            && t.get("semester") == term.get("semester")
            && if requested.is_empty() {
                key(t, "kind") == "exam"
            } else {
                matches!(key(t, "kind"), "test" | "exam") && (key(t, "code") == requested || key(t, "code_label") == requested)
            }
    });
    let code = key(codes.next()?, "code");
    codes.next().is_none().then_some(code)
}

/// Те же темы, которые реально выбраны итоговыми в расчёте аттестации.
pub(super) fn final_codes(topics: &[Json], rules: &Json) -> HashSet<String> {
    rules
        .as_obj()
        .iter()
        .flat_map(|(subject, rule)| {
            rule.get("semesters")
                .as_arr()
                .iter()
                .filter_map(move |term| final_code(topics, subject, term).map(String::from))
        })
        .collect()
}

/// Настройка предмета переопределяет только долг за обычное нарушение,
/// без изменения самих пометок или правил исключения оценки из среднего.
pub(super) fn violation_is_debt(policy: &Json, journal_debt: bool, marked: bool) -> bool {
    match policy.as_str() {
        Some("count") => marked,
        Some("ignore") => false,
        _ => journal_debt,
    }
}

/// Старые снимки содержали только grade. Явный null или условная двойка
/// не являются попыткой сдачи и не должны превращаться в проходной балл.
fn raw_mark(cell: &Json) -> Option<f64> {
    if cell.get("missing_two").bool_or(false) {
        return None;
    }
    match cell.as_obj().iter().find(|(k, _)| k == "raw") {
        Some((_, raw)) => raw.as_f64(),
        None => cell.get("grade").as_f64(),
    }
}

struct Course<'a> {
    group: &'a Json,
    student: &'a Json,
    history: &'a [Json],
    subject: &'a str,
    rule: &'a Json,
}
impl Course<'_> {
    fn evaluate(&self, i: usize) -> Json {
        let Self {
            group,
            student,
            history,
            subject,
            rule,
        } = *self;
        let terms = rule.get("semesters").as_arr();
        let term = &terms[i];
        let semester = key(term, "semester");
        let relevant = if rule.get("cumulative").bool_or(false) {
            &terms[..=i]
        } else {
            &terms[i..=i]
        };
        let topics = group.get("topics").as_arr();
        let codes: Vec<_> = relevant
            .iter()
            .filter_map(|t| final_code(topics, subject, t))
            .collect();
        let selected = final_code(topics, subject, term);
        let code = selected.unwrap_or_else(|| key(term, "test_code"));
        let cells = student.get("cells");
        let final_cell = selected.map(|c| cells.get(c)).unwrap_or(&Json::Null);
        // Порог и пересдача зависят от набранных баллов, итог и средние — от оценки.
        let test_raw = raw_mark(final_cell);
        let test = test_raw.map(test_grade);
        let stale_test = final_cell.get("stale_grade").bool_or(false);
        let mut stale = stale_test;
        let mut works = Marks::default();
        let mut tests = Marks::default();
        let mut ordinary = Marks::default();
        let mut debts = Vec::new();
        let mut pending = Vec::new();
        let mut current_data = test.is_some();
        let accepted = rule.get("accepted_min").f64_or(2.5);
        let violation_policy = rule.get("ordinary_violation_debt");
        for t in topics.iter().filter(|t| {
            key(t, "subject") == subject
                && relevant
                    .iter()
                    .any(|r| r.get("semester") == t.get("semester"))
                && !matches!(key(t, "kind"), "custom" | "exam")
        }) {
            let c = key(t, "code");
            if codes.contains(&c) {
                continue;
            }
            let entry = cells.get(c);
            let raw = raw_mark(entry);
            let kind = key(t, "kind");
            let returned = returned_work(kind, raw) || entry.get("returned").bool_or(false);
            let grade = raw.filter(|_| !returned).map(|value| {
                let shown = entry.get("grade").as_f64().unwrap_or(value);
                if kind == "test" {
                    test_grade(shown)
                } else {
                    shown
                }
            });
            let flagged = entry.get("rule_debt").bool_or(false)
                || violation_is_debt(
                    violation_policy,
                    entry.get("viol_debt").bool_or(false),
                    raw.is_some() && !key(entry, "violation").is_empty(),
                );
            stale |= entry.get("stale_grade").bool_or(false);
            if key(t, "semester") == semester && grade.is_some() {
                current_data = true
            }
            if flagged
                || (!t.get("no_debt").bool_or(false)
                    && (returned
                        || raw.map_or(t.get("due").bool_or(false), |x| x + 1e-9 < accepted)))
            {
                debts.push(c.to_string());
            } else if grade.is_none() && !t.get("no_debt").bool_or(false) {
                pending.push(c.to_string());
            }
            // В средних сохраняются существующие настройки журнала: например, «долг вместо оценки».
            if let Some(value) = grade.filter(|_| {
                student
                    .get("semester_result")
                    .get("included")
                    .as_arr()
                    .iter()
                    .any(|s| s.as_str() == Some(c))
            }) {
                ordinary.add(value);
                if key(t, "kind") == "test" {
                    tests.add(value)
                } else {
                    works.add(value)
                }
            }
        }
        let n = debts.len();
        let limit = rule.get("debt_limit").i64_or(5) as usize;
        let at_limit = limit > 0 && n >= limit;
        let attendance_facts = attendance(group, student, rule, subject, relevant);
        let (pct, visited, held, unknown, _) = attendance_facts;
        let avg = ordinary.mean();
        let source_key = term.get("auto_source").as_str().unwrap_or("avg");
        let source_score = auto_source::standard(source_key, avg, works.mean(), tests.mean())
            .unwrap_or_else(|| auto_source::resolve(source_key, self, relevant, &codes, attendance_facts));
        let marker = |field: &str| {
            history.iter().any(|r| {
                match_history(
                    r,
                    key(student, "name"),
                    subject,
                    semester,
                    key(rule, "academic_year"),
                ) && r.get(field).bool_or(false)
            })
        };
        let cheating = rule.get("cheating").as_str().unwrap_or("all");
        // Учитываем только явную пометку преподавателя. Флаги модели и слова из комментария не доказательство.
        let confirmed = cheating != "ignore"
            && key(final_cell, "file") == "вручную"
            && key(final_cell, "violation_own") == "plagiarism";
        // История хранит обязанность пересдать, а не бессрочный запрет.
        // В режиме без пересдачи важна только текущая ручная пометка на выбранном тесте.
        let rejected = confirmed && cheating == "no_retake";
        let cheated = confirmed || (matches!(cheating, "all" | "retake") && marker("cheated"));
        let minimum = rule.get("test_min").f64_or(2.5);
        let failed = test_raw.is_some_and(|x| x + 1e-9 < minimum);
        let retake = cheated && !rejected && (confirmed || test_raw.is_none() || failed);
        let locked = marker("locked");
        let strict = (rule.get("require_all").bool_or(true) && (locked || at_limit))
            || (cheated && cheating == "all");
        let required_att = rule.get("auto_attendance").f64_or(100.);
        let required_avg = rule.get("auto_average").f64_or(4.3);
        let allowed_debts = rule.get("auto_debts").i64_or(0) as usize;
        let fmt = super::core::fmt_grade;
        // Сравниваем именно отображаемое значение выбранного столбца, в его точности.
        let auto_reason = if !term.get("auto").bool_or(true) {
            Some("отключён на этот семестр".to_string())
        } else if cheated {
            Some("подтверждено списывание на итоговом тесте".to_string())
        } else if stale {
            Some("есть оценка, которую нужно перепроверить".to_string())
        } else if !current_data {
            Some("нет оценок за этот семестр".to_string())
        } else if strict && (n > 0 || !pending.is_empty()) {
            Some("нужно закрыть все обязательные работы".to_string())
        } else if at_limit {
            Some(format!("долгов {n}, порог должника {limit}"))
        } else if n > allowed_debts {
            Some(format!("долгов {n}, допускается {allowed_debts}"))
        } else if let Some(err) = &source_score.error {
            Some(err.clone())
        } else if !source_score.value.is_some_and(|v| v + 1e-9 >= required_avg) {
            Some(if source_key == "avg" {
                format!("нужен средний балл от {}", fmt(required_avg))
            } else {
                format!("по столбцу «{}» нужно не меньше {}", source_score.label, fmt(required_avg))
            })
        } else if required_att > 0.0 && unknown > 0 {
            Some(format!("есть неотмеченные занятия: {unknown}"))
        } else if required_att > 0.0 && !pct.is_some_and(|v| v + 1e-9 >= required_att) {
            Some(format!("нужна посещаемость от {} %", fmt(required_att)))
        } else {
            None
        };
        let credit = key(rule, "kind") == "credit";
        let manual_grade = (!credit && subject.is_empty()).then(||history.iter().find(|r|
            match_history(r,key(student,"name"),subject,semester,key(rule,"academic_year")) && key(r,"grade_kind")==key(rule,"kind"))
            .and_then(|r|r.get("manual_grade").as_f64())).flatten();
        let manual_minus = credit && marker("manual_minus");
        let manual_credit = credit && marker("manual_credit") && !manual_minus;
        let eligible = auto_reason.is_none();
        // The opt-in explicitly waives a missing test for a student who otherwise
        // qualifies. An existing failed attempt and confirmed cheating keep their own rules.
        let auto_five_enabled = rule.get("auto_final_five").bool_or(false);
        let award_missing_test = auto_five_enabled && eligible && test_raw.is_none();
        let exempt = manual_credit || award_missing_test || (match key(rule, "test_requirement") {
            "optional" => true,
            "except_auto" => eligible,
            _ => false,
        } && !cheated);
        let mut components = Marks::default();
        if let Some(a) = works.mean() {
            components.add(a)
        }
        if let Some(a) = tests.mean() {
            components.add(a)
        }
        if let Some(a) = test {
            components.add(a);
            ordinary.add(a)
        }
        let numeric = match key(rule, "score_mode") {
            "final" => test.or_else(|| if exempt { avg } else { None }),
            "all" => ordinary.mean(),
            _ => components.mean(),
        };
        // Долг за тест отделён от долгов за работы: не меняет порог должника.
        // Отсутствие результата не является неудачной попыткой.
        let test_debt = credit && failed && !exempt && !stale_test && !retake && !rejected;
        let (status, reason) = if manual_grade.is_some() {
            ("manual_grade","Итоговая оценка за семестр выставлена преподавателем. Исходные оценки не изменены.".into())
        } else if manual_minus {
            ("manual_minus", "Незачёт за этот семестр зафиксирован вручную. Снимите отметку, чтобы вернуться к расчёту по правилам.".into())
        } else if manual_credit {
            ("manual_credit", "Зачёт поставлен преподавателем. Итоговый тест за этот семестр не требуется.".into())
        } else if rejected {
            (
                "test_rejected",
                "Списывание подтверждено. Тест не засчитан, пересдача не предусмотрена. Семестр не зачтён.".into(),
            )
        } else if stale {
            ("review", "Оценка устарела, проверьте новую попытку".into())
        } else if retake {
            (
                "retake",
                "Списывание подтверждено. Нужна пересдача итогового теста".into(),
            )
        } else if at_limit || (strict && (n > 0 || !pending.is_empty())) {
            (
                "debtor",
                if strict {
                    format!(
                        "Нужно закрыть все обязательные работы: осталось {}",
                        n + pending.len()
                    )
                } else {
                    format!("Долгов {n}, порог {limit}")
                },
            )
        } else if !exempt && selected.is_none() {
            (
                "no_test",
                "Укажите итоговый тест этого семестра в правилах предмета".into(),
            )
        } else if !exempt && (test_raw.is_none() || failed) {
            let threshold = super::core::fmt_grade(minimum);
            let message = if test_debt {
                format!("Долг за итоговый тест. Нужен исходный балл от {threshold}")
            } else if test_raw != test {
                format!("Нужен исходный балл за итоговый тест от {threshold}")
            } else {
                format!("Нужна оценка за итоговый тест от {threshold}")
            };
            ("test", message)
        } else if !current_data || (!credit && numeric.is_none()) {
            ("pending", "Нет результатов за этот семестр".into())
        } else if eligible {
            ("auto", "Условия автомата выполнены".into())
        } else {
            ("passed", "Условия семестра выполнены".into())
        };
        // Derived only after the actual decision, never fed back into eligibility or raw scores.
        let auto_test_grade = ((auto_five_enabled || (manual_credit && marker("imported_auto_five")))
            && matches!(status, "auto" | "manual_credit") && test_raw.is_none()
            && !stale_test && !confirmed).then_some(5.);
        let passed = matches!(status, "auto" | "passed" | "manual_credit") || manual_grade.is_some_and(|g|g>=3.0);
        let result = if let Some(grade)=manual_grade {Json::from(grade)} else if manual_minus {
            Json::from("-")
        } else if !passed {
            Json::Null
        } else if credit {
            Json::from("+")
        } else {
            Json::from(numeric.map(|v| score(v, rule)))
        };
        Json::obj()
            .with("semester", semester)
            .with("number", i + 1)
            .with("result", result)
            .with("status", status)
            .with("reason", reason)
            .with("automatic", status == "auto")
            .with("manual_grade",manual_grade)
            .with("manual_credit", manual_credit)
            .with("manual_minus", manual_minus)
            .with("eligible", eligible)
            .with("auto_reason", auto_reason)
            .with("auto_source", source_key)
            .with("auto_source_label", source_score.label)
            .with("auto_source_value", source_score.value)
            .with("auto_source_error", source_score.error.unwrap_or_default())
            .with("test_code", code)
            .with("resolved_test_code", selected)
            .with("test_raw", test_raw)
            .with("test_grade", test)
            .with("auto_test_grade", auto_test_grade)
            .with("test_debt", test_debt)
            .with("test_exempt", exempt)
            .with("average", avg.map(round))
            .with("attendance", pct.map(round))
            .with("visited", visited)
            .with("held", held)
            .with("attendance_unknown", unknown)
            .with("debts", n)
            .with("debt_codes", debts)
            .with("pending_codes", pending)
            .with("at_limit", at_limit)
            .with("locked", locked)
            .with("strict", strict)
            .with("cheated", cheated)
            .with("confirmed", confirmed)
            .with("retake", retake && !manual_credit)
            .with("passed", passed)
            .with("works_average", works.mean().map(round))
            .with("tests_average", tests.mean().map(round))
    }
    fn result(&self) -> Json {
        let terms: Vec<_> = (0..self.rule.get("semesters").as_arr().len())
            .map(|i| self.evaluate(i))
            .collect();
        let passed = !terms.is_empty() && terms.iter().all(|t| t.get("passed").bool_or(false));
        let result = if !passed {
            Json::Null
        } else if key(self.rule, "kind") == "credit" {
            Json::from("+")
        } else if key(self.rule, "course_mode") == "last" {
            terms.last().unwrap().get("result").clone()
        } else {
            let mean = terms
                .iter()
                .map(|t| t.get("result").f64_or(0.))
                .sum::<f64>()
                / terms.len() as f64;
            Json::from(score(mean, self.rule))
        };
        Json::obj()
            .with("subject", self.subject)
            .with("kind", key(self.rule, "kind"))
            .with("academic_year", key(self.rule, "academic_year"))
            .with("semesters", Json::Arr(terms))
            .with("result", result)
            .with("passed", passed)
    }
}

/// Видимость итога — одна на всю группу, независимо от фильтра и оценок
/// первого студента. Заранее созданная пустая тема сама по себе не начало
/// семестра, а накопительный средний может относиться к прошлому периоду.
fn show_result_column(
    group: &Json,
    subject: &str,
    rule: &Json,
    index: usize,
    term: &Json,
    journal: &Journal,
    today: &str,
) -> bool {
    match key(term, "result_column") {
        "hide" => return false,
        "show" => return true,
        _ if index == 0 => return true,
        _ => {}
    }
    let period = key(term, "semester");
    let name = key(group, "name");
    if journal.attestation_history.get(name).into_iter().flatten().any(|r|
        key(r, "subject") == subject && same_period(key(r,"semester"),period,key(rule,"academic_year"))
        && key(r, "academic_year") == key(rule, "academic_year") && (key(rule,"kind")=="credit" && !manual_term_mark(r).is_empty() || key(r,"grade_kind")==key(rule,"kind") && r.get("manual_grade").as_f64().is_some())) {
        return true;
    }
    let dates = journal.sem_periods.iter()
        .filter(|p| p.name == period && p.start.len() == 10)
        .filter(|p| p.groups.is_empty() || p.groups.iter().any(|g| g == name))
        .min_by_key(|p| p.groups.is_empty());
    if dates.is_some_and(|p| p.start.as_str() <= today) {
        return true;
    }
    if group.get("lessons").as_arr().iter().any(|l| {
        key(l, "semester") == period && l.get("held").bool_or(false)
            && (key(rule, "attendance_mode") == "group"
                || subject.is_empty() && key(l,"subject").is_empty() && l.get("subjects").as_arr().is_empty()
                || l.get("subjects").as_arr().iter().any(|s| s.as_str() == Some(subject)))
    }) {
        return true;
    }
    group.get("topics").as_arr().iter().any(|t| {
        let issued = key(t, "issued");
        key(t, "semester") == period && key(t, "subject") == subject && key(t, "kind") != "custom"
            && (t.get("graded").i64_or(0) > 0
                || t.get("overdue").bool_or(false)
                || (issued.len() == 10 && issued <= today)
                || group.get("students").as_arr().iter().any(|s| {
                    let cell = s.get("cells").get(key(t, "code"));
                    raw_mark(cell).is_some() || cell.get("returned").bool_or(false)
                }))
    })
}

pub(super) fn attach(
    view: &mut Json,
    source: Option<&Json>,
    j: &Journal,
    rules: &Json,
    filter: &Json,
) {
    let chosen = key(filter, "subject");
    let offset = super::report::TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
    let today = super::core::ymd(super::core::now_s() as i64 + offset);
    let Some(Json::Arr(groups)) = view.get_mut("groups") else {
        return;
    };
    for group in groups {
        let name = key(group, "name");
        let history = j
            .attestation_history
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let original = source
            .and_then(|s| {
                s.get("groups")
                    .as_arr()
                    .iter()
                    .find(|g| key(g, "name") == name)
            })
            .unwrap_or(group);
        let subjects: std::collections::BTreeSet<_> = original
            .get("topics")
            .as_arr()
            .iter()
            .map(|t| key(t, "subject"))
            .chain(
                original
                    .get("assigned_subjects")
                    .as_arr()
                    .iter()
                    .filter_map(Json::as_str),
            )
            .collect();
        let scoped=effective_rules(rules,j,name);
        let courses: Vec<_> = scoped.as_obj().iter()
            .filter(|(subject, _)| if chosen.is_empty() {
                subject.is_empty() || subjects.contains(subject.as_str())
            } else {
                subject == chosen
            })
            .map(|(subject, rule)| {
                let visible: Vec<_> = rule.get("semesters").as_arr().iter().enumerate()
                    .map(|(i, term)| show_result_column(original, subject, rule, i, term, j, &today))
                    .collect();
                (subject, rule, visible)
            })
            .collect();
        let mut results = std::collections::BTreeMap::new();
        for student in original.get("students").as_arr() {
            let list = courses.iter()
                .map(|(subject, rule, visible)| {
                    let mut course = Course {
                        group: original,
                        student,
                        history,
                        subject,
                        rule,
                    }
                    .result();
                    if let Some(Json::Arr(terms)) = course.get_mut("semesters") {
                        for (term, &show) in terms.iter_mut().zip(visible) {
                            term.set("show_column", show);
                        }
                    }
                    course
                })
                .collect::<Vec<_>>();
            results.insert(student.get("name").str_or(""), list);
        }
        let visible_codes: HashSet<_> = group.get("topics").as_arr().iter()
            .map(|t| key(t,"code").to_owned()).collect();
        if let Some(Json::Arr(students)) = group.get_mut("students") {
            for student in students {
                let list = results.remove(key(student, "name")).unwrap_or_default();
                if let Some(cells) = student.get_mut("cells") {
                    for term in list.iter().flat_map(|a| a.get("semesters").as_arr()) {
                        let code = key(term, "resolved_test_code");
                        if let Some(v) = term.get("auto_test_grade").as_f64().filter(|_| visible_codes.contains(code)) {
                            let mut cell = cells.get(code).clone();
                            if cell.is_null() { cell = Json::obj(); }
                            cell.set("auto_test_grade", v);
                            cells.set(code, cell);
                        }
                    }
                }
                if list.len() == 1 {
                    student.set("attestation", list[0].clone())
                }
                student.set("attestations", Json::Arr(list));
            }
        }
    }
}

/// Teacher's explicit semester credit, independent of calculated eligibility, debt locks and test marks.
pub(super) fn manual_term_mark(row: &Json) -> &'static str {
    if row.get("manual_minus").bool_or(false) { "-" }
    else if row.get("manual_credit").bool_or(false) { "+" } else { "" }
}
/// Modify only the explicit semester decision, never the grade, raw attempt or debtor lock.
pub(super) fn set_semester_mark(j: &mut Journal, group: &str, student: &str, subject: &str, semester: &str,
                                year: &str, mark: &str, display_five: bool) -> bool {
    if !matches!(mark, ""|"+"|"-") {return false;}
    let rows = j.attestation_history.entry(group.into()).or_default();
    let i = match rows.iter().position(|r| match_history(r, student, subject, semester, year)) {
        Some(i) => i,
        None if mark.is_empty() => return false,
        None => {
            rows.push(Json::obj().with("student", student).with("subject", subject)
                .with("semester", semester).with("academic_year", year));
            rows.len()-1
        }
    };
    let row = &mut rows[i];
    let five = mark=="+" && display_five;
    if manual_term_mark(row)==mark && row.get("imported_auto_five").bool_or(false)==five { return false; }
    for k in ["manual_minus","manual_credit","imported_auto_five"] {row.remove(k);}
    if !mark.is_empty() {row.set(if mark=="+" {"manual_credit"} else {"manual_minus"}, true);}
    if five {row.set("imported_auto_five",true);}
    if row.as_obj().iter().all(|(k,_)| matches!(k.as_str(), "student"|"subject"|"semester"|"academic_year")) {
        rows.remove(i);
    }
    true
}

pub(super) fn save_group_grade(core:&Arc<Core>, view:&Json, p:&Json)->Result<(),String> {
    let (group,student,term,year,kind)=(key(p,"group"),key(p,"student"),key(p,"semester"),key(p,"academic_year"),key(p,"kind"));
    if !matches!(kind,"exam"|"graded_credit") || !key(p,"subject").is_empty() {return Err("Выберите экзамен или зачёт с оценкой для группы без предмета.".into());}
    let grade=match p.as_obj().iter().find(|(k,_)|k=="grade").map(|(_,v)|v) {
        Some(Json::Null)=>None, Some(Json::Num(n)) if n.fract()==0. && (2.0..=5.).contains(n)=>Some(*n),
        _=>return Err("Нужна оценка от 2 до 5.".into())
    };
    let course=view.get("groups").as_arr().iter().find(|g|key(g,"name")==group)
        .and_then(|g|g.get("students").as_arr().iter().find(|s|key(s,"name")==student))
        .and_then(|s|s.get("attestations").as_arr().iter().find(|a|key(a,"subject").is_empty() && key(a,"kind")==kind && key(a,"academic_year")==year))
        .ok_or("Результат не найден. Обновите журнал.")?;
    let semester=course.get("semesters").as_arr().iter().find(|t|key(t,"semester")==term).ok_or("Семестр не найден.")?;
    if semester.get("manual_grade").as_f64()==grade {return Ok(());}
    core.snapshot_journal("ручная оценка за семестр группы")?;
    let mut j=core.journal.lock().unwrap_or_else(|e|e.into_inner()); let mut next=j.clone();
    let rows=next.attestation_history.entry(group.into()).or_default();
    let i=rows.iter().position(|r|match_history(r,student,"",term,year));
    if grade.is_none() && i.is_none(){return Ok(());}
    let i=i.unwrap_or_else(||{rows.push(Json::obj().with("student",student).with("subject","").with("semester",term).with("academic_year",year));rows.len()-1});
    if let Some(n)=grade{rows[i].set("manual_grade",n);rows[i].set("grade_kind",kind);}
    else{rows[i].remove("manual_grade");rows[i].remove("grade_kind");}
    if rows[i].as_obj().iter().all(|(k,_)|matches!(k.as_str(),"student"|"subject"|"semester"|"academic_year")){rows.remove(i);}
    next.save()?;*j=next;Ok(())
}

pub(super) fn save_credit(core: &Arc<Core>, view: &Json, p: &Json) -> Result<(), String> {
    let (group, student, subject, semester, year) = (key(p,"group"),key(p,"student"),key(p,"subject"),key(p,"semester"),key(p,"academic_year"));
    let mark = match (p.get("mark"),p.get("enabled")) {
        (Json::Str(s),_) if matches!(s.as_str(),"+"|"-"|"") => s.as_str(),
        (Json::Null,Json::Bool(b)) => if *b {"+"} else {""},
        _ => return Err("Не указано решение по зачёту.".into())
    };
    let course = view.get("groups").as_arr().iter().find(|g| key(g,"name")==group)
        .and_then(|g| g.get("students").as_arr().iter().find(|s| key(s,"name")==student))
        .and_then(|s| s.get("attestations").as_arr().iter().find(|a| key(a,"subject")==subject
            && key(a,"academic_year")==year && key(a,"kind")=="credit"));
    let term = course.and_then(|a| a.get("semesters").as_arr().iter().find(|t| key(t,"semester")==semester))
        .ok_or("Зачёт для этого студента, предмета и семестра не найден. Обновите журнал.")?;
    if manual_term_mark(term) == mark { return Ok(()); }
    core.snapshot_journal("ручной зачёт за семестр")?;
    let mut j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    // Publish the updated in-memory state only after the journal is saved.
    let mut updated = j.clone();
    if set_semester_mark(&mut updated, group, student, subject, semester, year, mark, false) {
        updated.save()?;
        *j = updated;
    }
    Ok(())
}

fn manual_decision(view: &Json, p: &Json) -> Result<(), String> {
    let course = view.get("groups").as_arr().iter()
        .find(|g| key(g, "name") == key(p, "group"))
        .and_then(|g| g.get("students").as_arr().iter().find(|s| key(s, "name") == key(p, "student")))
        .and_then(|s| s.get("attestations").as_arr().iter().find(|a| key(a, "subject") == key(p, "subject")
            && p.get("academic_year").as_str().is_none_or(|y| key(a, "academic_year") == y)));
    let term = course.and_then(|a| a.get("semesters").as_arr().iter().find(|t| key(t, "semester") == key(p, "semester")))
        .ok_or("Студент, предмет или семестр не найден. Обновите результаты аттестации.")?;
    if p.get("reset").bool_or(false) {
        if term.get("confirmed").bool_or(false) {
            return Err("Сначала исправьте пометку списывания у итогового теста".into());
        }
        if !term.get("locked").bool_or(false) && !term.get("cheated").bool_or(false) {
            return Err("Нет сохранённого обязательства, которое можно снять.".into());
        }
    } else {
        let rule = if key(p,"subject").is_empty() {view.get("groups").as_arr().iter().find(|g|key(g,"name")==key(p,"group")).unwrap_or(&Json::Null).get("unassigned_rule")} else {view.get("attestation_rules").get(key(p, "subject"))};
        if !rule.get("require_all").bool_or(true) {
            return Err("В правилах предмета отключено требование сдать все обязательные работы.".into());
        }
        if term.get("debts").i64_or(0) == 0 {
            return Err("Нет долгов по работам. Долг за итоговый тест ведётся отдельно.".into());
        }
        if term.get("locked").bool_or(false) {
            return Err("Фиксация уже сохранена для выбранного семестра.".into());
        }
    }
    Ok(())
}

/// Фиксируем обязательство закрыть все долги при попытке сдачи итогового теста
/// или по команде преподавателя. Создание пустых столбцов само по себе — не аттестация.
pub(super) fn remember(
    core: &Arc<Core>,
    view: &Json,
    manual: Option<&Json>,
) -> Result<bool, String> {
    if let Some(p) = manual {
        manual_decision(view, p)?;
        // Не перезаписываем «Отменить» при повторной/устаревшей команде.
        core.snapshot_journal("изменение статуса должника")?;
    }
    let mut j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    let mut changed = false;
    for g in view.get("groups").as_arr() {
        let group = key(g, "name");
        if manual.is_some_and(|p| key(p, "group") != group) {
            continue;
        }
        for s in g.get("students").as_arr() {
            let name = key(s, "name");
            if manual.is_some_and(|p| key(p, "student") != name) {
                continue;
            }
            for a in s.get("attestations").as_arr() {
                let subject = key(a, "subject");
                let year = key(a, "academic_year");
                if manual.is_some_and(|p| key(p, "subject") != subject) {
                    continue;
                }
                let rule=if subject.is_empty(){g.get("unassigned_rule")}else{view.get("attestation_rules").get(subject)};
                let require_all = rule
                    .get("require_all")
                    .bool_or(true);
                for t in a.get("semesters").as_arr() {
                    let sem = key(t, "semester");
                    if manual.is_some_and(|p| key(p, "semester") != sem) {
                        continue;
                    }
                    let reset = manual.is_some_and(|p| p.get("reset").bool_or(false));
                    let confirm = t.get("confirmed").bool_or(false);
                    // Снятие ошибочной пометки не должно оставлять скрытую пересдачу.
                    // Достижение порога долгов фиксируем независимо от режима списывания.
                    let save_retake = manual.is_none() && confirm && t.get("retake").bool_or(false);
                    let block = require_all && match manual {
                        Some(_) => !reset && t.get("debts").i64_or(0) > 0,
                        None => t.get("at_limit").bool_or(false) && !t.get("test_grade").is_null(),
                    };
                    if !(reset || save_retake || block) {
                        continue;
                    }
                    let data = j.attestation_history.entry(group.to_owned()).or_default();
                    let found = |r: &Json| match_history(r, name, subject, sem, year);
                    if reset {
                        let len = data.len();
                        for row in data.iter_mut().filter(|r| found(r) && (!manual_term_mark(r).is_empty() || r.get("manual_grade").as_f64().is_some())) {
                            changed |= row.get("locked").bool_or(false) || row.get("cheated").bool_or(false);
                            row.remove("locked");
                            row.remove("cheated");
                        }
                        data.retain(|r| !found(r) || !manual_term_mark(r).is_empty() || r.get("manual_grade").as_f64().is_some());
                        changed |= data.len() != len;
                        continue;
                    }
                    if !data.iter().any(found) {
                        data.push(
                            Json::obj()
                                .with("student", name)
                                .with("subject", subject)
                                .with("semester", sem)
                                .with("academic_year", year),
                        );
                        changed = true;
                    }
                    if let Some(row) = data.iter_mut().find(|r| found(r)) {
                        for (k, v) in [("locked", block), ("cheated", save_retake)] {
                            if v && !row.get(k).bool_or(false) {
                                row.set(k, true);
                                changed = true
                            }
                        }
                    }
                }
            }
        }
    }
    if changed {
        j.save()?
    } else if manual.is_some() {
        return Err("Нет изменений. Обновите журнал и проверьте условия.".into());
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::json::parse;

    fn rule() -> Json {
        parse(
            r#"{
            "kind":"credit","academic_year":"2025/2026","cheating":"no_retake",
            "semesters":[{"semester":"I","test_code":"И1"},{"semester":"II","test_code":"И2"}],
            "test_requirement":"except_auto","auto_attendance":0,"auto_debts":1
        }"#,
        )
        .unwrap()
    }

    fn evaluate(rule: &Json, test: Json, history: &[Json]) -> Json {
        validate(rule).unwrap();
        let group = parse(
            r#"{"topics":[
            {"subject":"А","semester":"I","code":"П1","kind":"work"},
            {"subject":"А","semester":"I","code":"П2","kind":"work","due":true},
            {"subject":"А","semester":"I","code":"И1","kind":"test"},
            {"subject":"А","semester":"II","code":"И2","kind":"exam"}
        ]}"#,
        )
        .unwrap();
        let student = Json::obj()
            .with("name", "Студент")
            .with(
                "semester_result",
                Json::obj().with("included", vec!["П1".to_string()]),
            )
            .with(
                "cells",
                Json::obj()
                    .with("П1", Json::obj().with("grade", 5))
                    .with("И1", test.with("raw", 5))
                    .with("И2", Json::obj().with("raw", 4)),
            );
        Course {
            group: &group,
            student: &student,
            rule,
            subject: "А",
            history,
        }
        .result()
    }

    #[test]
    fn teacher_credit_does_not_consume_ordinary_debts_or_cross_terms_years_or_grade_types() {
        let marker = Json::obj().with("student","Студент").with("subject","А")
            .with("semester","I").with("academic_year","2025/2026")
            .with("locked",true).with("manual_credit",true);
        let rule = rule().with("test_requirement","always");
        let base = evaluate(&rule, Json::obj(), &[]);
        let with = evaluate(&rule, Json::obj(), std::slice::from_ref(&marker));
        let term = with.get("semesters").idx(0);
        assert!(term.get("manual_credit").bool_or(false) && term.get("test_exempt").bool_or(false));
        assert!(term.get("locked").bool_or(false));
        assert_eq!(key(term, "result"), "+");
        assert_eq!(term.get("debt_codes").str_list(), ["П2"]);
        assert_eq!(with.get("semesters").idx(1), base.get("semesters").idx(1));
        for other in [marker.clone().with("academic_year","2024/2025"),
            marker.clone().with("student","Другой"),marker.clone().with("subject","Б")] {
            assert_eq!(evaluate(&rule, Json::obj(), &[other]), base);
        }
        let exam = rule.with("kind","exam");
        assert!(!evaluate(&exam, Json::obj(), &[marker]).get("semesters").idx(0)
            .get("manual_credit").bool_or(true));
    }

    #[test]
    fn optional_yellow_five_is_derived_after_credit_even_without_a_test_column() {
        let term = Json::obj().with("semester","I").with("auto",true).with("test_code","ещё нет");
        let rule = rule().with("semesters",vec![term]).with("auto_final_five",true);
        let before = evaluate(&rule,Json::obj(),&[]);
        let row = before.get("semesters").idx(0);
        assert!(row.get("automatic").bool_or(false));
        assert_eq!(row.get("auto_test_grade").as_f64(),Some(5.));
        assert!(row.get("test_grade").is_null() && row.get("test_raw").is_null());
        assert!(row.get("resolved_test_code").is_null());
        let mandatory = evaluate(&rule.clone().with("test_requirement","always"),Json::obj(),&[]);
        assert_eq!(key(mandatory.get("semesters").idx(0),"result"),"+");
        assert_eq!(mandatory.get("semesters").idx(0).get("auto_test_grade").as_f64(),Some(5.));
        let disabled = evaluate(&rule.with("auto_final_five",false).with("test_requirement","always"),Json::obj(),&[]);
        assert!(disabled.get("semesters").idx(0).get("result").is_null());
        assert!(disabled.get("semesters").idx(0).get("auto_test_grade").is_null());
    }

    #[test]
    fn final_test_set_uses_scope_and_a_unique_inferred_exam() {
        let topics = parse(
            r#"[
            {"subject":"А","semester":"I","code":"И1","kind":"test"},
            {"subject":"А","semester":"I","code":"Э1","kind":"exam"},
            {"subject":"А","semester":"I","code":"Э2","kind":"exam"},
            {"subject":"А","semester":"II","code":"Э3","kind":"exam"},
            {"subject":"Б","semester":"II","code":"Э4","kind":"exam"},
            {"subject":"А","semester":"II","code":"Т1","kind":"test"}
        ]"#,
        )
        .unwrap();
        let rule = rule().with(
            "semesters",
            vec![
                Json::obj().with("semester", "I").with("test_code", "И1"),
                Json::obj().with("semester", "II"),
            ],
        );
        let explicit = final_codes(topics.as_arr(), &Json::obj().with("А", rule));
        assert_eq!(explicit, HashSet::from(["И1".into(), "Э3".into()]));
        let inferred = Json::obj().with("semesters", vec![Json::obj().with("semester", "I")]);
        assert!(final_codes(topics.as_arr(), &Json::obj().with("А", inferred)).is_empty());
    }

    #[test]
    fn held_but_unmarked_lesson_is_not_invisible_to_the_automatic_pass() {
        let group = parse(r#"{"att_excused_mode":"skip","lessons":[
            {"semester":"I","subjects":["А"],"date":"1","held":true},
            {"semester":"I","subjects":["А"],"date":"2","held":true},
            {"semester":"I","subjects":["А"],"date":"3","held":true},
            {"semester":"I","subjects":["А"],"date":"4","held":true},
            {"semester":"I","subjects":["А"],"date":"5","held":true,"recorded":false},
            {"semester":"I","subjects":["А"],"date":"6","held":false},
            {"semester":"I","subjects":["Б"],"date":"7","held":true},
            {"semester":"II","subjects":["А"],"date":"8","held":true},
            {"semester":"I","subjects":["А"],"date":"9","held":true,"makeup":true},
            {"semester":"I","subjects":["А"],"date":"10","held":true}
        ]}"#).unwrap();
        let student = parse(r#"{"att":{"1":"+","2":"+","3":"+-","4":"+","10":"у"}}"#).unwrap();
        let rule = rule().with("auto_attendance", 100.);
        let first = &rule.get("semesters").as_arr()[..1];
        assert_eq!(
            attendance(&group, &student, &rule, "А", first),
            (Some(80.), 4, 5, 1, 1)
        );
        let closed = student.with("att_closed", Json::obj().with("5", "9"));
        assert_eq!(
            attendance(&group, &closed, &rule, "А", first),
            (Some(100.), 5, 5, 0, 1)
        );
    }

    #[test]
    fn subject_override_does_not_remove_other_debts_or_the_existing_strict_lock() {
        let group = parse(
            r#"{"topics":[
            {"subject":"А","semester":"I","code":"П1","kind":"work","due":true},
            {"subject":"А","semester":"I","code":"П2","kind":"work","due":true},
            {"subject":"А","semester":"I","code":"И1","kind":"exam"}
        ]}"#,
        )
        .unwrap();
        let student = parse(
            r#"{"name":"Студент","semester_result":{"included":["П1","П2"]},
            "cells":{"П1":{"raw":4.3,"grade":4.3,"violation":"ai","viol_debt":true},
            "П2":{"raw":4.3,"grade":4.3,"rule_debt":true},"И1":{"raw":4.3,"grade":4.3}}}"#,
        )
        .unwrap();
        let history = parse(
            r#"[{"student":"Студент","subject":"А","semester":"I","academic_year":"2025/2026","locked":true}]"#,
        )
        .unwrap();
        let policy = rule().with("ordinary_violation_debt", "ignore");
        let course = Course {
            group: &group,
            student: &student,
            history: history.as_arr(),
            subject: "А",
            rule: &policy,
        };
        let term = course.evaluate(0);
        assert!(term.get("locked").bool_or(false));
        assert!(term.get("strict").bool_or(false));
        assert_eq!(term.get("debt_codes").str_list(), ["П2"]);
        assert_eq!(key(&term, "status"), "debtor");
        assert_eq!(term.get("average").as_f64(), Some(4.3));
        assert!(term.get("result").is_null());
        for v in [Json::Null, Json::from("journal")] {
            assert!(violation_is_debt(&v, true, true));
            assert!(!violation_is_debt(&v, false, true));
        }
        let count = Json::from("count");
        assert!(violation_is_debt(&count, false, true));
        assert!(!violation_is_debt(&count, false, false));
    }

    #[test]
    fn no_retake_blocks_only_the_confirmed_semester_even_if_an_auto_pass_is_possible() {
        let test = Json::obj()
            .with("file", "вручную")
            .with("violation_own", "plagiarism");
        for (kind, requirement) in [
            ("credit", "except_auto"),
            ("graded_credit", "always"),
            ("exam", "optional"),
        ] {
            let rule = rule()
                .with("kind", kind)
                .with("test_requirement", requirement);
            let course = evaluate(&rule, test.clone(), &[]);
            assert!(course.get("result").is_null());
            let first = course.get("semesters").idx(0);
            assert_eq!(key(first, "status"), "test_rejected");
            assert!(first.get("result").is_null());
            assert_eq!(first.get("test_grade").as_f64(), Some(5.));
            assert_eq!(first.get("debts").as_f64(), Some(1.));
            for field in [
                "retake",
                "strict",
                "locked",
                "eligible",
                "automatic",
                "passed",
            ] {
                assert_eq!(first.get(field).as_bool(), Some(false), "{field}");
            }
            assert!(course.get("semesters").idx(1).get("passed").bool_or(false));
        }
        let ignore = evaluate(&rule().with("cheating", "ignore"), test.clone(), &[]);
        assert_eq!(key(&ignore, "result"), "+");
        for mode in ["all", "retake"] {
            let old = evaluate(&rule().with("cheating", mode), test.clone(), &[]);
            assert_eq!(key(old.get("semesters").idx(0), "status"), "retake");
        }
        assert!(validate(&rule().with("cheating", "unknown")).is_err());
    }

    #[test]
    fn no_retake_ignores_old_retake_flags_and_hints_but_preserves_a_real_debt_lock() {
        let old = Json::obj()
            .with("student", "Студент")
            .with("subject", "А")
            .with("semester", "I")
            .with("academic_year", "2025/2026")
            .with("cheated", true);
        let cleared = Json::obj()
            .with("file", "вручную")
            .with("violation", "plagiarism");
        for cell in [
            cleared.clone(),
            Json::obj()
                .with("file", "Работа")
                .with("violation_own", "plagiarism"),
        ] {
            let r = evaluate(&rule(), cell, std::slice::from_ref(&old));
            assert_eq!(key(r.get("semesters").idx(0), "status"), "auto");
            assert_eq!(key(&r, "result"), "+");
        }
        let r = evaluate(&rule(), cleared, &[old.with("locked", true)]);
        assert_eq!(key(r.get("semesters").idx(0), "status"), "debtor");
    }

    // В старом снимке П1 ещё имеет числовой 0; в новом П3 и П4 уже помечены
    // возвратами. П4 — необязательная работа и не должна стать ещё одним долгом.
    fn assess(rule: &Json, final_cell: Json) -> Json {
        let group = parse(
            r#"{"topics":[
            {"subject":"А","semester":"I","code":"П1","kind":"work"},
            {"subject":"А","semester":"I","code":"П2","kind":"work"},
            {"subject":"А","semester":"I","code":"П3","kind":"work"},
            {"subject":"А","semester":"I","code":"П4","kind":"work","no_debt":true},
            {"subject":"А","semester":"I","code":"Т1","kind":"test"},
            {"subject":"А","semester":"I","code":"И1","kind":"exam"}
        ]}"#,
        )
        .unwrap();
        let mut student = parse(
            r#"{
            "name":"Студент","semester_result":{"included":["П1","П2","П3","П4","Т1"]},
            "cells":{"П1":{"grade":0},"П2":{"grade":4},"П3":{"raw":0,"grade":null,"returned":true},
                "П4":{"raw":0,"returned":true},"Т1":{"raw":0.1,"grade":0.1}}
        }"#,
        )
        .unwrap();
        student.get_mut("cells").unwrap().set("И1", final_cell);
        Course {
            group: &group,
            student: &student,
            history: &[],
            subject: "А",
            rule,
        }
        .evaluate(0)
    }

    #[test]
    fn only_a_failed_mandatory_credit_test_creates_a_separate_test_debt() {
        let policy = rule()
            .with("test_requirement", "always")
            .with("accepted_min", 0)
            .with("debt_limit", 3)
            .with("auto_debts", 2)
            .with("auto_average", 3);
        let below = Json::obj().with("raw", 2.4);
        let failed = assess(&policy, below.clone());
        assert_eq!(key(&failed, "status"), "test");
        assert!(failed.get("test_debt").bool_or(false));
        assert!(failed.get("result").is_null());
        assert_eq!(failed.get("debt_codes").str_list(), ["П1", "П3"]);
        assert!(!failed.get("at_limit").bool_or(true));
        assert!(!failed.get("strict").bool_or(true));
        let cleared = assess(&policy, Json::obj().with("raw", 2.5));
        assert!(!cleared.get("test_debt").bool_or(true));
        assert_eq!(key(&cleared, "result"), "+");
        for requirement in ["optional", "except_auto"] {
            let r = assess(
                &policy.clone().with("test_requirement", requirement),
                below.clone(),
            );
            assert!(!r.get("test_debt").bool_or(true));
            assert_eq!(key(&r, "result"), "+");
        }
        for kind in ["graded_credit", "exam"] {
            let r = assess(&policy.clone().with("kind", kind), below.clone());
            assert!(!r.get("test_debt").bool_or(true));
            assert!(r.get("result").is_null());
        }
        for empty in [
            Json::Null,
            Json::obj().with("grade", 5).with("raw", Json::Null),
            Json::obj().with("grade", 2).with("missing_two", true),
        ] {
            let r = assess(&policy, empty);
            assert!(!r.get("test_debt").bool_or(true));
            assert!(r.get("test_raw").is_null());
            assert!(r.get("result").is_null());
        }
        let rejected = assess(
            &policy,
            below
                .with("file", "вручную")
                .with("violation_own", "plagiarism"),
        );
        assert_eq!(key(&rejected, "status"), "test_rejected");
        assert!(!rejected.get("test_debt").bool_or(true));
    }

    #[test]
    fn final_test_threshold_uses_raw_points_but_scores_use_the_grade_and_omit_returns() {
        let policy = rule()
            .with("test_requirement", "always")
            .with("accepted_min", 0)
            .with("test_min", 2)
            .with("score_mode", "final");
        let low = Json::obj().with("raw", 1.9).with("grade", 2);
        let failed = assess(&policy, low.clone());
        assert_eq!(failed.get("test_grade").as_f64(), Some(2.));
        assert_eq!(failed.get("test_raw").as_f64(), Some(1.9));
        assert!(failed.get("test_debt").bool_or(false));
        let old = assess(&policy, Json::obj().with("grade", 1.9));
        assert_eq!(failed, old);
        let policy = policy.with("kind", "exam").with("test_min", 1.9);
        let passed = assess(&policy, low.clone());
        assert_eq!(passed.get("result").as_f64(), Some(2.));
        assert_eq!(passed.get("works_average").as_f64(), Some(4.));
        assert_eq!(passed.get("tests_average").as_f64(), Some(2.));
        assert_eq!(passed.get("average").as_f64(), Some(3.));
        for mode in ["parts", "all"] {
            let r = assess(&policy.clone().with("score_mode", mode), low.clone());
            assert_eq!(r.get("result").as_f64(), Some(2.67));
        }
        let zero = assess(&policy, Json::obj().with("raw", 0));
        assert_eq!(zero.get("test_grade").as_f64(), Some(0.));
    }

    #[test]
    fn assigned_subjects_and_existing_topics_are_included_but_other_rules_need_a_filter() {
        let policy = Json::obj()
            .with("А", rule())
            .with("Б", rule())
            .with("В", rule())
            .with("Г", rule());
        let group = parse(
            r#"{"name":"Тест","assigned_subjects":["А","Б"],
            "topics":[{"code":"Работа","subject":"В","semester":"I","kind":"work"}],
            "students":[{"name":"Студент 01"}]}"#,
        )
        .unwrap();
        let seen = |subject: &str| {
            let mut view = Json::obj().with("groups", vec![group.clone()]);
            attach(
                &mut view,
                None,
                &Journal::default(),
                &policy,
                &Json::obj().with("subject", subject),
            );
            let items = view
                .get("groups")
                .idx(0)
                .get("students")
                .idx(0)
                .get("attestations")
                .as_arr();
            assert!(items.iter().all(|course| course.get("result").is_null()));
            items
                .iter()
                .map(|course| course.get("subject").str_or(""))
                .collect::<Vec<_>>()
        };
        assert_eq!(seen(""), ["А", "Б", "В"]);
        assert_eq!(seen("Г"), ["Г"]);
    }
}
