//! Профиль пробелов и матрица компетенций. В журнал не переносим цитаты и комментарии модели.
use super::{
    core::Core,
    evidence,
    json::Json,
    report::{self, Block},
    text, vault,
};
use std::collections::{BTreeMap, BTreeSet};

pub fn codes(input: &Json) -> Vec<String> {
    let mut list=Vec::new();
    for row in input.str_list(){
        for entry in row.split([',',';']){
            let mut words=entry.split_whitespace().peekable();
            while let Some(word)=words.next(){
                let mut code=word.to_uppercase().replace(['–','—','‑','−'],"-");
                if matches!(code.as_str(),"ОК"|"ПК"|"ОПК"|"УК") && words.peek().is_some_and(|s|s.starts_with(|c:char|c.is_ascii_digit())){
                    code.push(' ');
                    code.push_str(words.next().unwrap());
                }
                if code.len()<=80 && code.chars().all(|c|c.is_alphanumeric() || matches!(c,'-'|'.'|'_'|' ')){list.push(code)}
            }
        }
    }
    list.into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub fn snapshot(llm: &Json, title: &str, code: &str) -> Json {
    let mut gaps = BTreeSet::new();
    for e in llm
        .get("error_details")
        .as_arr()
        .iter()
        .filter(|e| !evidence::rejected(e))
    {
        let kind = e.get("type").as_str().unwrap_or("");
        if !evidence::TYPES.contains(&kind) || kind == "следы ИИ" {
            continue;
        }
        let topic = [
            e.get("topic").as_str().unwrap_or(""),
            e.get("criterion").as_str().unwrap_or(""),
            title,
            code,
        ]
        .into_iter()
        .find(|t| !t.trim().is_empty())
        .unwrap_or("Общее");
        gaps.insert((
            text::clip(&topic.split_whitespace().collect::<Vec<_>>().join(" "), 100),
            kind,
        ));
    }
    let mut scores = vec![];
    for c in llm
        .get("rubric")
        .as_arr()
        .iter()
        .filter(|c| !evidence::rejected(c))
    {
        let Some(points) = c.get("points").as_f64() else {
            continue;
        };
        let max = c.get("max").f64_or(0.0);
        if max > 0.0 && max.is_finite() && (0.0..=max).contains(&points) {
            for id in codes(c.get("competencies")) {
                scores.push(
                    Json::obj()
                        .with("code", id)
                        .with("criterion", text::clip(c.get("name").as_str().unwrap_or("").trim(), 300))
                        .with("points", points)
                        .with("max", max),
                );
            }
        }
    }
    if gaps.is_empty() && scores.is_empty() {
        return Json::Null;
    }
    Json::obj().with("scores", scores).with(
        "gaps",
        gaps.into_iter()
            .map(|(topic, kind)| Json::obj().with("topic", topic).with("kind", kind))
            .collect::<Vec<_>>(),
    )
}

#[derive(Default)]
struct Gap {
    label: String,
    kinds: BTreeSet<String>,
    works: BTreeSet<String>,
}

#[derive(Default)]
struct Profile {
    gaps: BTreeMap<String, Gap>,
    scores: BTreeMap<String, (f64, f64)>,
    // Старые строки не отличали критерий от оценки за ПР. Никогда не
    // примешиваем эти проценты к баллам подтверждённых критериев.
    archive: BTreeMap<String, (f64, f64)>,
    evidence: Vec<Json>,
}

impl Profile {
    fn add(&mut self, work: &str, learning: &Json) {
        let label = learning.get("work_label").as_str().unwrap_or(work);
        for g in learning.get("gaps").as_arr() {
            let topic = g.get("topic").str_or("");
            let gap = self
                .gaps
                .entry(topic.to_lowercase().replace('ё', "е"))
                .or_default();
            gap.label = topic;
            gap.works.insert(work.to_owned());
            gap.kinds.insert(g.get("kind").str_or(""));
        }
        for c in learning.get("scores").as_arr() {
            let code = c.get("code").str_or("");
            let Some(points) = c.get("points").as_f64() else { continue };
            let max = c.get("max").f64_or(0.0);
            if code.is_empty() || max <= 0.0 || !max.is_finite() || !(0.0..=max).contains(&points) {
                continue;
            }
            let criterion = c.get("criterion").str_or("");
            let mut v = self.scores.entry(code.clone()).or_default();
            if criterion.trim().is_empty() {
                v = self.archive.entry(code.clone()).or_default();
            }
            v.0 += points;
            v.1 += max;
            self.evidence.push(Json::obj().with("work", label).with("code", code)
                .with("criterion", criterion).with("points", points).with("max", max));
        }
        for code in learning.get("linked").str_list() {
            self.scores.entry(code.clone()).or_default();
            self.evidence.push(Json::obj().with("work", label).with("code", code));
        }
    }
    fn row(self, name: &str, codes: &[String]) -> Json {
        let mut gaps = self.gaps.into_values().collect::<Vec<_>>();
        gaps.sort_by_key(|g| std::cmp::Reverse(g.works.len()));
        let gaps = gaps
            .into_iter()
            .map(|g| {
                Json::obj()
                    .with("topic", g.label)
                    .with("kinds", g.kinds.into_iter().collect::<Vec<_>>())
                    .with("works", g.works.into_iter().collect::<Vec<_>>())
            })
            .collect::<Vec<_>>();
        let cells = codes
            .iter()
            .map(|id| {
                let Some(&(pts, max)) = self.scores.get(id) else {
                    return Json::Null;
                };
                let archived = max <= 0.0;
                let (pts, max) = if archived {
                    let Some(&v) = self.archive.get(id) else { return Json::Null };
                    v
                } else {
                    (pts, max)
                };
                Json::obj()
                    .with("archived", archived)
                    .with("points", pts)
                    .with("max", max)
                    .with("pct", (1000.0 * pts / max).round() / 10.0)
            })
            .collect::<Vec<_>>();
        Json::obj()
            .with("name", name)
            .with("gaps", gaps)
            .with("evidence", self.evidence)
            .with("cells", cells)
    }
}

fn matrix(group: &str, students: BTreeMap<String, Profile>) -> Json {
    let mut total = Profile::default();
    for s in students.values() {
        for (code, (pts, max)) in &s.archive {
            let v = total.archive.entry(code.clone()).or_default();
            v.0 += pts;
            v.1 += max;
        }
        for (code, (pts, max)) in &s.scores {
            let v = total.scores.entry(code.clone()).or_default();
            v.0 += pts;
            v.1 += max;
        }
    }
    let codes = total.scores.keys().cloned().collect::<Vec<_>>();
    let rows = students
        .into_iter()
        .map(|(name, s)| s.row(&name, &codes))
        .collect::<Vec<_>>();
    Json::obj()
        .with("group", group)
        .with("rows", rows)
        .with("total", total.row("Группа", &codes))
        .with("codes", codes)
}

fn work_label(code: &str, file: &str, term: &str) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or("");
    [code, term, name].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn from_journal(view: &Json, p: &Json) -> Result<Json, String> {
    let group = p.get("group").str_or("");
    let g = view
        .get("groups")
        .as_arr()
        .iter()
        .find(|g| g.get("name").as_str() == Some(&group))
        .ok_or("Группа не найдена в журнале")?;
    let terms = g.get("topics").as_arr().iter()
        .map(|t| (t.get("code").str_or(""), t.get("semester").str_or("")))
        .collect::<BTreeMap<_,_>>();
    let mut students = BTreeMap::new();
    for s in g.get("students").as_arr() {
        let mut profile = Profile::default();
        for (code, cell) in s.get("cells").as_obj() {
            let label = work_label(code, &cell.get("file").str_or(""), terms.get(code).map_or("", String::as_str));
            profile.add(code, &cell.get("learning").clone().with("work_label", label));
        }
        students.insert(s.get("name").str_or(""), profile);
    }
    Ok(matrix(&group, students))
}

/// Ведомость работает и до записи в журнал. Учитываем только видимые строки выбранной группы.
pub fn from_works(core: &Core, p: &Json) -> Json {
    let group = p.get("group").str_or("");
    let ids = p.get("ids").str_list().into_iter().collect::<BTreeSet<_>>();
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut students = BTreeMap::<String, Profile>::new();
    for w in &ws.works {
        let g = if w.group.trim().is_empty() {
            "Без группы"
        } else {
            w.group.as_str()
        };
        if g != group || !ids.contains(&w.id) {
            continue;
        }
        let set = core.set_for_work(&ws, w);
        let code = set.map(|s| s.code.as_str()).unwrap_or(if w.free_check() { super::core::FREE_LABEL } else { "Работа" });
        let title = set.map(|s| s.title.as_str()).unwrap_or("");
        let learning = ws
            .outcomes
            .get(&w.id)
            .filter(|o| o.final_grade().is_some())
            .map(|o| super::curriculum::learning(core,set,o,title,code))
            .unwrap_or_default().with("work_label", work_label(code, &w.name, &w.semester));
        for student in core.authors(&ws, w).0 {
            students.entry(student).or_default().add(code, &learning);
        }
    }
    matrix(&group, students)
}

fn document(data: &Json, p: &Json) -> Result<Vec<u8>, String> {
    let codes = data.get("codes").str_list();
    if codes.is_empty() {
        return Err("Нет баллов по компетенциям для экспорта".into());
    }
    let mut title = format!(
        "Матрица сформированности компетенций ФГОС · {}",
        data.get("group").str_or("")
    );
    for key in ["f_subject", "f_semester"] {
        if let Some(s) = p.get(key).as_str().filter(|s| !s.is_empty()) {
            title.push_str(&format!(" · {}", s));
        }
    }
    title.push_str(if p.get("ids").as_arr().is_empty() {
        " · журнал"
    } else {
        " · выборка ведомости"
    });
    let note = "Баллы по связанным критериям, % от максимума. Прочерк — нет данных. Архив: критерий не сохранён, освоение не подтверждено; в новые суммы не входит.";
    let mut heads = vec!["Студент".to_owned()];
    heads.extend(codes);
    let rows = data
        .get("rows")
        .as_arr()
        .iter()
        .chain([data.get("total")])
        .map(|s| {
            let mut row = vec![s.get("name").str_or("")];
            row.extend(
                s.get("cells")
                    .as_arr()
                    .iter()
                    .map(|c| match c.get("pct").as_f64() {
                        Some(v) => format!("{}{} %", if c.get("archived").bool_or(false) { "архив: " } else { "" }, v.to_string().replace('.', ",")),
                        None => "—".into(),
                    }),
            );
            row
        })
        .collect::<Vec<_>>();
    match p.get("format").as_str() {
        Some("xlsx") => {
            let mut widths = vec![16; heads.len()];
            widths[0] = 38;
            Ok(report::xlsx_table_ex(
                "Компетенции",
                &format!("{title}. {note}"),
                &heads,
                &rows,
                &widths,
                &[],
                1,
            ))
        }
        Some("docx") => {
            let mut blocks = vec![Block::Title(title.clone()), Block::Para(note.into())];
            for chunk in (1..heads.len()).collect::<Vec<_>>().chunks(7) {
                let cols = std::iter::once(0)
                    .chain(chunk.iter().copied())
                    .collect::<Vec<_>>();
                let mut widths = vec![11000 / chunk.len() as u32; cols.len()];
                widths[0] = 3600;
                blocks.push(Block::Table {
                    heads: cols.iter().map(|&i| heads[i].clone()).collect(),
                    widths,
                    rows: rows
                        .iter()
                        .map(|r| {
                            cols.iter()
                                .map(|&i| (r[i].clone(), String::new()))
                                .collect()
                        })
                        .collect(),
                });
            }
            Ok(report::docx_blocks(&title, &blocks, true))
        }
        _ => Err("Выберите формат Excel или Word".into()),
    }
}

pub fn export(data: &Json, p: &Json) -> Result<Json, String> {
    let path = p.get("path").str_or("");
    let bytes = document(data, p)?;
    vault::write_atomic(std::path::Path::new(&path), &bytes)
        .map_err(|e| format!("Не удалось сохранить матрицу: {e}"))?;
    Ok(Json::obj().with("path", path))
}

#[cfg(test)]
mod tests {
    use super::super::{core::Rubric, docx, json::parse};
    use super::*;

    #[test]
    fn rubric_evidence_and_competencies_are_teacher_bound() {
        let rub=Rubric::from_json(&parse(r#"{"items":[{"name":"Сумма","max":4,"competencies":"ук-1; УК-1, ПК‑3"},{"name":"Разность","max":2,"competencies":["ОПК-2"]}]}"#).unwrap());
        let reply=parse(r#"{"grade":3,"rubric":[
          {"name":"Сумма","points":3,"quote":"три плюс два","confidence":0.83,"competencies":["ПК-9"]},
          {"name":"Разность","points":1,"quote":"несуществующая цитата","confidence":1.1}],
          "errors":[{"description":"Сложение","type":"вычислительная","topic":"Дроби","quote":"три плюс два"},
          {"description":"Вычитание","type":"логическая","topic":"Прямая","quote":"не было таких слов"}]}"#).unwrap();
        let mut llm = evidence::prepare("Три плюс два", &reply, false);
        assert!(rub.apply(&mut llm, false));
        let r = llm.get("rubric").as_arr();
        assert_eq!(r[0].get("quote").str_or(""), "три плюс два");
        assert_eq!(r[0].get("confidence").as_f64(), Some(0.83));
        assert!(r[1].get("confidence").is_null() && evidence::rejected(&r[1]));
        let d = snapshot(&llm, "", "ПР1");
        assert_eq!(d.get("scores").as_arr().len(), 2);
        assert_eq!(d.get("gaps").as_arr().len(), 1);
        for bad in ["ПК-9", "ОПК-2", "Прямая", "три плюс два"] {
            assert!(!d.to_string().contains(bad));
        }
    }

    #[test]
    fn group_totals_distinguish_missing_and_zero_and_export() {
        let d=parse(r#"{"scores":[{"code":"УК-1","points":3,"max":4}],"gaps":[{"topic":"Дроби","kind":"логическая"},{"topic":"дроби","kind":"вычислительная"}]}"#).unwrap();
        let mut a = Profile::default();
        a.add("ПР1", &d);
        a.add(
            "ПР2",
            &parse(r#"{"gaps":[{"topic":"ДРОБИ","kind":"логическая"}]}"#).unwrap(),
        );
        let mut b = Profile::default();
        b.add(
            "ПР1",
            &parse(r#"{"scores":[{"code":"УК-1","points":0,"max":2}]}"#).unwrap(),
        );
        let m = matrix(
            "Тест",
            BTreeMap::from([
                ("Лесовиков".into(), a),
                ("Пряничков".into(), b),
                ("Ягодкина".into(), Profile::default()),
            ]),
        );
        assert_eq!(
            m.get("total").get("cells").idx(0).get("pct").as_f64(),
            Some(50.0)
        );
        let rows = m.get("rows").as_arr();
        assert_eq!(rows[0].get("gaps").idx(0).get("works").as_arr().len(), 2);
        assert_eq!(rows[1].get("cells").idx(0).get("pct").as_f64(), Some(0.0));
        assert!(rows[2].get("cells").idx(0).is_null());
        for ext in ["docx", "xlsx"] {
            let bytes = document(&m, &Json::obj().with("format", ext)).unwrap();
            let text = docx::extract(&format!("ФГОС.{ext}"), &bytes).visible();
            assert!(
                text.contains("УК-1") && text.contains("50 %") && text.contains("Лесовиков"),
                "{text}"
            );
        }
    }
    #[test]
    fn journal_keeps_filtered_learning_after_reload_and_manual_grade() {
        use super::super::{
            api,
            http::StdHttp,
            journal::{Entry, Journal},
        };
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pv-learning-{}", std::process::id()));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let p = Json::obj()
            .with("group", "Т-1")
            .with("f_subject", "Алгебра");
        {
            let mut j = core.journal.lock().unwrap();
            j.ensure_group("Т-1");
            for (code, sub, points) in [
                ("ПР1", "Алгебра", 1),
                ("ПР2", "Алгебра", 2),
                ("ПР3", "Алгоритмы", 0),
            ] {
                j.touch_topic("Т-1", code, "", code, sub);
                let learning = Json::obj()
                    .with(
                        "scores",
                        vec![Json::obj()
                            .with("code", "УК-1")
                            .with("points", points)
                            .with("max", 2)],
                    )
                    .with(
                        "gaps",
                        vec![Json::obj()
                            .with("topic", "Дроби")
                            .with("kind", "логическая")],
                    );
                let e = Entry {
                    group: "Т-1".into(),
                    code: code.into(),
                    student: "Лесовиков".into(),
                    grade: Some(4.),
                    learning,
                    ..Default::default()
                };
                j.upsert(e.clone());
                j.upsert(e);
            }
            j.save().unwrap();
            *j = Journal::try_load(&dir).unwrap();
        }
        let edit = p
            .clone()
            .with("student", "Лесовиков")
            .with("code", "ПР1")
            .with("grade", 5);
        api::dispatch(&core, "journal_set", &edit.to_string()).unwrap();
        let data = parse(&api::dispatch(&core, "learning", &p.to_string()).unwrap()).unwrap();
        let student = data.get("rows").idx(0);
        assert_eq!(
            student.get("gaps").idx(0).get("works").str_list(),
            ["ПР1", "ПР2"]
        );
        assert_eq!(student.get("cells").idx(0).get("pct").as_f64(), Some(75.0));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn matrix_distinguishes_tagged_rubrics_archive_and_rpd_only() {
        let mut student = Profile::default();
        student.add("ПР-2", &snapshot(&parse(r#"{"rubric":[
            {"name":"Формула","competencies":["УК-1"],"points":1,"max":4},
            {"name":"Не подтверждено","competencies":["ПК-2"],"points":4,"max":4,"hallucinated":true}]}"#).unwrap(), "", "ПР-2"));
        student.add("ПР-3", &parse(r#"{"scores":[{"code":"УК-1","points":1,"max":1}],"linked":["ПК-2"]}"#).unwrap());
        let m = matrix("Т", BTreeMap::from([("Лесовиков".to_owned(),student)]));
        assert_eq!(m.get("codes").str_list(), ["ПК-2", "УК-1"]);
        let s = m.get("rows").idx(0);
        assert_eq!(s.get("evidence").idx(0).get("work").str_or(""),"ПР-2");
        assert_eq!(s.get("evidence").idx(0).get("criterion").str_or(""),"Формула");
        for r in [s,m.get("total")] {
            assert!(r.get("cells").idx(0).is_null());
            assert_eq!(r.get("cells").idx(1).get("pct").as_f64(),Some(25.0));
            assert!(!r.get("cells").idx(1).get("archived").bool_or(true));
        }
    }

    #[test]
    fn semester_explains_same_weights_debts_and_scope_as_the_journal() {
        use super::super::{api, http::StdHttp, journal::{Entry, Topic}};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pv-result-{}",std::process::id()));
        let core = Core::new(dir.clone(),Arc::new(StdHttp),Arc::new(|_,_|{}));
        core.settings.lock().unwrap().set("journal_opts",parse(r#"{"tests_min2":true,"viol_debt":"all","viol_debt_grade":"drop"}"#).unwrap());
        {
            let mut j = core.journal.lock().unwrap();
            j.ensure_group("Т-1");
            for (code,kind,grade,sem,viol) in [
                ("ПР1","work",5.0,"I",""), ("Тест","test",1.0,"I",""),
                ("ПР2","work",4.0,"I","plagiarism"), ("Зачёт","exam",5.0,"I",""),
                ("Заметки","custom",6.0,"I",""), ("ПР3","work",3.0,"II","")
            ] {
                j.set_topic("Т-1",code,Topic{kind:kind.into(),semester:sem.into(),..Default::default()});
                j.upsert(Entry{group:"Т-1".into(),student:"Лесовиков".into(),code:code.into(),grade:Some(grade),violation:viol.into(),..Default::default()});
            }
        }
        let params=Json::obj().with("f_semester","I");
        let student = |p:&Json| api::journal_view(&core,p).get("groups").idx(0).get("students").idx(0).clone();
        let row=student(&params);
        let result=row.get("semester_result");
        assert_eq!(result.get("count").as_f64(),Some(2.0));
        assert_eq!(result.get("sum").as_f64(),Some(7.0));
        assert_eq!(row.get("avg").as_f64(),Some(3.5));
        assert_eq!(result.get("grade").as_str(),Some("4"));
        assert_eq!(student(&params.clone().with("final_round","0.6")).get("semester_result").get("grade").as_str(),Some("3"));
        assert_eq!(student(&params.with("final_na",true)).get("semester_result").get("grade").as_str(),Some("н/а"));
        std::fs::remove_dir_all(dir).unwrap();
    }

}

pub fn bloom(level: &str, focus: &str) -> &'static str {
    let s = focus.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let auto = if has(&["поиск ошиб", "готовом решен", "отлад", "диагност", "анализ ошиб"])
    {
        4
    } else if has(&["код", "вычисл", "расч", "sql", "формул", "программ"]) {
        3
    } else if has(&["путаниц", "поняти", "логическ", "различ"]) {
        2
    } else if has(&["термин", "определен", "определён", "фактическ"]) {
        1
    } else {
        3
    };
    match level.parse::<u8>().unwrap_or(auto) {
        1 => "Знание — воспроизвести определение и назвать термины",
        2 => "Понимание — объяснить своими словами и различить близкие понятия на примере",
        4 => "Анализ — дать готовое решение с ошибкой, попросить найти, объяснить и исправить её",
        _ => "Применение — решить новую практическую задачу с расчётом, кодом или запросом по теме",
    }
}
#[test]
fn bloom_levels() {
    for (s, n) in [
        ("терминология", "Знание"),
        ("путаница понятий", "Понимание"),
        ("SQL", "Применение"),
        ("поиск ошибок в коде", "Анализ"),
    ] {
        assert!(bloom("auto", s).starts_with(n))
    }
    assert!(bloom("1", "SQL").starts_with("Знание"));
}

#[test]
fn spaced_spo_codes_stay_intact(){
    assert_eq!(codes(&Json::from("ОК 01, ПК 1.4 ОПК-6")),vec!["ОК 01","ОПК-6","ПК 1.4"]);
}
