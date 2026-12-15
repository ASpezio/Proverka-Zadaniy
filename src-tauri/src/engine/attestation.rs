//! Условия аттестации применяются к фактам журнала, не меняя ни оценок, ни состав группы.
//! Чтение и выгрузка не фиксируют долги; контрольная точка пишется только при изменениях.
use super::{core::Core, journal::Journal, json::Json};
use std::sync::Arc;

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
        })
    {
        return Err("Выберите один или два семестра".into());
    }
    if terms.len() == 2 && terms[0].get("semester") == terms[1].get("semester") {
        return Err("Для двух семестров выберите разные периоды".into());
    }
    for (field, allowed) in [
        ("score_mode", &["parts", "all", "final"][..]),
        ("course_mode", &["average", "last"]),
        ("test_requirement", &["always", "except_auto", "optional"]),
        ("cheating", &["all", "retake", "ignore"]),
        ("attendance_mode", &["subject", "group"]),
    ] {
        let x = rule.get(field);
        if !x.is_null() && x.as_str().is_none_or(|v| !allowed.contains(&v)) {
            return Err(bad.into());
        }
    }
    for field in ["require_all", "round_grade", "cumulative"] {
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
fn match_history(row: &Json, student: &str, subject: &str, semester: &str, year: &str) -> bool {
    key(row, "student") == student
        && key(row, "subject") == subject
        && key(row, "semester") == semester
        && key(row, "academic_year") == year
}

/// Учитываем только отмеченные, проведённые занятия. Для старых журналов без привязки
/// допускается однозначное совпадение по выданным темам или единственный предмет группы.
fn attendance(
    group: &Json,
    student: &Json,
    rule: &Json,
    subject: &str,
    terms: &[Json],
) -> (Option<f64>, usize, usize, usize) {
    let lessons = group.get("lessons").as_arr();
    let mode = key(group, "att_excused_mode");
    let relevant = |l: &Json| {
        rule.get("attendance_mode").as_str() == Some("group")
            || l.get("subjects")
                .as_arr()
                .iter()
                .any(|s| s.as_str() == Some(subject))
    };
    let (mut present, mut total, mut unknown) = (0, 0, 0);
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
        // Пара без единой отметки ещё не проведена. Неполные данные по
        // конкретному студенту не считаются прогулом, но не дают автомат.
        if !closed && mark.is_empty() && l.get("recorded").bool_or(false) {
            unknown += 1;
        }
        if !closed && (mark.is_empty() || (mark == "у" && mode == "skip")) {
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
    )
}
fn final_code<'a>(group: &'a Json, subject: &str, term: &Json) -> Option<&'a str> {
    let requested = key(term, "test_code");
    let mut codes = group.get("topics").as_arr().iter().filter(|t| {
        key(t, "subject") == subject
            && t.get("semester") == term.get("semester")
            && if requested.is_empty() {
                key(t, "kind") == "exam"
            } else {
                matches!(key(t, "kind"), "test" | "exam") && key(t, "code") == requested
            }
    });
    let code = key(codes.next()?, "code");
    codes.next().is_none().then_some(code)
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
        let codes: Vec<_> = relevant
            .iter()
            .filter_map(|t| final_code(group, subject, t))
            .collect();
        let selected = final_code(group, subject, term);
        let code = selected.unwrap_or_else(|| key(term, "test_code"));
        let cells = student.get("cells");
        let final_cell = selected.map(|c| cells.get(c)).unwrap_or(&Json::Null);
        let test = final_cell.get("raw").as_f64();
        let mut stale = final_cell.get("stale_grade").bool_or(false);
        let mut works = Marks::default();
        let mut tests = Marks::default();
        let mut ordinary = Marks::default();
        let mut debts = Vec::new();
        let mut pending = Vec::new();
        let mut current_data = test.is_some();
        let accepted = rule.get("accepted_min").f64_or(2.5);
        for t in group.get("topics").as_arr().iter().filter(|t| {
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
            let grade = entry.get("grade").as_f64();
            let flagged =
                entry.get("rule_debt").bool_or(false) || entry.get("viol_debt").bool_or(false);
            stale |= entry.get("stale_grade").bool_or(false);
            if key(t, "semester") == semester && grade.is_some() {
                current_data = true
            }
            if flagged
                || (!t.get("no_debt").bool_or(false)
                    && grade.map_or(t.get("due").bool_or(false), |x| x + 1e-9 < accepted))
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
        let (pct, visited, held, unknown) = attendance(group, student, rule, subject, relevant);
        let avg = ordinary.mean();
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
        let cheated = cheating != "ignore" && (confirmed || marker("cheated"));
        let retake = cheated
            && (confirmed
                || test.is_none()
                || test.is_some_and(|x| x + 1e-9 < rule.get("test_min").f64_or(2.5)));
        let locked = marker("locked");
        let strict = (rule.get("require_all").bool_or(true) && (locked || at_limit))
            || (cheated && cheating == "all");
        let required_att = rule.get("auto_attendance").f64_or(100.);
        let eligible = term.get("auto").bool_or(true)
            && !cheated
            && !stale
            && current_data
            && !at_limit
            && (!strict || (n == 0 && pending.is_empty()))
            && n <= rule.get("auto_debts").i64_or(0) as usize
            && avg.is_some_and(|v| v + 1e-9 >= rule.get("auto_average").f64_or(4.3))
            && (required_att <= 0.0
                || (unknown == 0 && pct.is_some_and(|v| v + 1e-9 >= required_att)));
        let exempt = match key(rule, "test_requirement") {
            "optional" => true,
            "except_auto" => eligible,
            _ => false,
        } && !cheated;
        let failed = test.is_some_and(|x| x + 1e-9 < rule.get("test_min").f64_or(2.5));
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
        let credit = key(rule, "kind") == "credit";
        let (status, reason) = if stale {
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
        } else if !exempt && (test.is_none() || failed) {
            (
                "test",
                format!(
                    "Нужна оценка за итоговый тест от {}",
                    rule.get("test_min").f64_or(2.5)
                ),
            )
        } else if !current_data || (!credit && numeric.is_none()) {
            ("pending", "Нет результатов за этот семестр".into())
        } else if eligible {
            ("auto", "Условия автомата выполнены".into())
        } else {
            ("passed", "Условия семестра выполнены".into())
        };
        let passed = matches!(status, "auto" | "passed");
        let result = if !passed {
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
            .with("eligible", eligible)
            .with("test_code", code)
            .with("test_grade", test)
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
            .with("retake", retake)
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

pub(super) fn attach(
    view: &mut Json,
    source: Option<&Json>,
    j: &Journal,
    rules: &Json,
    filter: &Json,
) {
    let chosen = key(filter, "subject");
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
            .collect();
        let mut results = std::collections::BTreeMap::new();
        for student in original.get("students").as_arr() {
            let list = rules
                .as_obj()
                .iter()
                .filter(|(subject, _)| {
                    if chosen.is_empty() {
                        subjects.contains(subject.as_str())
                    } else {
                        subject == chosen
                    }
                })
                .map(|(subject, rule)| {
                    Course {
                        group: original,
                        student,
                        history,
                        subject,
                        rule,
                    }
                    .result()
                })
                .collect::<Vec<_>>();
            results.insert(student.get("name").str_or(""), list);
        }
        if let Some(Json::Arr(students)) = group.get_mut("students") {
            for student in students {
                let list = results.remove(key(student, "name")).unwrap_or_default();
                if list.len() == 1 {
                    student.set("attestation", list[0].clone())
                }
                student.set("attestations", Json::Arr(list));
            }
        }
    }
}

/// Фиксируем обязательство закрыть все долги при попытке сдачи итогового теста
/// или по команде преподавателя. Создание пустых столбцов само по себе — не аттестация.
pub(super) fn remember(
    core: &Arc<Core>,
    view: &Json,
    manual: Option<&Json>,
) -> Result<bool, String> {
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
                let require_all = view
                    .get("attestation_rules")
                    .get(subject)
                    .get("require_all")
                    .bool_or(true);
                for t in a.get("semesters").as_arr() {
                    let sem = key(t, "semester");
                    if manual.is_some_and(|p| key(p, "semester") != sem) {
                        continue;
                    }
                    let reset = manual.is_some_and(|p| p.get("reset").bool_or(false));
                    let confirm = t.get("confirmed").bool_or(false);
                    let block = t.get("at_limit").bool_or(false)
                        && require_all
                        && (!t.get("test_grade").is_null() || manual.is_some());
                    if !(reset || confirm || block) {
                        continue;
                    }
                    if reset && confirm {
                        return Err("Сначала исправьте пометку списывания у итогового теста".into());
                    }
                    let data = j.attestation_history.entry(group.to_owned()).or_default();
                    let found = |r: &Json| match_history(r, name, subject, sem, year);
                    if reset {
                        let len = data.len();
                        data.retain(|r| !found(r));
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
                        for (k, v) in [("locked", block), ("cheated", confirm)] {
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
