//! Общая разметка предпросмотра, печатной ведомости и книги Excel.
use super::{journal_view, Core, JSheet, Json};
use crate::engine::{
    crypto, pedagogy,
    report::{self, Block, XBlock, XPage},
};
use std::sync::Arc;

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
        let mut sh = JSheet {
            title: format!("Компетенции · {}", name),
            heads: vec!["Результаты обучения".into()],
            wx: vec![34],
            wd: vec![3400],
            frozen: 1,
            ..Default::default()
        };
        if codes.is_empty() {
            sh.legend = "В выбранных работах нет оценённых компетенций".into();
        } else {
            sh.legend = "Баллы по критериям, % · пусто — нет данных · архив — без подтверждения критерием".into();
            for c in codes {
                sh.heads.push(c);
                sh.wx.push(15);
                sh.wd.push(1300);
            }
            for s in m.get("rows").as_arr().iter().chain([m.get("total")]) {
                let mut row = vec![s.get("name").str_or("")];
                row.extend(s.get("cells").as_arr().iter().map(|x| {
                    x.get("pct")
                        .as_f64()
                        .map(|n| format!("{}{}", if x.get("archived").bool_or(false) { "архив: " } else { "" }, n.to_string().replace('.', ",")))
                        .unwrap_or_default()
                }));
                sh.fills.push(vec![
                    if std::ptr::eq(s, m.get("total")) {
                        "HEAD".into()
                    } else {
                        String::new()
                    };
                    row.len()
                ]);
                sh.rows.push(row);
            }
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
                    rn += if i == 0 { 2 } else { 3 };
                    let mut formulas = Json::obj();
                    for ((r, c), v) in &b.formulas {
                        formulas.set(
                            &format!("{r}:{c}"),
                            v.replace('@', &(rn + r + 1).to_string()),
                        );
                    }
                    rn += b.rows.len();
                    Json::obj()
                        .with("title", &b.title)
                        .with("heads", b.heads.as_slice())
                        .with("rows", matrix(&b.rows))
                        .with("fills", matrix(&b.fills))
                        .with("formulas", formulas)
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

pub(super) fn block(sh: &JSheet, meta: &str) -> XBlock {
    let mut title = format!("{}\n{}", sh.title, meta);
    if !sh.legend.is_empty() {
        title.push_str(&format!("\n{}", sh.legend));
    }
    XBlock {
        title,
        heads: sh.heads.clone(),
        rows: sh.rows.clone(),
        fills: sh.fills.clone(),
        formulas: sh.formulas.clone(),
    }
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
            let budget = 24usize.saturating_sub(lines(&heads)).max(4);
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
                        .with("signature", &signature),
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
    use crate::engine::{api::handle, http::StdHttp, journal::Entry, zip::ZipArchive};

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
            assert!(layout.contains("Посещаемость группы"));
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
                assert!(xml.contains("<f>ROUND(AVERAGE(C3,D3),2)</f><v>4.5</v>"));
                assert!(xml.contains("COUNT(C3,D3)*100/2"));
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
