//! Score used for the automatic-credit threshold only, never for a manual mark,
//! the numeric semester grade, or a student's recorded journal cells.
use super::{key, round, Course, Json, Marks};
use crate::engine::calc;
use std::collections::{HashMap, HashSet};

pub(super) fn valid_key(k: &str) -> bool {
    matches!(k, "avg" | "works" | "tests" | "balanced")
        || k.split_once(':').is_some_and(|(kind, name)| {
            matches!(kind, "calc" | "own" | "topic")
                && !name.trim().is_empty()
                && name.chars().count() <= 512
        })
}

pub(super) struct Score {
    pub label: String,
    pub value: Option<f64>,
    pub error: Option<String>,
}
impl Score {
    fn new(label: &str, value: Option<f64>) -> Self {
        Self {
            label: label.to_owned(),
            value,
            error: value
                .is_none()
                .then(|| format!("в столбце «{label}» нет оценки за выбранный период")),
        }
    }
    fn unavailable(label: &str, reason: &str) -> Self {
        Self {
            label: label.to_owned(),
            value: None,
            error: Some(reason.to_owned()),
        }
    }
}

/// All built-in sources use the score totals the evaluator has already gathered.
/// Reading a simple average should not scan/allocate a second topic map.
pub(super) fn standard(
    k: &str,
    pooled: Option<f64>,
    works: Option<f64>,
    tests: Option<f64>,
) -> Option<Score> {
    let journal_round = |v: f64| (v * 100.).round() / 100.;
    Some(match k {
        // Preserve the deployed behavior exactly for pre-existing rules.
        "avg" => Score::new("Средний", pooled.map(round)),
        "works" => Score::new("Средний по работам", works.map(journal_round)),
        "tests" => Score::new("Средний по тестам", tests.map(journal_round)),
        "balanced" => {
            // Identical to сред(работы; тесты): do not round the operands,
            // ignore empty categories, use the column's default two decimals.
            let mut categories = Marks::default();
            for v in [works, tests].into_iter().flatten() {
                categories.add(v);
            }
            Score::new(
                "Средний по работам и тестам",
                categories.mean().map(|x| calc::column_value(x, 2)),
            )
        }
        _ => return None,
    })
}

pub(super) fn resolve(
    source: &str,
    course: &Course<'_>,
    relevant: &[Json],
    finals: &[&str],
    (attendance_pct, visited, held, _, excused): (Option<f64>, usize, usize, usize, usize),
) -> Score {
    let g = course.group;
    let included: HashSet<_> = course
        .student
        .get("semester_result")
        .get("included")
        .as_arr()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    let mut tv = Vec::new();
    let mut violations = HashMap::new();
    let mut journal_debts = 0i64;
    let mut shown = HashMap::new();
    let (mut works, mut tests, mut pooled) = (Marks::default(), Marks::default(), Marks::default());
    // The full unfiltered journal is available here: intersect explicitly with
    // this subject and semester(s), never read an all-group calculated cell.
    // Semester-result columns and automatic yellow fives are outputs, not inputs.
    let topics = g.get("topics").as_arr();
    for t in topics.iter().filter(|t| {
        key(t, "subject") == course.subject
            && relevant
                .iter()
                .any(|r| r.get("semester") == t.get("semester"))
    }) {
        let c = key(t, "code");
        let kind = key(t, "kind");
        if kind == "exam" || finals.contains(&c) || t.get("attestation_final").bool_or(false) {
            continue;
        }
        journal_debts += course.student.get("debt_by_topic").get(c).i64_or(0);
        let cell = course.student.get("cells").get(c);
        // Never allow an out-of-date own/ordinary cell as a formula operand
        // (including 'ifblank' or a counter that could otherwise return zero).
        if cell.get("stale_grade").bool_or(false) {
            if source.strip_prefix("topic:") == Some(c) {
                let label = t
                    .get("code_label")
                    .as_str()
                    .filter(|l| !l.is_empty())
                    .unwrap_or(c);
                return Score::unavailable(
                    label,
                    &format!("оценка в столбце «{label}» устарела и требует проверки"),
                );
            }
            continue;
        }
        let grade = if (kind == "custom" || included.contains(c))
            && !cell.get("returned").bool_or(false)
            && cell.get("auto_test_grade").as_f64().is_none()
        {
            cell.get("grade").as_f64().filter(|v| v.is_finite())
        } else {
            None
        };
        let note = key(cell, "violation");
        if !note.is_empty() {
            violations.insert(calc::norm(c), note.to_owned());
        }
        tv.push((c.to_owned(), grade, kind.to_owned()));
        if kind != "custom" {
            if let Some(v) = grade {
                shown.insert(c, v);
                pooled.add(v);
                if kind == "test" {
                    tests.add(v);
                } else {
                    works.add(v);
                }
            }
        }
    }
    let journal_round = |v: f64| (v * 100.).round() / 100.;
    let (family, name) = source.split_once(':').unwrap_or(("", source));
    if let Some(list_key) = match family {
        "own" => Some("averages"),
        "calc" => Some("calcs"),
        _ => None,
    } {
        if g.get(list_key)
            .as_arr()
            .iter()
            .filter(|col| key(col, "name") == name)
            .count()
            > 1
        {
            return Score::unavailable(
                name,
                &format!("в группе несколько столбцов «{name}»; дайте им разные названия"),
            );
        }
    }
    let missing = || {
        Score::unavailable(name,
        &format!("столбец «{name}» не найден для этой группы, предмета и периода; выберите другой источник"))
    };
    if family == "topic" {
        let Some((_, v, _)) = tv.iter().find(|(code, _, _)| code == name) else {
            return missing();
        };
        let label = topics
            .iter()
            .find(|t| key(t, "code") == name)
            .map(|t| {
                t.get("code_label")
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(name)
            })
            .unwrap_or(name);
        return Score::new(label, *v);
    }
    let mut names = HashMap::new();
    for (n, v) in [
        ("все", pooled.mean()),
        ("средний", pooled.mean()),
        ("работы", works.mean()),
        ("тесты", tests.mean()),
        ("оценок", Some(pooled.n as f64)),
        ("сдано", Some(pooled.n as f64)),
        ("долги", Some(journal_debts as f64)),
        ("тем", Some(pooled.n as f64 + journal_debts as f64)),
        ("посещено", Some(visited as f64)),
        ("пропущено", Some(held.saturating_sub(visited) as f64)),
        ("занятий", Some(held as f64)),
        ("уважительных", Some(excused as f64)),
        ("посещаемость", attendance_pct),
    ] {
        names.insert(n.to_owned(), v);
    }
    for (n, grade) in [
        ("пятерки", 5.),
        ("четверки", 4.),
        ("тройки", 3.),
        ("двойки", 2.),
    ] {
        names.insert(
            n.to_owned(),
            Some(
                shown
                    .values()
                    .filter(|&&v| (v - grade).abs() < 1e-9)
                    .count() as f64,
            ),
        );
    }
    for (n, want) in [
        ("нарушения", ""),
        ("ии", "ai"),
        ("списано", "plagiarism"),
        ("нарушения_ии", "ai"),
        ("нарушения_списано", "plagiarism"),
    ] {
        names.insert(
            n.to_owned(),
            Some(
                violations
                    .values()
                    .filter(|v| want.is_empty() || v.as_str() == want)
                    .count() as f64,
            ),
        );
    }
    for avg in g.get("averages").as_arr() {
        let n = key(avg, "name");
        let mut result = Marks::default();
        for code in avg.get("codes").as_arr().iter().filter_map(Json::as_str) {
            if let Some(v) = shown.get(code) {
                result.add(*v);
            }
        }
        let value = result.mean().map(journal_round);
        if family == "own" && n == name {
            return Score::new(n, value);
        }
        names.insert(calc::norm(n), value);
    }
    if family != "calc" {
        return missing();
    }
    let mut ctx = calc::Ctx {
        topics: &tv,
        names,
        viol: violations,
    };
    for col in g.get("calcs").as_arr() {
        let n = key(col, "name");
        let res = calc::parse(key(col, "expr"))
            .and_then(|f| {
                f.check_score_scope(&ctx)?;
                f.eval(&ctx)
            })
            .map(|v| {
                v.map(|x| calc::column_value(x, col.get("digits").i64_or(2)))
                    .filter(|x| x.is_finite())
            });
        if n == name {
            return match res {
                Ok(v) => Score::new(n, v),
                Err(e) => Score::unavailable(
                    n,
                    &format!("столбец «{n}» нельзя использовать для автомата: {e}"),
                ),
            };
        }
        // A missing value of a valid previous formula is different from an
        // invalid/out-of-scope dependency. The latter must not become a zero.
        let k = calc::norm(n);
        match res {
            Ok(v) => {
                ctx.names.insert(k, v);
            }
            Err(_) => {
                ctx.names.remove(&k);
            }
        }
    }
    missing()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::json::parse;

    // Five works mean 4.27; one test 4.33. Including the test as just another
    // mark gives 4.28; giving works/tests equal weight gives 4.30 exactly.
    fn example() -> (Json, Json, Json) {
        let mut topics = Json::arr();
        let mut cells = Json::obj();
        let mut included = Vec::new();
        for (c, g, k, s, p) in [
            ("П1", 4.1, "work", "А", "I"),
            ("П2", 4.2, "work", "А", "I"),
            ("П3", 4.3, "work", "А", "I"),
            ("П4", 4.4, "work", "А", "I"),
            ("П5", 4.35, "work", "А", "I"),
            ("Т1", 4.33, "test", "А", "I"),
            ("П6", 2.0, "work", "А", "II"),
            ("Чужая", 5.0, "work", "Б", "I"),
            ("Свой", 4.75, "custom", "А", "I"),
            ("БП", 5.0, "work", "", "I"),
        ] {
            topics.push(
                Json::obj()
                    .with("code", c)
                    .with("code_label", c)
                    .with("subject", s)
                    .with("semester", p)
                    .with("kind", k),
            );
            cells.set(c, Json::obj().with("raw", g).with("grade", g));
            if k != "custom" {
                included.push(c.to_string());
            }
        }
        topics.push(
            Json::obj()
                .with("code", "Итог")
                .with("subject", "А")
                .with("semester", "I")
                .with("kind", "test"),
        );
        let group = Json::obj()
            .with("topics", topics)
            .with(
                "averages",
                parse(r#"[{"name":"Выборка","codes":["Т1","Чужая","П6","Итог"]}]"#).unwrap(),
            )
            .with(
                "calcs",
                parse(
                    r#"[
                {"name":"Поровну","expr":"сред(работы; тесты)","digits":2},
                {"name":"Чуть ниже","expr":"[Поровну] - 0,001","digits":3},
                {"name":"Чужие данные","expr":"если(1;5;Чужая)","digits":2},
                {"name":"Плохая ссылка","expr":"или0([Чужие данные];5)"},
                {"name":"Нарушения вне семестра","expr":"5 - нарушения(Чужая)"},
                {"name":"Нельзя по итогу","expr":"или0(Итог;5)"},
                {"name":"Свой числовой","expr":"[Свой]","digits":2}
            ]"#,
                )
                .unwrap(),
            );
        let student = Json::obj()
            .with("name", "С.")
            .with("cells", cells)
            .with("semester_result", Json::obj().with("included", included))
            .with("calc", Json::obj().with("Поровну", 1));
        let rule = parse(
            r#"{"kind":"credit","academic_year":"2026/2027","semesters":[
            {"semester":"I","test_code":"Итог"}, {"semester":"II"}],
            "auto_average":4.3,"auto_attendance":0,"accepted_min":2,"auto_final_five":true,
            "test_requirement":"except_auto"}"#,
        )
        .unwrap();
        (group, student, rule)
    }
    fn result(g: &Json, s: &Json, r: &Json, source: &str, term: usize, subj: &str) -> Json {
        let mut r = r.clone();
        let mut terms = r.get("semesters").as_arr().to_vec();
        if !source.is_empty() {
            terms[term].set("auto_source", source);
        }
        r.set("semesters", terms);
        super::super::validate(&r).unwrap();
        Course {
            group: g,
            student: s,
            history: &[],
            rule: &r,
            subject: subj,
        }
        .evaluate(term)
    }
    #[test]
    fn score_source_switches_only_the_gate_and_uses_actual_display_precision() {
        let (g, s, r) = example();
        for (source, v, pass) in [
            ("", 4.28, false),
            ("avg", 4.28, false),
            ("works", 4.27, false),
            ("tests", 4.33, true),
            ("balanced", 4.30, true),
            ("calc:Поровну", 4.30, true),
            ("calc:Чуть ниже", 4.299, false),
            ("own:Выборка", 4.33, true),
            ("topic:Т1", 4.33, true),
            ("topic:Свой", 4.75, true),
            ("calc:Свой числовой", 4.75, true),
        ] {
            let t = result(&g, &s, &r, source, 0, "А");
            assert_eq!(t.get("average").as_f64(), Some(4.28));
            assert_eq!(
                t.get("auto_source_value").as_f64(),
                Some(v),
                "{source}: {t:?}"
            );
            assert_eq!(t.get("eligible").as_bool(), Some(pass), "{source}");
            assert_eq!(t.get("auto_test_grade").as_f64(), pass.then_some(5.));
        }
        let named = result(&g, &s, &r, "own:Выборка", 0, "А");
        assert_eq!(key(&named, "auto_source_label"), "Выборка");
        assert_eq!(key(&named, "auto_source_error"), "");
    }
    #[test]
    fn score_source_never_falls_back_to_unscoped_or_invalid_marks() {
        let (g, s, r) = example();
        for source in [
            "calc:Отсутствует",
            "own:Удалено",
            "topic:П6",
            "topic:Итог",
            "topic:Чужая",
            "calc:Чужие данные",
            "calc:Плохая ссылка",
            "calc:Нарушения вне семестра",
            "calc:Нельзя по итогу",
        ] {
            let t = result(&g, &s, &r, source, 0, "А");
            assert_eq!(t.get("auto_source_value").as_f64(), None, "{source}");
            assert_eq!(t.get("eligible").as_bool(), Some(false));
            assert!(!key(&t, "auto_source_error").is_empty(), "{source}");
        }
        let mut changed = s.clone();
        changed.get_mut("cells").unwrap().set("Т1", Json::obj());
        assert_eq!(
            result(&g, &changed, &r, "tests", 0, "А")
                .get("auto_source_value")
                .as_f64(),
            None
        );
        assert_eq!(
            result(&g, &changed, &r, "balanced", 0, "А")
                .get("auto_source_value")
                .as_f64(),
            Some(4.27)
        );
        assert_eq!(
            result(&g, &changed, &r, "calc:Поровну", 0, "А")
                .get("auto_source_value")
                .as_f64(),
            Some(4.27)
        );
        assert_eq!(
            result(&g, &changed, &r, "own:Выборка", 0, "А")
                .get("auto_source_value")
                .as_f64(),
            None
        );
        let mut changed = s.clone();
        changed
            .get_mut("cells")
            .unwrap()
            .get_mut("Свой")
            .unwrap()
            .set("stale_grade", true);
        assert!(result(&g, &changed, &r, "calc:Свой числовой", 0, "А")
            .get("auto_source_value")
            .is_null());
        for v in [
            Json::from("foo"),
            Json::from("calc:"),
            Json::from("calc:  "),
            Json::from(1),
        ] {
            assert!(super::super::validate(&r.clone().with(
                "semesters",
                vec![Json::obj().with("semester", "I").with("auto_source", v)]
            ))
            .is_err());
        }
    }
    #[test]
    fn score_source_formula_uses_only_debt_and_attendance_of_the_selected_window() {
        let (g, s, r) = example();
        let g=g.with("att_excused_mode","skip").with("lessons",parse(r#"[
            {"semester":"I","subjects":["А"],"held":true,"date":"1"},
            {"semester":"I","subjects":["А"],"held":true,"date":"2"},
            {"semester":"I","subjects":["А"],"held":true,"date":"3"},
            {"semester":"II","subjects":["А"],"held":true,"date":"4"},
            {"semester":"I","subjects":["Б"],"held":true,"date":"5"}]"#).unwrap())
            .with("calcs",parse(r#"[{"name":"Индикатор","expr":"если(долги = 2; 1; 0) + если(тем = 8;1;0) + если(посещаемость=50;1;0) + если(уважительных=1;1;0) + если(пропущено=1;1;0)"}]"#).unwrap());
        let s = s
            .with(
                "att",
                parse(r#"{"1":"+","2":"у","3":"н","4":"+","5":"+"}"#).unwrap(),
            )
            .with(
                "debt_by_topic",
                parse(r#"{"П1":1,"П2":1,"Чужая":1,"П6":1,"Итог":1}"#).unwrap(),
            );
        let t = result(&g, &s, &r, "calc:Индикатор", 0, "А");
        assert_eq!(t.get("auto_source_value").as_f64(), Some(5.), "{t:?}");
        assert_eq!(t.get("attendance").as_f64(), Some(50.));
    }
    #[test]
    fn score_source_respects_semester_subject_and_other_auto_conditions() {
        let (g, s, r) = example();
        assert_eq!(
            result(&g, &s, &r, "balanced", 1, "А")
                .get("auto_source_value")
                .as_f64(),
            Some(2.)
        );
        assert_eq!(
            result(
                &g,
                &s,
                &r.clone().with("cumulative", true),
                "calc:Поровну",
                1,
                "А"
            )
            .get("auto_source_value")
            .as_f64(),
            Some(4.11)
        );
        assert_eq!(
            result(&g, &s, &r, "balanced", 0, "")
                .get("auto_source_value")
                .as_f64(),
            Some(5.)
        );
        let att = result(
            &g,
            &s,
            &r.clone().with("auto_attendance", 100),
            "balanced",
            0,
            "А",
        );
        assert!(
            !att.get("eligible").bool_or(true) && key(&att, "auto_reason").contains("посещаемость")
        );
        let debt = result(
            &g,
            &s,
            &r.clone().with("accepted_min", 4.2),
            "tests",
            0,
            "А",
        );
        assert!(
            !debt.get("eligible").bool_or(true) && key(&debt, "auto_reason").contains("долгов")
        );
    }
}
