//! Итоговая ведомость: DOCX (альбомный лист, таблица), XLSX и CSV.
//! Файлы собираются вручную (OOXML в ZIP), без внешних библиотек.

use super::core::{Core, Outcome};
use super::json::Json;
use super::zip::ZipWriter;

pub struct Row {
    pub n: usize,
    pub id: String,
    pub file: String,
    pub group: String,
    pub variant: String,
    pub free_check: bool,
    pub violation: String,
    pub grade: String,
    pub grade_num: Option<f64>,
    pub comment: String,
    pub hallucinations: usize,
}

/// Часовой пояс компьютера в минутах (присылает интерфейс: в std его не узнать).
pub static TZ_MIN: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(300); // Пермь, UTC+5

/// «23.11.2026 14:05» по местному времени.
pub fn fmt_dt(epoch: u64) -> String {
    let t = epoch as i64 + TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    // дата из числа дней (алгоритм Г. Хиннанта)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{:02}.{:02}.{} {:02}:{:02}", d, m, y, secs / 3600, secs % 3600 / 60)
}

fn xml_esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

pub fn violation_label(o: &Outcome) -> String {
    match o.violation.as_str() {
        "ai" => "Да — ИИ".into(),
        "plagiarism" => "Да — списывание".into(),
        _ => {
            if o.status != "done" && o.override_grade.is_none() {
                "—".into()
            } else {
                "Нет".into()
            }
        }
    }
}

pub fn comment_of(o: &Outcome) -> String {
    let mut parts: Vec<String> = Vec::new();
    match o.override_violation.as_str() {
        "ai" => parts.push("Преподаватель отметил использование ИИ.".into()),
        "plagiarism" => parts.push("Преподаватель отметил списывание.".into()),
        "none" if !o.auto_violation.is_empty() => parts.push("Преподаватель снял нарушение, найденное при проверке.".into()),
        _ => {}
    }
    let g = o.final_grade();
    if let Some(g) = g {
        parts.push(format!("Оценка «{}».", super::core::fmt_grade(g)));
    }
    for r in &o.reasons {
        parts.push(format!("{}.", r.trim_end_matches('.')));
    }
    let summary = o.llm.get("summary").str_or("");
    if !summary.trim().is_empty() {
        parts.push(summary.trim().to_string());
    }
    let errs = o.llm.get("errors").str_list();
    if !errs.is_empty() && o.violation.is_empty() {
        parts.push(format!("Замечания: {}.", errs.iter().take(4).map(|e| e.trim_end_matches('.').to_string()).collect::<Vec<_>>().join("; ")));
    }
    if !o.override_comment.trim().is_empty() {
        parts.push(format!("Комментарий преподавателя: {}", o.override_comment.trim()));
    } else if o.override_grade.is_some() && o.override_grade != o.grade {
        parts.push(format!("Оценка изменена преподавателем (была «{}»).", o.grade.map(super::core::fmt_grade).unwrap_or("—".into())));
    }
    let mut ops: Vec<Json> = o.llm.get("opinions").as_arr().to_vec();
    if ops.is_empty() && !o.llm.get("second_opinion").is_null() {
        ops.push(o.llm.get("second_opinion").clone());
    }
    if !ops.is_empty() {
        parts.push(format!(
            "{}: {}.",
            if ops.len() == 1 { "Вторая модель" } else { "Другие модели" },
            ops.iter().map(|x| format!("{} — «{}»", x.get("model").str_or(""), super::core::fmt_grade(x.get("grade").f64_or(0.0)))).collect::<Vec<_>>().join(", ")
        ));
    }
    if o.status == "error" {
        parts.push(format!("Не проверено: {}", o.message));
    }
    parts.join(" ")
}

/// Работа относится к заданию `set` (id набора; «__none» — без задания; «» — любое).
pub fn set_matches(core: &Core, ws: &super::core::Workspace, w: &super::core::Work, set: &str) -> bool {
    if set.is_empty() {
        return true;
    }
    if let Some(term) = set.strip_prefix("__semester:") {
        return w.semester == term;
    }
    if let Some(ids) = set.strip_prefix("__batch:") {
        return ids.split(',').any(|id| id == w.id);
    }
    if w.free_check() {
        return set == "__free";
    }
    match core.set_for_work(ws, w) {
        Some(s) => s.id == set,
        None => set == "__none",
    }
}

/// Строки ведомости. `only` — группа или направление («» — все работы), `set` — задание.
pub fn rows(core: &Core, only: &str, set: &str) -> (Vec<Row>, Json) {
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows = Vec::new();
    let (mut cnt, mut sum, mut ai, mut plag) = (0usize, 0f64, 0usize, 0usize);
    let mut dist = [0usize; 6];
    let mut total = 0usize;
    let (mut quotes, mut missing) = (0, 0);
    for w in ws.works.iter() {
        if !only.is_empty() && w.group != only && core.program_of(&w.group) != only {
            continue;
        }
        if !set_matches(core, &ws, w, set) {
            continue;
        }
        total += 1;
        let i = rows.len();
        let o = ws.outcomes.get(&w.id).cloned().unwrap_or_default();
        let scan = core.scan(&ws, w);
        let g = o.final_grade();
        if let Some(g) = g {
            cnt += 1;
            sum += g;
            dist[grade_bucket(g).clamp(0.0, 5.0) as usize] += 1;
        }
        if o.violation == "ai" {
            ai += 1;
        }
        if o.violation == "plagiarism" {
            plag += 1;
        }
        let (student, in_roster) = core.student_of(&ws, w);
        let mut tag = if w.free_check() { format!(" · {}", super::core::FREE_LABEL) } else { String::new() };
        if !w.semester.is_empty() {
            tag.push_str(&format!(" · {}", w.semester));
        }
        let review = if o.manual_review() {
            format!(" На ручную проверку. Оценка предварительная: {}.", o.review_reasons().join("; ").trim_end_matches('.'))
        } else { String::new() };
        let (checked, bad) = super::evidence::counts(&o.llm);
        quotes += checked;
        missing += bad;
        rows.push(Row {
            hallucinations: bad,
            n: i + 1,
            id: w.id.clone(),
            free_check: w.free_check(),
            file: if in_roster || !student.starts_with("Вариант") && Some(student.as_str()) != std::path::Path::new(&w.name).file_stem().and_then(|x| x.to_str()) {
                format!("{} ({}){}", student, w.name, tag)
            } else {
                format!("{}{}", w.name, tag)
            },
            group: w.group.clone(),
            variant: scan.variant_shown().unwrap_or_else(|| if scan.variant_source == "content" { "не указан".into() } else { "—".into() }),
            violation: violation_label(&o),
            grade: g.map(super::core::fmt_grade).unwrap_or("—".into()),
            grade_num: g,
            comment: format!(
                "{}{}{}",
                comment_of(&o),
                review,
                if o.checked_at > 0 && (o.status == "done" || o.override_grade.is_some()) { format!(" Проверено: {}.", fmt_dt(o.checked_at)) } else { String::new() }
            ),
        });
    }
    let pct = |x: usize| if cnt > 0 { (x as f64 * 100.0 / cnt as f64).round() } else { 0.0 };
    let stats = Json::obj()
        .with("total", total)
        .with("checked", cnt)
        .with("quotes_checked", quotes)
        .with("hallucinations", missing)
        .with("ai", ai)
        .with("plagiarism", plag)
        .with("avg", if cnt > 0 { ((sum as f64 / cnt as f64) * 100.0).round() / 100.0 } else { 0.0 })
        .with("g5", dist[5])
        .with("g4", dist[4])
        .with("g3", dist[3])
        .with("g2", dist[2])
        .with(
            "line",
            format!(
                "Всего работ: {} | Проверено: {} | Использование ИИ: {} | Списывание: {} | «5» — {} ({} %), «4» — {} ({} %), «3» — {} ({} %), «2» — {} ({} %) | Средний балл: {}",
                total,
                cnt,
                ai,
                plag,
                dist[5],
                pct(dist[5]),
                dist[4],
                pct(dist[4]),
                dist[3],
                pct(dist[3]),
                dist[2],
                pct(dist[2]),
                if cnt > 0 { format!("{:.2}", sum as f64 / cnt as f64) } else { "—".into() }
            ),
        );
    (rows, stats)
}

fn principles(core: &Core, only_free: bool) -> Vec<String> {
    let st = core.settings();
    let pen = st.get("penalties");
    let mut p = Vec::new();
    if pen.get("enabled").bool_or(true) {
        if only_free && pen.get("ai_model").bool_or(true) {
            p.push("Использование ИИ — по подтверждённым признакам".into());
        } else if !only_free && (pen.get("ai_markers").bool_or(true) || pen.get("ai_model").bool_or(true)) {
            p.push("Использование ИИ (сработали скрытые ловушки / вывод нейросети) — автоматическая «2»".to_string());
        }
        if pen.get("ai_multi").bool_or(true) {
            p.push(format!("Найдено {} и более признаков ИИ одновременно — автоматическая «2»", pen.get("ai_multi_count").i64_or(2)));
        }
        if pen.get("injection").bool_or(true) {
            p.push("Попытка повлиять на проверяющую нейросеть (ИИ-инъекция в работе) — автоматическая «2»".into());
        }
        if pen.get("plagiarism").bool_or(true) {
            p.push(format!("Порог сходства текста: {} % общих фрагментов в меньшем наборе. К обычным текстовым работам применяется заданное правило. Для XLSX, одинаковых файлов или комплекта с вложениями нужна ручная сверка без автоматического штрафа.", (pen.get("plagiarism_threshold").f64_or(0.6) * 100.0).round()));
        }
    }
    let rules = st.get("rules");
    if rules.get("min_words").get("enabled").bool_or(false) {
        p.push(format!("Меньше {} слов — максимум «{}»", rules.get("min_words").get("words").i64_or(150), rules.get("min_words").get("max").i64_or(3)));
    }
    if !only_free && rules.get("screenshots").get("enabled").bool_or(false) {
        p.push(format!("Нет скриншотов, которых требует условие — максимум «{}»", rules.get("screenshots").get("max").i64_or(4)));
    }
    if !only_free && rules.get("wrong_variant").get("enabled").bool_or(false) {
        p.push(format!("Выполнен чужой вариант — максимум «{}»", rules.get("wrong_variant").get("max").i64_or(2)));
    }
    for c in st.get("caps").as_arr() {
        if c.get("enabled").bool_or(true) {
            p.push(c.get("label").str_or(""));
        }
    }
    let v = st.get("variant_missing_cap").i64_or(3);
    if !only_free && v > 0 {
        p.push(format!("Не указан номер варианта (ни в названии файла, ни в тексте) — максимум «{}»", v));
    }
    if st.get("completeness_rules").bool_or(true) {
        p.push("Сдана половина работы — максимум «3», менее трети — «2»".into());
    }
    p
}

fn title_of(core: &Core, only: &str, set: &str) -> (String, String) {
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let selected = || ws.works.iter().filter(|w|
        (only.is_empty() || w.group == only || core.program_of(&w.group) == only) && set_matches(core, &ws, w, set)
    );
    let free = selected().any(|w| w.free_check());
    let used: std::collections::HashSet<_> = selected()
        .filter_map(|w| core.set_for_work(&ws, w).map(|s| s.id.as_str())).collect();
    let picked = |x: &&super::assign::AssignmentSet| used.contains(x.id.as_str());
    let mut codes: Vec<String> = ws.sets.iter().filter(picked).map(|s| s.topic()).collect();
    if free {
        codes.push(super::core::FREE_LABEL.into());
    }
    let titles: Vec<String> = ws.sets.iter().filter(picked).map(|s| s.title.clone()).collect();
    drop(ws);
    let st = core.settings();
    let title = if codes.is_empty() { "Итоговая ведомость проверки практических работ".to_string() } else { format!("Итоговая ведомость проверки: {}", codes.join(", ")) };
    let mut sub = Vec::new();
    let disc = st.get("discipline").str_or("");
    if !disc.is_empty() {
        sub.push(format!("Дисциплина: «{}»", disc));
    }
    let g = if only.is_empty() { st.get("group_name").str_or("") } else { only.to_string() };
    if !g.is_empty() {
        sub.push(format!("Группа: {}", g));
    }
    if !titles.is_empty() {
        sub.push(format!("Тема: {}", titles.join("; ")));
    }
    let t = st.get("teacher").str_or("");
    if !t.is_empty() {
        sub.push(format!("Преподаватель: {}", t));
    }
    (title, sub.join(" • "))
}

// ------------------------------------------------------------------ DOCX

fn p(text: &str, bold: bool, size_half_pt: u32, align: &str, color: &str) -> String {
    format!(
        "<w:p><w:pPr><w:spacing w:after=\"80\"/>{}</w:pPr><w:r><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:cs=\"Times New Roman\"/>{}<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        if align.is_empty() { String::new() } else { format!("<w:jc w:val=\"{}\"/>", align) },
        if bold { "<w:b/>" } else { "" },
        size_half_pt,
        size_half_pt,
        if color.is_empty() { String::new() } else { format!("<w:color w:val=\"{}\"/>", color) },
        xml_esc(text)
    )
}

fn cell(text: &str, width: u32, bold: bool, fill: &str, align: &str) -> String {
    cell_span(text, width, bold, fill, align, 1)
}

fn cell_span(text: &str, width: u32, bold: bool, fill: &str, align: &str, span: usize) -> String {
    // несколько строк в ячейке — отдельные абзацы
    let paras: String = text
        .split('\n')
        .map(|line| {
            format!(
                "<w:p><w:pPr><w:spacing w:after=\"0\"/>{}</w:pPr><w:r><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:cs=\"Times New Roman\"/>{}<w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                if align.is_empty() { String::new() } else { format!("<w:jc w:val=\"{}\"/>", align) },
                if bold { "<w:b/>" } else { "" },
                xml_esc(line)
            )
        })
        .collect();
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>{}{}<w:vAlign w:val=\"center\"/></w:tcPr>{}</w:tc>",
        width,
        if span > 1 { format!("<w:gridSpan w:val=\"{}\"/>", span) } else { String::new() },
        if fill.is_empty() { String::new() } else { format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", fill) },
        paras
    )
}

fn grade_fill(g: Option<f64>) -> &'static str {
    let g = g.map(|x| grade_bucket(x) as i64);
    match g {
        Some(5) => "C6EFCE",
        Some(4) => "DDEBF7",
        Some(3) => "FFEB9C",
        Some(2) => "F8CBAD",
        _ => "",
    }
}

pub fn docx(core: &Core, only: &str, set: &str) -> Vec<u8> {
    let (rows, stats) = rows(core, only, set);
    let (title, sub) = title_of(core, only, set);
    let mut body = String::new();
    body.push_str(&p(&title, true, 28, "center", ""));
    if !sub.is_empty() {
        body.push_str(&p(&sub, false, 22, "center", "404040"));
    }
    let only_free = !rows.is_empty() && rows.iter().all(|r| r.free_check);
    let mut pr = principles(core, only_free);
    if !only_free && rows.iter().any(|r| r.free_check) {
        pr.push("При свободной проверке требования задания, ловушки и ограничения за вариант не применяются".into());
    }
    if !pr.is_empty() {
        let txt = pr.iter().enumerate().map(|(i, x)| format!("{}) {}", i + 1, x)).collect::<Vec<_>>().join("; ");
        body.push_str(&p(&format!("Критерии и ограничения: {}.", txt), false, 20, "both", ""));
    }
    body.push_str(&p(&stats.get("line").str_or(""), true, 20, "both", ""));
    // таблица: ширины в twips (альбом A4 ≈ 15400 по ширине текста)
    let widths = [500u32, 2700, 900, 900, 1500, 900, 8000];
    let heads = ["№", "Студент / файл", "Группа", "Вариант", "ИИ / списывание", "Оценка", "Обоснование и замечания"];
    let mut tbl = String::from("<w:tbl><w:tblPr><w:tblW w:w=\"15400\" w:type=\"dxa\"/><w:tblBorders>");
    for b in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        tbl.push_str(&format!("<w:{} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/>", b));
    }
    tbl.push_str("</w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:left w:w=\"70\" w:type=\"dxa\"/><w:right w:w=\"70\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>");
    for w in widths {
        tbl.push_str(&format!("<w:gridCol w:w=\"{}\"/>", w));
    }
    tbl.push_str("</w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>");
    for (h, w) in heads.iter().zip(widths) {
        tbl.push_str(&cell(h, w, true, "D9E1F2", "center"));
    }
    tbl.push_str("</w:tr>");
    for r in &rows {
        tbl.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
        tbl.push_str(&cell(&r.n.to_string(), widths[0], false, "", "center"));
        tbl.push_str(&cell(&r.file, widths[1], false, "", ""));
        tbl.push_str(&cell(&r.group, widths[2], false, "", "center"));
        tbl.push_str(&cell(&r.variant, widths[3], false, "", "center"));
        tbl.push_str(&cell(&r.violation, widths[4], r.violation.starts_with("Да"), if r.violation.starts_with("Да") { "FCE4D6" } else { "" }, "center"));
        tbl.push_str(&cell(&r.grade, widths[5], true, grade_fill(r.grade_num), "center"));
        tbl.push_str(&cell(&r.comment, widths[6], false, "", "both"));
        tbl.push_str("</w:tr>");
    }
    tbl.push_str("</w:tbl>");
    body.push_str(&tbl);
    let teacher = core.settings().get("teacher").str_or("");
    body.push_str(&p("", false, 20, "", ""));
    body.push_str(&p(&format!("Дата: {}        Преподаватель: {} ____________________", today(), if teacher.is_empty() { "________________".into() } else { teacher }), false, 22, "", ""));
    body.push_str("<w:sectPr><w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/><w:pgMar w:top=\"850\" w:right=\"720\" w:bottom=\"850\" w:left=\"720\" w:header=\"426\" w:footer=\"426\" w:gutter=\"0\"/></w:sectPr>");

    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><w:body>{}</w:body></w:document>",
        body
    );
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:eastAsia=\"Times New Roman\" w:cs=\"Times New Roman\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"ru-RU\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"80\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style><w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style></w:styles>";
    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>";
    let images: &[&[u8]] = &[];
    let doc_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>{}</Relationships>",
        (1..=images.len()).map(|n| format!("<Relationship Id=\"rIdImg{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/chart{n}.png\"/>")).collect::<String>()
    );
    let core_xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>Проверка заданий</dc:creator></cp:coreProperties>", xml_esc(&title));
    let mut z = ZipWriter::new();
    z.add_str("[Content_Types].xml", ct);
    z.add_str("_rels/.rels", rels);
    z.add_str("word/document.xml", &doc);
    z.add_str("word/styles.xml", styles);
    z.add_str("word/_rels/document.xml.rels", &doc_rels);
    for (i, img) in images.iter().enumerate() {
        z.add(&format!("word/media/chart{}.png", i + 1), img);
    }
    z.add_str("docProps/core.xml", &core_xml);
    z.finish()
}

// ------------------------------------------------------------------ XLSX

pub(super) fn col(i: usize) -> String {
    let mut n = i + 1;
    let mut s = String::new();
    while n > 0 {
        let r = (n - 1) % 26;
        s.insert(0, (b'A' + r as u8) as char);
        n = (n - 1) / 26;
    }
    s
}

pub fn xlsx(core: &Core, only: &str, set: &str) -> Vec<u8> {
    let (rows, stats) = rows(core, only, set);
    let (title, sub) = title_of(core, only, set);
    let heads = ["№", "Студент / файл", "Группа", "Вариант", "ИИ / списывание", "Оценка", "Обоснование и замечания"];
    let mut sheet = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"4\" topLeftCell=\"A5\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews><cols><col min=\"1\" max=\"1\" width=\"5\" customWidth=\"1\"/><col min=\"2\" max=\"2\" width=\"38\" customWidth=\"1\"/><col min=\"3\" max=\"4\" width=\"10\" customWidth=\"1\"/><col min=\"5\" max=\"5\" width=\"17\" customWidth=\"1\"/><col min=\"6\" max=\"6\" width=\"9\" customWidth=\"1\"/><col min=\"7\" max=\"7\" width=\"110\" customWidth=\"1\"/></cols><sheetData>");
    let s = |r: usize, c: usize, v: &str, style: u32| format!("<c r=\"{}{}\" t=\"inlineStr\" s=\"{}\"><is><t xml:space=\"preserve\">{}</t></is></c>", col(c), r, style, xml_esc(v));
    let num = |r: usize, c: usize, v: f64, style: u32| format!("<c r=\"{}{}\" s=\"{}\"><v>{}</v></c>", col(c), r, style, v);
    sheet.push_str(&format!("<row r=\"1\">{}</row>", s(1, 0, &title, 1)));
    sheet.push_str(&format!("<row r=\"2\">{}</row>", s(2, 0, &sub, 0)));
    sheet.push_str(&format!("<row r=\"3\">{}</row>", s(3, 0, &stats.get("line").str_or(""), 0)));
    sheet.push_str("<row r=\"4\">");
    for (i, h) in heads.iter().enumerate() {
        sheet.push_str(&s(4, i, h, 2));
    }
    sheet.push_str("</row>");
    for (k, r) in rows.iter().enumerate() {
        let rn = k + 5;
        let gstyle = match r.grade_num.map(|x| grade_bucket(x) as i64) {
            Some(5) => 4,
            Some(4) => 5,
            Some(3) => 6,
            Some(2) => 7,
            _ => 3,
        };
        sheet.push_str(&format!("<row r=\"{}\">", rn));
        sheet.push_str(&num(rn, 0, r.n as f64, 3));
        sheet.push_str(&s(rn, 1, &r.file, 3));
        sheet.push_str(&s(rn, 2, &r.group, 3));
        sheet.push_str(&s(rn, 3, &r.variant, 3));
        sheet.push_str(&s(rn, 4, &r.violation, 3));
        match r.grade_num {
            Some(g) => sheet.push_str(&num(rn, 5, g, gstyle)),
            None => sheet.push_str(&s(rn, 5, "—", 3)),
        }
        sheet.push_str(&s(rn, 6, &r.comment, 3));
        sheet.push_str("</row>");
    }
    // порядок частей листа задан схемой OOXML: autoFilter → mergeCells → pageMargins → pageSetup;
    // при другом порядке Excel пишет «ошибка XML» и «восстанавливает» файл
    sheet.push_str(&format!("</sheetData><autoFilter ref=\"A4:G{}\"/><mergeCells count=\"3\"><mergeCell ref=\"A1:G1\"/><mergeCell ref=\"A2:G2\"/><mergeCell ref=\"A3:G3\"/></mergeCells><pageMargins left=\"0.5\" right=\"0.5\" top=\"0.6\" bottom=\"0.6\" header=\"0.3\" footer=\"0.3\"/><pageSetup paperSize=\"9\" orientation=\"landscape\"/></worksheet>", rows.len() + 4));
    let fills = ["C6EFCE", "DDEBF7", "FFEB9C", "F8CBAD"];
    let mut fill_xml = String::from("<fills count=\"7\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFD9E1F2\"/></patternFill></fill>");
    for f in fills {
        fill_xml.push_str(&format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{}\"/></patternFill></fill>", f));
    }
    fill_xml.push_str("</fills>");
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"3\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"14\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>{}<borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style=\"thin\"><color rgb=\"FF999999\"/></left><right style=\"thin\"><color rgb=\"FF999999\"/></right><top style=\"thin\"><color rgb=\"FF999999\"/></top><bottom style=\"thin\"><color rgb=\"FF999999\"/></bottom><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"8\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/><xf numFmtId=\"0\" fontId=\"2\" fillId=\"2\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"center\" wrapText=\"1\"/></xf><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"1\" xfId=\"0\" applyBorder=\"1\" applyAlignment=\"1\"><alignment vertical=\"top\" wrapText=\"1\"/></xf><xf numFmtId=\"0\" fontId=\"2\" fillId=\"3\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"top\"/></xf><xf numFmtId=\"0\" fontId=\"2\" fillId=\"4\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"top\"/></xf><xf numFmtId=\"0\" fontId=\"2\" fillId=\"5\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"top\"/></xf><xf numFmtId=\"0\" fontId=\"2\" fillId=\"6\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"top\"/></xf></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
        fill_xml
    );
    let wb = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"Ведомость\" sheetId=\"1\" r:id=\"rId1\"/></sheets><definedNames><definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" hidden=\"1\">'Ведомость'!$A$4:$G$4</definedName></definedNames></workbook>";
    let wb_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>";
    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/></Types>";
    let mut z = ZipWriter::new();
    z.add_str("[Content_Types].xml", ct);
    z.add_str("_rels/.rels", rels);
    z.add_str("xl/workbook.xml", wb);
    z.add_str("xl/_rels/workbook.xml.rels", wb_rels);
    z.add_str("xl/worksheets/sheet1.xml", &sheet);
    z.add_str("xl/styles.xml", &styles);
    z.finish()
}

// ------------------------------------------------------------------ CSV

pub fn csv(core: &Core, only: &str, set: &str) -> Vec<u8> {
    let (rows, _) = rows(core, only, set);
    let st = core.settings();
    let sep = st.get("csv_sep").str_or(";").chars().next().unwrap_or(';');
    let mut t: Vec<Vec<String>> = vec![["№", "Студент / файл", "Группа", "Вариант", "ИИ / списывание", "Оценка", "Обоснование"].iter().map(|s| s.to_string()).collect()];
    for r in rows {
        t.push(vec![r.n.to_string(), r.file.clone(), r.group.clone(), r.variant.clone(), r.violation.clone(), r.grade.to_string(), r.comment.clone()]);
    }
    super::moodle::encode_csv(&super::moodle::write_csv(&t, sep), &st.get("csv_encoding").str_or("utf8bom"))
}

fn today() -> String {
    // дата без внешних библиотек, в часовом поясе компьютера (его присылает интерфейс)
    let secs = super::core::now_s() as i64 + TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
    let days = secs.div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{:02}.{:02}.{}", d, m, y)
}

/// «2026-11-26» из секунд (в часовом поясе компьютера).
pub fn date_ymd(epoch: u64) -> String {
    let secs = epoch as i64 + TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
    let (y, m, d) = civil_from_days(secs.div_euclid(86400));
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ------------------------------------------------------------------ универсальные документы

pub enum Block {
    Title(String),
    Sub(String),
    /// подзаголовок жирным по центру
    SubBold(String),
    Heading(String),
    Para(String),
    Bold(String),
    PageBreak,
    /// Абзац из кусков: (текст, скрытый — белый шрифт 1 пт, как ловушки в заданиях)
    Runs(Vec<(String, bool)>),
    Table { heads: Vec<String>, widths: Vec<u32>, rows: Vec<Vec<(String, String)>> }, // (текст, заливка)
    /// Section titles before zero-based row indices, spanning the width of a single table.
    SectionTable { heads: Vec<String>, widths: Vec<u32>, rows: Vec<Vec<(String, String)>>, sections: Vec<(usize, String)> },
    /// картинка PNG (график): ширина и высота в пикселях — для пропорций
    Image { png: Vec<u8>, w: u32, h: u32, caption: String },
}

fn para_lines(text: &str, size: u32) -> String {
    let mut s = String::new();
    for line in text.lines() {
        s.push_str(&p(line, false, size, "both", ""));
    }
    s
}

/// DOCX из блоков. `landscape` — альбомная ориентация.
pub fn docx_blocks(title: &str, blocks: &[Block], landscape: bool) -> Vec<u8> {
    let mut body = String::new();
    let mut images: Vec<&[u8]> = Vec::new();
    // ширина текста страницы в EMU (1 см = 360000)
    let page_w: u64 = if landscape { (16838 - 1440) * 635 } else { (11906 - 2268) * 635 };
    for b in blocks {
        match b {
            Block::Image { png, w, h, caption } => {
                images.push(png);
                let n = images.len();
                let cx = page_w.min(*w as u64 * 9525);
                let cy = (cx as f64 * (*h).max(1) as f64 / (*w).max(1) as f64) as u64;
                body.push_str(&format!(
                    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"График {n}\"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"chart{n}.png\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdImg{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
                ));
                if !caption.is_empty() {
                    body.push_str(&p(caption, false, 20, "center", "404040"));
                }
            }
            Block::Title(t) => body.push_str(&p(t, true, 28, "center", "")),
            Block::Sub(t) => body.push_str(&p(t, false, 21, "center", "404040")),
            Block::SubBold(t) => body.push_str(&p(t, true, 24, "center", "")),
            Block::Heading(t) => body.push_str(&p(t, true, 24, "", "1D2550")),
            Block::Para(t) => body.push_str(&para_lines(t, 22)),
            Block::Bold(t) => body.push_str(&p(t, true, 22, "", "")),
            Block::PageBreak => body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>"),
            Block::Runs(parts) => {
                body.push_str("<w:p><w:pPr><w:spacing w:after=\"80\"/><w:jc w:val=\"both\"/></w:pPr>");
                for (t, hidden) in parts {
                    let rpr = if *hidden {
                        "<w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:cs=\"Times New Roman\"/><w:color w:val=\"FFFFFF\"/><w:sz w:val=\"2\"/><w:szCs w:val=\"2\"/>"
                    } else {
                        "<w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:cs=\"Times New Roman\"/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/>"
                    };
                    body.push_str(&format!("<w:r><w:rPr>{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", rpr, xml_esc(t)));
                }
                body.push_str("</w:p>");
            }
            Block::Table { heads, widths, rows } | Block::SectionTable { heads, widths, rows, .. } => {
                let sections = match b { Block::SectionTable { sections, .. } => sections.as_slice(), _ => &[] };
                let mut sections = sections.iter().peekable();
                let total: u32 = widths.iter().sum();
                let mut tbl = format!("<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/><w:tblBorders>", total);
                for bd in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                    tbl.push_str(&format!("<w:{} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/>", bd));
                }
                tbl.push_str("</w:tblBorders><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>");
                for w in widths {
                    tbl.push_str(&format!("<w:gridCol w:w=\"{}\"/>", w));
                }
                tbl.push_str("</w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>");
                for (h, w) in heads.iter().zip(widths) {
                    tbl.push_str(&cell(h, *w, true, "D9E1F2", "center"));
                }
                tbl.push_str("</w:tr>");
                for (idx, r) in rows.iter().enumerate() {
                    if sections.peek().is_some_and(|(i, _)| *i == idx) {
                        let (_, label) = sections.next().unwrap();
                        tbl.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
                        tbl.push_str(&cell_span(label, total, true, "D9E2F3", "center", heads.len()));
                        tbl.push_str("</w:tr>");
                    }
                    tbl.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
                    for (i, (t, fill)) in r.iter().enumerate() {
                        let w = widths.get(i).copied().unwrap_or(1000);
                        tbl.push_str(&cell(t, w, !fill.is_empty(), fill, if i == 0 || w >= 3000 { "" } else { "center" }));
                    }
                    tbl.push_str("</w:tr>");
                }
                tbl.push_str("</w:tbl>");
                body.push_str(&tbl);
                body.push_str(&p("", false, 12, "", ""));
            }
        }
    }
    let sect = if landscape {
        "<w:sectPr><w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/><w:pgMar w:top=\"850\" w:right=\"720\" w:bottom=\"850\" w:left=\"720\" w:header=\"426\" w:footer=\"426\" w:gutter=\"0\"/></w:sectPr>"
    } else {
        "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"850\" w:bottom=\"1134\" w:left=\"1418\" w:header=\"709\" w:footer=\"709\" w:gutter=\"0\"/></w:sectPr>"
    };
    body.push_str(sect);
    package_docx_img(title, &body, &images)
}

fn package_docx_img(title: &str, body: &str, images: &[&[u8]]) -> Vec<u8> {
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><w:body>{}</w:body></w:document>",
        body
    );
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:eastAsia=\"Times New Roman\" w:cs=\"Times New Roman\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"ru-RU\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"80\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style></w:styles>";
    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>";
    let doc_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>{}</Relationships>",
        (1..=images.len()).map(|n| format!("<Relationship Id=\"rIdImg{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/chart{n}.png\"/>")).collect::<String>()
    );
    let core_xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>Проверка заданий</dc:creator></cp:coreProperties>", xml_esc(title));
    let mut z = ZipWriter::new();
    z.add_str("[Content_Types].xml", ct);
    z.add_str("_rels/.rels", rels);
    z.add_str("word/document.xml", &doc);
    z.add_str("word/styles.xml", styles);
    z.add_str("word/_rels/document.xml.rels", &doc_rels);
    for (i, img) in images.iter().enumerate() {
        z.add(&format!("word/media/chart{}.png", i + 1), img);
    }
    z.add_str("docProps/core.xml", &core_xml);
    z.finish()
}

/// XLSX с заливкой каждой клетки по `fills` (цвет из четырёх оценочных или ""), `frozen` — сколько столбцов закрепить.
pub fn xlsx_table_ex(sheet: &str, title: &str, heads: &[String], rows: &[Vec<String>], widths: &[u32], fills: &[Vec<String>], frozen: usize) -> Vec<u8> {
    xlsx_sheets(&[XSheet { name: sheet.to_string(), title: title.to_string(), heads: heads.to_vec(), rows: rows.to_vec(), widths: widths.to_vec(), fills: fills.to_vec(), frozen }])
}

/// Лист книги Excel: заголовок, шапка таблицы, строки с заливкой оценок.
pub struct XSheet {
    pub name: String,
    pub title: String,
    pub heads: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub widths: Vec<u32>,
    pub fills: Vec<Vec<String>>,
    pub frozen: usize,
}

fn sheet_xml(sh: &XSheet, sections: &[(usize, String)]) -> String {
    let (title, heads, rows, widths, fills, frozen) = (&sh.title, &sh.heads, &sh.rows, &sh.widths, &sh.fills, sh.frozen);
    let tl = format!("{}3", col(frozen));
    let mut x = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetViews><sheetView workbookViewId=\"0\"><pane xSplit=\"{}\" ySplit=\"2\" topLeftCell=\"{}\" activePane=\"bottomRight\" state=\"frozen\"/></sheetView></sheetViews><cols>", frozen, tl);
    for (i, w) in widths.iter().enumerate() {
        x.push_str(&format!("<col min=\"{}\" max=\"{}\" width=\"{}\" customWidth=\"1\"/>", i + 1, i + 1, w));
    }
    x.push_str("</cols><sheetData>");
    let s = |r: usize, c: usize, v: &str, style: u32| format!("<c r=\"{}{}\" t=\"inlineStr\" s=\"{}\"><is><t xml:space=\"preserve\">{}</t></is></c>", col(c), r, style, xml_esc(v));
    x.push_str(&format!("<row r=\"1\">{}</row><row r=\"2\">", s(1, 0, title, 1)));
    for (i, h) in heads.iter().enumerate() {
        x.push_str(&s(2, i, h, 2));
    }
    x.push_str("</row>");
    let last = col(heads.len().max(1) - 1);
    let mut merges = vec![format!("A1:{last}1")];
    let mut sections = sections.iter().peekable();
    let mut rn = 2;
    for (k, r) in rows.iter().enumerate() {
        if sections.peek().is_some_and(|(i, _)| *i == k) {
            let (_, label) = sections.next().unwrap();
            rn += 1;
            x.push_str(&format!("<row r=\"{rn}\">{}</row>", s(rn, 0, label, 2)));
            merges.push(format!("A{rn}:{last}{rn}"));
        }
        rn += 1;
        x.push_str(&format!("<row r=\"{}\">", rn));
        for (c, v) in r.iter().enumerate() {
            let t = v.trim();
            let st = match fills.get(k).and_then(|f| f.get(c)).map(|f| f.as_str()).unwrap_or("") {
                "C6EFCE" => 4,
                "DDEBF7" => 5,
                "FFEB9C" => 6,
                "F8CBAD" => 7,
                _ => 3,
            };
            // числа («4», «3,5», «12») — числами, с пометками («2*») — текстом
            match t.replace(',', ".").parse::<f64>() {
                Ok(n) if !t.is_empty() && t.len() < 15 => x.push_str(&format!("<c r=\"{}{}\" s=\"{}\"><v>{}</v></c>", col(c), rn, st, n)),
                _ => x.push_str(&s(rn, c, t, st)),
            }
        }
        x.push_str("</row>");
    }
    x.push_str(&format!("</sheetData><mergeCells count=\"{}\">{}</mergeCells><pageMargins left=\"0.5\" right=\"0.5\" top=\"0.6\" bottom=\"0.6\" header=\"0.3\" footer=\"0.3\"/><pageSetup paperSize=\"9\" orientation=\"landscape\"/></worksheet>", merges.len(), merges.iter().map(|m| format!("<mergeCell ref=\"{m}\"/>")).collect::<String>()));
    x
}

/// Имя листа Excel: до 31 знака, без []:*?/\, без повторов.
pub(super) fn sheet_name(n: &str, used: &mut Vec<String>) -> String {
    let base: String = n.chars().map(|c| if "[]:*?/\\".contains(c) { '-' } else { c }).take(28).collect();
    let base = if base.trim().is_empty() { "Лист".to_string() } else { base.trim().to_string() };
    let mut name = base.clone();
    let mut k = 2;
    while used.iter().any(|u| u.to_lowercase() == name.to_lowercase()) {
        name = format!("{} {}", base.chars().take(26).collect::<String>(), k);
        k += 1;
    }
    used.push(name.clone());
    name
}

pub type Formulas = std::collections::BTreeMap<(usize, usize), String>;

/// Блок листа: заголовок, шапка, строки (несколько блоков — друг под другом, как в журнале
/// «оценки / оценки с „2“ за несданные / посещаемость»).
#[derive(Clone, Debug, Default)]
pub struct XBlock {
    pub bands: Vec<(usize, usize, String)>,
    pub formulas: Formulas,
    pub title: String,
    pub period: String,
    pub notes: Vec<String>,
    /// Первые столбцы — ФИО и группа; остальные отметки центрируются.
    pub lead: usize,
    pub heads: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub fills: Vec<Vec<String>>,
}

impl XBlock {
    pub fn width(&self) -> usize {
        self.heads.len().max(self.rows.iter().map(Vec::len).max().unwrap_or(0)).max(1)
    }

    /// Номер первой строки данных используется и предпросмотром, и формулами.
    pub fn data_start(&self, preceding: usize, gap: bool) -> usize {
        preceding + usize::from(gap) + usize::from(!self.period.is_empty() || !self.bands.is_empty())
            + usize::from(!self.title.is_empty()) + usize::from(!self.heads.is_empty()) + 1
    }

    pub fn tail_rows(&self) -> usize {
        usize::from(!self.notes.is_empty()) + self.notes.len()
    }

    pub fn header_height(&self, widths: &[u32]) -> u32 {
        self.heads.iter().zip(widths).map(|(h, w)| {
            let across = w.saturating_sub(2).max(4);
            let lines = h.lines().map(|l| (l.chars().count() as u32).max(1).div_ceil(across)).sum::<u32>();
            (6 + lines * 14).clamp(24, 132)
        }).max().unwrap_or(24)
    }

    pub fn note_height(&self, note: &str, widths: &[u32]) -> u32 {
        let across = widths.iter().take(self.width()).sum::<u32>().saturating_sub(3).max(12);
        let lines = note.lines().map(|l| (l.chars().count() as u32).max(1).div_ceil(across)).sum::<u32>();
        (5 + lines * 13).clamp(18, 188)
    }
}

/// Лист из нескольких блоков.
#[derive(Clone, Debug, Default)]
pub struct XPage {
    pub name: String,
    pub widths: Vec<u32>,
    pub frozen: usize,
    pub blocks: Vec<XBlock>,
}

fn page_xml(pg: &XPage) -> String {
    // Один блок — закрепляем его шапку; несколько — только первые столбцы.
    let header = pg.blocks.first().filter(|_| pg.blocks.len() == 1)
        .map_or(0, |b| b.data_start(0, false) - 1);
    let pane = if header > 0 {
        let active = if pg.frozen > 0 { "bottomRight" } else { "bottomLeft" };
        format!("<pane xSplit=\"{}\" ySplit=\"{}\" topLeftCell=\"{}{}\" activePane=\"{}\" state=\"frozen\"/>",
            pg.frozen, header, col(pg.frozen), header + 1, active)
    } else if pg.frozen > 0 {
        format!("<pane xSplit=\"{}\" topLeftCell=\"{}1\" activePane=\"topRight\" state=\"frozen\"/>", pg.frozen, col(pg.frozen))
    } else {
        String::new()
    };
    let mut x = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetViews><sheetView workbookViewId=\"0\">{}</sheetView></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><cols>", pane);
    for (i, w) in pg.widths.iter().enumerate() {
        x.push_str(&format!("<col min=\"{}\" max=\"{}\" width=\"{}\" customWidth=\"1\"/>", i + 1, i + 1, w));
    }
    x.push_str("</cols><sheetData>");
    let s = |r: usize, c: usize, v: &str, style: u32| format!("<c r=\"{}{}\" t=\"inlineStr\" s=\"{}\"><is><t xml:space=\"preserve\">{}</t></is></c>", col(c), r, style, xml_esc(v));
    let mut merges: Vec<String> = Vec::new();
    let mut rn = 0usize;
    let merged = |x: &mut String, merges: &mut Vec<String>, row, width, v, style, height| {
        x.push_str(&format!("<row r=\"{row}\" ht=\"{height}\" customHeight=\"1\">{}</row>", s(row, 0, v, style)));
        if width > 1 { merges.push(format!("A{row}:{}{row}", col(width - 1))); }
    };
    for (bi, b) in pg.blocks.iter().enumerate() {
        let start = b.data_start(rn, bi > 0);
        if bi > 0 {
            rn += 1;
            x.push_str(&format!("<row r=\"{rn}\" ht=\"8\" customHeight=\"1\"/>"));
        }
        if !b.bands.is_empty() {
            rn += 1;
            x.push_str(&format!("<row r=\"{rn}\" ht=\"18\" customHeight=\"1\">"));
            for (first, last, caption) in &b.bands {
                x.push_str(&s(rn, *first, caption, 10));
                if first < last { merges.push(format!("{}{rn}:{}{rn}", col(*first), col(*last))); }
            }
            x.push_str("</row>");
        } else if !b.period.is_empty() {
            rn += 1;
            merged(&mut x, &mut merges, rn, b.width(), &b.period, 10, 18);
        }
        if !b.title.is_empty() {
            rn += 1;
            merged(&mut x, &mut merges, rn, b.width(), &b.title, 8, 20);
        }
        if !b.heads.is_empty() {
            rn += 1;
            x.push_str(&format!("<row r=\"{rn}\" ht=\"{}\" customHeight=\"1\">", b.header_height(&pg.widths)));
            for (i, h) in b.heads.iter().enumerate() {
                if b.bands.is_empty() || !h.is_empty() { x.push_str(&s(rn, i, h, 2)); }
            }
            x.push_str("</row>");
        }
        debug_assert_eq!(rn + 1, start);
        for (k, r) in b.rows.iter().enumerate() {
            rn += 1;
            x.push_str(&format!("<row r=\"{}\">", rn));
            for (c, v) in r.iter().enumerate() {
                if !b.bands.is_empty() && b.heads.get(c).is_some_and(String::is_empty) { continue; }
                let t = v.trim();
                let st = match b.fills.get(k).and_then(|f| f.get(c)).map(|f| f.as_str()).unwrap_or("") {
                    "C6EFCE" | "E2F0D9" => 4,
                    "DDEBF7" => 5,
                    "FFEB9C" => 6,
                    "F8CBAD" => 7,
                    "808080" => 12,
                    "FFFF00" => 13,
                    "HEAD" => 2,
                    _ if c >= b.lead => 11,
                    _ => 3,
                };
                let is_number = c >= b.lead || b.heads.get(c).is_some_and(|h| h == "№");
                match t.replace(',', ".").parse::<f64>() {
                    Ok(n) if is_number && !t.is_empty() && t.len() < 15 && n.is_finite() => {
                        let f = b.formulas.get(&(k,c)).map(|f| format!("<f>{}</f>", xml_esc(&f.replace('@',&rn.to_string())))).unwrap_or_default();
                        x.push_str(&format!("<c r=\"{}{}\" s=\"{}\">{}<v>{}</v></c>", col(c), rn, st, f, n));
                    }
                    _ if b.formulas.contains_key(&(k,c)) => {
                        let f = b.formulas[&(k,c)].replace('@', &rn.to_string());
                        x.push_str(&format!("<c r=\"{}{}\" s=\"{}\" t=\"str\"><f>{}</f><v>{}</v></c>",
                            col(c), rn, st, xml_esc(&f), xml_esc(t)));
                    }
                    _ if t.is_empty() => x.push_str(&format!("<c r=\"{}{}\" s=\"{}\"/>", col(c), rn, st)),
                    _ => x.push_str(&s(rn, c, t, st)),
                }
            }
            x.push_str("</row>");
        }
        if !b.notes.is_empty() {
            rn += 1;
            x.push_str(&format!("<row r=\"{rn}\" ht=\"5\" customHeight=\"1\"/>"));
        }
        for note in &b.notes {
            rn += 1;
            merged(&mut x, &mut merges, rn, b.width(), note, 9, b.note_height(note, &pg.widths));
        }
    }
    x.push_str("</sheetData>");
    if !merges.is_empty() {
        x.push_str(&format!("<mergeCells count=\"{}\">{}</mergeCells>", merges.len(), merges.iter().map(|m| format!("<mergeCell ref=\"{}\"/>", m)).collect::<String>()));
    }
    x.push_str("<pageMargins left=\"0.5\" right=\"0.5\" top=\"0.6\" bottom=\"0.6\" header=\"0.3\" footer=\"0.3\"/><pageSetup paperSize=\"9\" orientation=\"landscape\"/></worksheet>");
    x
}

/// Книга Excel из листов с блоками.
#[cfg(test)]
pub fn xlsx_pages(pages: &[XPage]) -> Vec<u8> {
    xlsx_pages_with_preset(pages, None)
}

pub fn xlsx_pages_with_preset(pages: &[XPage], preset: Option<&str>) -> Vec<u8> {
    let mut used: Vec<String> = Vec::new();
    let names: Vec<String> = pages.iter().map(|s| sheet_name(&s.name, &mut used)).collect();
    package_xlsx(&names, pages.iter().map(page_xml).collect(), true, preset)
}

/// Книга Excel из нескольких листов.
pub fn xlsx_sheets(sheets: &[XSheet]) -> Vec<u8> {
    xlsx_sheets_with_sections(sheets, &[])
}

pub fn xlsx_sheets_with_sections(sheets: &[XSheet], sections: &[Vec<(usize, String)>]) -> Vec<u8> {
    let mut used: Vec<String> = Vec::new();
    let names: Vec<String> = sheets.iter().map(|s| sheet_name(&s.name, &mut used)).collect();
    package_xlsx(&names, sheets.iter().enumerate().map(|(i, sheet)| sheet_xml(sheet, sections.get(i).map(Vec::as_slice).unwrap_or(&[]))).collect(), false, None)
}

fn package_xlsx(names: &[String], xmls: Vec<String>, journal: bool, preset: Option<&str>) -> Vec<u8> {
    let wb = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{}</sheets></workbook>",
        names.iter().enumerate().map(|(i, n)| format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", xml_esc(n), i + 1, i + 1)).collect::<String>()
    );
    let n = names.len();
    let wb_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>",
        (1..=n).map(|i| format!("<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>", i, i)).collect::<String>(),
        n + 1
    );
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>";
    let ct = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{}<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/></Types>",
        (1..=n).map(|i| format!("<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>", i)).collect::<String>()
    );
    let mut z = ZipWriter::new();
    if let Some(preset)=preset {
        z.add_str("docProps/custom.xml",&format!(r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="2" name="Proverka.Journal.Presentation"><vt:lpwstr>{}</vt:lpwstr></property></Properties>"#,xml_esc(preset)));
        z.add_str("[Content_Types].xml",&ct.replace("</Types>",r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/></Types>"#));
        z.add_str("_rels/.rels",&rels.replace("</Relationships>",r#"<Relationship Id="journalPresentation" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/></Relationships>"#));
    } else {
        z.add_str("[Content_Types].xml", &ct);
        z.add_str("_rels/.rels", rels);
    }
    z.add_str("xl/workbook.xml", &wb);
    z.add_str("xl/_rels/workbook.xml.rels", &wb_rels);
    for (i, sx) in xmls.iter().enumerate() {
        z.add_str(&format!("xl/worksheets/sheet{}.xml", i + 1), sx);
    }
    z.add_str("xl/styles.xml", &xlsx_styles(journal));
    z.finish()
}

fn xlsx_styles(journal: bool) -> String {
    let fills = ["C6EFCE", "DDEBF7", "FFEB9C", "F8CBAD", "808080", "D8DCE6", "FFFF00"];
    let mut fill_xml = String::from("<fills count=\"10\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFD9E1F2\"/></patternFill></fill>");
    for f in fills {
        fill_xml.push_str(&format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{}\"/></patternFill></fill>", f));
    }
    fill_xml.push_str("</fills>");
    let g = |fill: u32| format!("<xf numFmtId=\"0\" fontId=\"2\" fillId=\"{}\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"top\"/></xf>", fill);
    let style = |font, fill, border, align| format!("<xf numFmtId=\"0\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"{align}\" vertical=\"center\" wrapText=\"1\"/></xf>");
    let out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"3\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"14\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>{}<borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style=\"thin\"><color rgb=\"FF999999\"/></left><right style=\"thin\"><color rgb=\"FF999999\"/></right><top style=\"thin\"><color rgb=\"FF999999\"/></top><bottom style=\"thin\"><color rgb=\"FF999999\"/></bottom><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"14\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\" applyAlignment=\"1\"><alignment vertical=\"center\" wrapText=\"1\"/></xf><xf numFmtId=\"0\" fontId=\"2\" fillId=\"2\" borderId=\"1\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"center\" vertical=\"center\" wrapText=\"1\"/></xf><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"1\" xfId=\"0\" applyBorder=\"1\" applyAlignment=\"1\"><alignment vertical=\"top\" wrapText=\"1\"/></xf>{}{}{}{}{}{}{}{}{}{}</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
        fill_xml,
        g(3),
        g(4),
        g(5),
        g(6),
        style(2, 2, 1, "left"), // заголовок раздела
        style(0, 0, 0, "left"), // примечание внизу
        style(2, 8, 1, "center"), // период
        style(0, 0, 1, "center"), // обычная отметка
        style(0, 7, 1, "center"), // занятие ещё не состоялось
        style(2, 9, 1, "center"), // «5» за автомат, не оценка сданного теста
    );
    if journal { out.replace("Calibri", "Verdana") } else { out }
}

pub fn today_str() -> String {
    today()
}

#[cfg(test)]
mod dt_tests {
    #[test]
    fn date() {
        super::TZ_MIN.store(300, std::sync::atomic::Ordering::Relaxed);
        // 2026-11-23 09:05:00 UTC → 14:05 в Перми
        assert_eq!(super::fmt_dt(1795424700), "23.11.2026 14:05");
    }
}

/// К какой целой оценке относится дробная (для цвета и распределения):
/// «4,5» — к «4», как и раньше; остальные дроби (2,7; 3,8 из Moodle) — к ближайшей целой.
pub fn grade_bucket(g: f64) -> f64 {
    if (g - g.floor() - 0.5).abs() < 1e-9 {
        g.floor()
    } else {
        g.round()
    }
}

/// Архивный отчёт стенда строится по снимку опыта без чтения журнала и сессии.
pub fn validation_docx(run: &Json) -> Vec<u8> {
    let mode = run.get("mode").str_or("");
    let title = match mode.as_str() {
        "ab" => "Сравнение версий A/B",
        "exam" => "Экзамен для модели",
        _ => "Паспорт модели по дисциплине",
    };
    let num = |v: &Json| v.as_f64().map(|n| format!("{n:.3}").replace('.', ",")).unwrap_or_else(|| "—".into());
    let mut blocks = vec![
        Block::Title(format!("{} «{}»", title, run.get("subject").str_or(""))),
        Block::Sub(format!(
            "{} · {} · {}",
            run.get("provider").str_or(""),
            run.get("model").str_or(""),
            fmt_dt(run.get("at").i64_or(0) as u64)
        )),
        Block::Para(format!(
            "Температура {}. Начальное значение генератора {}. Контекст {} токенов.",
            num(run.get("temperature")),
            run.get("seed").str_or("не задан"),
            run.get("context").i64_or(0)
        )),
        Block::Para(format!(
            "Набор {}. Примеров {}. С ошибками запроса или формата {}.",
            run.get("dataset").str_or(""),
            run.get("total").i64_or(0),
            run.get("failed").i64_or(0)
        )),
    ];
    for (i, v) in run.get("versions").as_arr().iter().enumerate() {
        let m = run.get(if i == 0 { "a" } else { "b" });
        blocks.push(Block::Heading(format!("{} · {}", v.get("name").str_or(""), v.get("hash").str_or(""))));
        blocks.push(Block::Para(format!(
            "Работ в расчёте {}. MAE {}. Смещение (модель минус преподаватель) {}. Точные совпадения {} %. Взвешенная каппа Коэна {}.",
            m.get("n").i64_or(0),
            num(m.get("mae")),
            num(m.get("bias")),
            num(m.get("exact")),
            num(m.get("kappa"))
        )));
        if mode == "passport" {
            blocks.push(Block::Para(format!(
                "Прогонов {}. Средний размах оценок {} по {} работам. Метрики согласия рассчитаны по первому прогону.",
                run.get("repeats").i64_or(0),
                num(m.get("spread")),
                m.get("repeated").i64_or(0)
            )));
            let ci = m.get("bootstrap");
            if !ci.is_null() {
                blocks.push(Block::Heading("95 % интервалы по работам".into()));
                if ci.get("resamples").i64_or(0) > 0 {
                    blocks.push(Block::Para(format!(
                        "Бутстрэп: {} выборок с возвращением из {} пар «преподаватель / первый прогон», seed {}. Процентили 2,5 и 97,5. Повторы не добавляют работ.",
                        ci.get("resamples").i64_or(0), ci.get("n").i64_or(0), ci.get("seed").i64_or(0))));
                    for (key, label) in [("mae","Средняя абсолютная ошибка"),("bias","Смещение"),("exact","Точные совпадения, %")] {
                        blocks.push(Block::Para(format!("{label}: {}…{}", num(ci.get(key).get("low")), num(ci.get(key).get("high")))));
                    }
                    blocks.push(Block::Para("Совпавшие границы не означают отсутствия риска. Самооценка модели не участвует в расчёте.".into()));
                }
                blocks.push(Block::Para(ci.get("note").str_or("")));
            }
            let r = m.get("recommendation");
            let advice = if let Some(t) = r.get("threshold").as_f64() {
                format!(
                    "Направлять в спорные при уверенности ниже {} %. На этой выборке попадёт {} из {} работ, выявлено {} из {} ошибок от одного балла. Перед применением проверить на независимых данных.",
                    (100.0*t).to_string().replace('.', ","), r.get("flagged").i64_or(0), r.get("n").i64_or(0),
                    r.get("caught").i64_or(0), r.get("misses").i64_or(0)
                )
            } else {
                r.get("note").str_or("Порог не определён")
            };
            blocks.push(Block::Bold(advice));
        }
    }
    for t in run.get("topics").as_arr() {
        blocks.push(Block::Bold(format!(
            "{} — верно {} из {}, частично {}, отдельно сверить {}",
            t.get("topic").str_or(""), t.get("ok").i64_or(0), t.get("n").i64_or(0),
            t.get("partial").i64_or(0), t.get("review").i64_or(0)
        )));
    }
    if mode == "exam" {
        blocks.push(Block::Para(match run.get("check").as_str() {
            Some("algebra") => "Сверка формул через SymPy. Неопределённые ответы исключены из подсчёта.".into(),
            Some("judge") => format!("Арбитр {} · {}. Единица оценки — весь вариант.", run.get("judge_provider").str_or(""), run.get("judge_model").str_or("")),
            _ => "Сверка с ключом по тексту. Иные формулировки проверьте вручную.".into(),
        }));
    }
    blocks.push(Block::Heading("По примерам".into()));
    for r in run.get("rows").as_arr() {
        let name = format!("{} · вариант {}", r.get("code").str_or(""), r.get("variant").str_or(""));
        if mode == "exam" {
            blocks.push(Block::Bold(name));
            for x in r.get("parts").as_arr() {
                blocks.push(Block::Para(format!(
                    "{}. {}. Ответ «{}». Ключ «{}».",
                    x.get("number").str_or(""),
                    x.get("status").str_or(if x.get("correct").bool_or(false) { "Совпало" } else { "Нужна сверка" }),
                    x.get("answer").str_or("—"),
                    x.get("expected").str_or("")
                )));
                if let Some(comment) = x.get("comment").as_str() {
                    blocks.push(Block::Para(comment.to_string()));
                }
            }
        } else {
            let grades = r
                .get("grades")
                .as_arr()
                .iter()
                .map(|g| g.as_f64().map(super::core::fmt_grade).unwrap_or("—".into()))
                .collect::<Vec<_>>()
                .join(" / ");
            blocks.push(Block::Para(format!(
                "№{} · {}. Преподаватель {}. {} — {}.",
                r.get("number").i64_or(0),
                name,
                super::core::fmt_grade(r.get("teacher").f64_or(0.)),
                if mode == "ab" { "A / B" } else { "Прогоны" },
                grades
            )));
        }
        if let Some(e) = r.get("error").as_str() {
            blocks.push(Block::Para(e.into()));
        }
    }
    docx_blocks(title, &blocks, false)
}
