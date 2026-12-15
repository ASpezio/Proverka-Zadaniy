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

    #[test]
    fn actual_files_match_preview_and_refuse_stale_grades() {
        let dir = std::env::temp_dir().join(format!(
            "pv-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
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
