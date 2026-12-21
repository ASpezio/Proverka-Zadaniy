//! График занятий: таблица «Дата | Вид занятия | № | Тема» из Word, Excel, CSV или
//! с фотографии → даты выдачи и сроки сдачи тем журнала группы.

use super::docx::{decode_entities, xml_iter, Tok};
use super::journal::{Journal, Topic};
use super::json::Json;

/// Строка графика как в документе.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// «2026-11-20»
    pub date: String,
    /// «Практика», «Лекция», «Практика / Тест»
    pub kind: String,
    /// номера работ «1, 2»
    pub nums: String,
    /// тема (несколько строк — несколько тем)
    pub topic: String,
    /// часы занятия
    pub hours: String,
    /// Заголовок раздела; относится к занятию, не является отдельным занятием.
    pub section: String,
    /// номер таблицы (подгруппы) в документе
    pub part: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Schedule {
    /// «График занятий по дисциплине …»
    pub title: String,
    /// строки над таблицей (группа, семестр)
    pub head: Vec<String>,
    /// «1 семестр 2026/27», если указан в шапке
    pub semester: String,
    pub rows: Vec<Row>,
    /// подписи таблиц: «Группа 1 — с 23.10.2026 по 04.12.2026 (пятница, 6 ч в неделю)»
    pub parts: Vec<String>,
}

/// Одно задание из графика.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub date: String,
    /// work | test | lecture
    pub kind: String,
    /// «ПР», «ЛР», «КР» — у работ
    pub prefix: String,
    pub num: String,
    /// название без «ПР 1.»
    pub title: String,
    pub section: String,
    /// строка графика как есть
    pub text: String,
    /// таблица (подгруппа)
    pub part: usize,
}

// ------------------------------------------------------------------ даты

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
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

fn ymd(y: i64, m: u32, d: u32) -> Option<String> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1990..=2100).contains(&y) {
        return None;
    }
    // 31.02 и т. п. — неверная дата
    let (y2, m2, d2) = civil_from_days(days_from_civil(y, m, d));
    if (y2, m2, d2) != (y, m, d) {
        return None;
    }
    Some(format!("{:04}-{:02}-{:02}", y, m, d))
}

/// Сдвинуть дату «2026-11-20» на `n` дней.
pub fn add_days(date: &str, n: i64) -> String {
    let p = |a: usize, b: usize| date.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (p(0, 4), p(5, 7), p(8, 10)) else { return date.to_string() };
    let (y, m, d) = civil_from_days(days_from_civil(y, m as u32, d as u32) + n);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

const MONTHS: [&str; 12] = ["янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек"];

/// Дата из ячейки: «20.11.2026», «20.11.26», «20.11», «2026-11-20», «20 ноября», число Excel.
/// `start_year` — первый год учебного года (для дат без года).
pub fn parse_date(s: &str, start_year: i64) -> Option<String> {
    let s = s.trim().trim_end_matches(|c: char| c == 'г' || c == '.' || c.is_whitespace());
    if s.is_empty() {
        return None;
    }
    let year_for = |m: u32| if m >= 8 { start_year } else { start_year + 1 };
    // число Excel (дни с 30.12.1899)
    if s.chars().all(|c| c.is_ascii_digit() || c == '.') {
        if let Ok(v) = s.parse::<f64>() {
            if (30000.0..80000.0).contains(&v) {
                let (y, m, d) = civil_from_days(days_from_civil(1899, 12, 30) + v.floor() as i64);
                return ymd(y, m, d);
            }
        }
    }
    let nums: Vec<&str> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).collect();
    // ISO
    if nums.len() >= 3 && nums[0].len() == 4 {
        return ymd(nums[0].parse().ok()?, nums[1].parse().ok()?, nums[2].parse().ok()?);
    }
    // «20 ноября 2026»
    let low = s.to_lowercase();
    if let Some(mi) = MONTHS.iter().position(|m| low.contains(m)) {
        let d: u32 = nums.first()?.parse().ok()?;
        let m = mi as u32 + 1;
        let y = match nums.get(1) {
            Some(y) if y.len() == 4 => y.parse().ok()?,
            Some(y) if y.len() == 2 => 2000 + y.parse::<i64>().ok()?,
            _ => year_for(m),
        };
        return ymd(y, m, d);
    }
    if nums.len() >= 2 && nums[0].len() <= 2 && nums[1].len() <= 2 {
        let d: u32 = nums[0].parse().ok()?;
        let m: u32 = nums[1].parse().ok()?;
        let y = match nums.get(2) {
            Some(y) if y.len() == 4 => y.parse().ok()?,
            Some(y) if y.len() == 2 => 2000 + y.parse::<i64>().ok()?,
            None => year_for(m),
            _ => return None,
        };
        return ymd(y, m, d);
    }
    None
}

/// «1 семестр 2026/2027 учебного года» → («1 семестр 2026/27», 2026).
pub fn semester_of_head(lines: &[String]) -> (String, Option<i64>) {
    for l in lines {
        let low = l.to_lowercase();
        let Some(slash) = low.find('/') else { continue };
        let before: String = low[..slash].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
        let after: String = low[slash + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(y) = before.parse::<i64>() else { continue };
        if before.len() != 4 || !(after.len() == 2 || after.len() == 4) || !(1990..2100).contains(&y) {
            continue;
        }
        let sem = if let Some(i) = low.find("семестр") {
            let n: String = low[..i].trim_end().chars().rev().take_while(|c| c.is_ascii_digit()).collect();
            let n: String = if n.is_empty() {
                // «семестр 1»
                low[i + "семестр".len()..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect()
            } else {
                n.chars().rev().collect()
            };
            if n == "1" || n == "2" { format!("{} семестр {}/{:02}", n, y, (y + 1) % 100) } else { String::new() }
        } else {
            String::new()
        };
        return (sem, Some(y));
    }
    (String::new(), None)
}

// ------------------------------------------------------------------ чтение таблиц

/// Таблицы документа Word: строки → ячейки (абзацы ячейки через перевод строки)
/// и абзацы вне таблиц. Объединённые ячейки повторяются в каждой колонке.
/// Третье — сколько абзацев было до каждой таблицы.
pub fn docx_tables(bytes: &[u8]) -> Result<(Vec<String>, Vec<Vec<Vec<String>>>, Vec<usize>), String> {
    let zip = super::zip::ZipArchive::open(bytes)?;
    let xml = zip.read_string("word/document.xml").ok_or("В файле нет word/document.xml — это не документ Word")?;
    let mut paras: Vec<String> = Vec::new();
    let mut tables: Vec<Vec<Vec<String>>> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    let mut depth = 0usize;
    let mut row: Vec<String> = Vec::new();
    let mut prev_row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut para = String::new();
    let mut in_t = false;
    let (mut span, mut vcont) = (1usize, false);
    for tok in xml_iter(&xml) {
        match tok {
            Tok::Tag(t) => {
                let name = t.name.rsplit(':').next().unwrap_or(t.name);
                match name {
                    "tbl" if !t.closing => {
                        depth += 1;
                        if depth == 1 {
                            tables.push(Vec::new());
                            starts.push(paras.len());
                            prev_row.clear();
                        }
                    }
                    "tbl" => depth = depth.saturating_sub(1),
                    "tr" if depth == 1 && !t.closing => row.clear(),
                    "tr" if depth == 1 && t.closing => {
                        if let Some(tb) = tables.last_mut() {
                            tb.push(row.clone());
                        }
                        prev_row = std::mem::take(&mut row);
                    }
                    "tc" if depth == 1 && !t.closing => {
                        cell.clear();
                        span = 1;
                        vcont = false;
                    }
                    "gridSpan" if depth == 1 => span = t.attr("w:val").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 30),
                    "vMerge" if depth == 1 => vcont = t.attr("w:val").map(|v| v != "restart").unwrap_or(true),
                    "tc" if depth == 1 && t.closing => {
                        let mut text = cell.trim().to_string();
                        if vcont && text.is_empty() {
                            text = prev_row.get(row.len()).cloned().unwrap_or_default();
                        }
                        for _ in 0..span {
                            row.push(text.clone());
                        }
                    }
                    "t" => in_t = !t.closing && !t.self_closing,
                    "tab" if !t.closing => para.push(' '),
                    "br" | "cr" if !t.closing => para.push('\n'),
                    "p" if t.closing || t.self_closing => {
                        let p = std::mem::take(&mut para);
                        let p = p.trim();
                        if depth == 0 {
                            if !p.is_empty() {
                                paras.push(p.to_string());
                            }
                        } else if !p.is_empty() {
                            if !cell.is_empty() {
                                cell.push('\n');
                            }
                            cell.push_str(p);
                        }
                    }
                    _ => {}
                }
            }
            Tok::Text(s) => {
                if in_t {
                    para.push_str(&decode_entities(s));
                }
            }
        }
    }
    Ok((paras, tables, starts))
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

/// Колонки таблицы по шапке.
#[derive(Default, Debug)]
struct Cols {
    date: Option<usize>,
    kind: Option<usize>,
    nums: Option<usize>,
    topic: Option<usize>,
    hours: Option<usize>,
}

fn find_cols(head: &[String]) -> Option<Cols> {
    let h: Vec<String> = head.iter().map(|x| norm(x.trim())).collect();
    let date = h.iter().position(|x| x.contains("дата") || x == "число")?;
    let hours = h.iter().position(|x| x.starts_with("час") || x == "ч" || x.contains("кол-во час"));
    let topic = h.iter().position(|x| x.contains("тема") || x.contains("содержан") || x.contains("наименован") || x.contains("название"));
    let kind = h.iter().position(|x| x.starts_with("вид") || x.contains("тип занят") || x.contains("форма"));
    if topic.is_none() && kind.is_none() {
        return None;
    }
    // «№» рядом с темой — номера работ; первый «№» таблицы — номер занятия
    let numish = |x: &String| x == "№" || x.starts_with("№ ") || x.contains("номер") || x.starts_with("№ пр") || x == "n";
    let nums = topic.and_then(|t| if t > 0 && numish(&h[t - 1]) && Some(t - 1) != kind { Some(t - 1) } else { None }).or_else(|| {
        let after_kind = kind.map(|k| k + 1);
        after_kind.filter(|&i| i < h.len() && numish(&h[i]))
    });
    Some(Cols { date: Some(date), kind, nums, topic, hours })
}

// Word expands a horizontally merged cell across the row; Excel stores only its anchor.
// Restrict recognition to a heading (not a topic like «Тест по разделу …»).
fn section_marker(r: &[String]) -> Option<String> {
    let mut values = r.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
    let first = values.next()?;
    if values.any(|v| v != first) { return None; }
    let low = norm(first);
    if low == "без раздела" { return Some(String::new()); }
    let tail = low.strip_prefix("раздел")?;
    if !tail.starts_with(|c: char| c.is_whitespace() || c == ':' || c == '№') { return None; }
    Some(first.to_string())
}

/// Шапку ищем в первых строках; без шапки — угадываем колонку дат и самую «текстовую».
fn rows_of_table(table: &[Vec<String>], start_year: i64, part: usize, sch: &mut Schedule) {
    rows_of_table_from(table, start_year, part, "", sch);
}

fn rows_of_table_from(table: &[Vec<String>], start_year: i64, part: usize, initial_section: &str, sch: &mut Schedule) {
    let mut cols: Option<Cols> = None;
    let mut first = 0;
    for (i, r) in table.iter().enumerate().take(8) {
        if let Some(c) = find_cols(r) {
            cols = Some(c);
            first = i + 1;
            break;
        }
    }
    let cols = match cols {
        Some(c) => c,
        None => {
            // без шапки: колонка, где больше всего дат, и колонка с самым длинным текстом
            let width = table.iter().map(|r| r.len()).max().unwrap_or(0);
            let mut best = (0usize, 0usize);
            let mut longest = (0usize, 0usize);
            for c in 0..width {
                let dates = table.iter().filter(|r| r.get(c).map(|x| parse_date(x, start_year).is_some()).unwrap_or(false)).count();
                if dates > best.1 {
                    best = (c, dates);
                }
                let len: usize = table.iter().map(|r| r.get(c).map(|x| x.chars().count()).unwrap_or(0)).sum();
                if len > longest.1 {
                    longest = (c, len);
                }
            }
            if best.1 == 0 {
                return;
            }
            Cols { date: Some(best.0), topic: Some(longest.0), ..Default::default() }
        }
    };
    let get = |r: &Vec<String>, c: Option<usize>| c.and_then(|i| r.get(i)).map(|x| x.trim().to_string()).unwrap_or_default();
    let mut last_date = String::new();
    let mut section = initial_section.to_owned();
    for r in &table[first..] {
        if r.iter().all(|x| x.trim().is_empty()) {
            continue;
        }
        if let Some(label) = section_marker(r) {
            section = label;
            last_date.clear();
            continue;
        }
        let raw_date = get(r, cols.date);
        let topic = get(r, cols.topic);
        let kind = get(r, cols.kind);
        let mut nums = get(r, cols.nums);
        // объединённая ячейка «№ + Тема»: в «№» тот же текст, что в теме
        if !nums.is_empty() && (nums == topic || !nums.chars().any(|c| c.is_ascii_digit())) {
            nums.clear();
        }
        let date = match parse_date(&raw_date, start_year) {
            Some(d) => d,
            None => {
                // строка-раздел «Раздел 1. …» на всю ширину или продолжение предыдущей даты
                let same = r.iter().filter(|x| !x.trim().is_empty()).all(|x| x.trim() == r.iter().find(|y| !y.trim().is_empty()).map(|y| y.trim()).unwrap_or(""));
                if same || last_date.is_empty() || !raw_date.is_empty() || topic.is_empty() {
                    continue;
                }
                last_date.clone()
            }
        };
        last_date = date.clone();
        if topic.is_empty() && kind.is_empty() {
            continue;
        }
        let hours = get(r, cols.hours);
        sch.rows.push(Row { date, kind, nums, topic, section: section.clone(), hours: if hours.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.') { hours } else { String::new() }, part });
    }
}

fn finish_head(sch: &mut Schedule) -> i64 {
    sch.head.retain(|x| !x.trim().is_empty());
    sch.head.truncate(8);
    sch.title = sch.head.iter().find(|l| norm(l).contains("график") || norm(l).contains("дисциплин") || norm(l).contains("расписан")).cloned().or_else(|| sch.head.first().cloned()).unwrap_or_default();
    let (sem, y) = semester_of_head(&sch.head);
    sch.semester = sem;
    y.unwrap_or_else(|| {
        // текущий учебный год
        let today = super::report::today_str(); // «30.11.2026»
        let y: i64 = today.get(6..10).and_then(|x| x.parse().ok()).unwrap_or(2026);
        let m: u32 = today.get(3..5).and_then(|x| x.parse().ok()).unwrap_or(9);
        if m >= 8 { y } else { y - 1 }
    })
}

/// Прочитать график из файла (Word, Excel, CSV, текст с « | »).
pub fn read_file(name: &str, bytes: &[u8]) -> Result<Schedule, String> {
    let low = name.to_lowercase();
    let mut sch = Schedule::default();
    if low.ends_with(".docx") || low.ends_with(".docm") {
        let (paras, tables, starts) = docx_tables(bytes)?;
        // подпись таблицы — абзац прямо над ней («Группа 1 — с … по …»), но не шапка с семестром
        let is_label = |p: &str| {
            let l = norm(p);
            p.chars().count() < 160 && !l.contains("график") && !l.contains("дисциплин") && !l.contains("семестр") && !l.contains("учебн")
        };
        let first = starts.first().copied().unwrap_or(paras.len());
        let mut labels: Vec<String> = Vec::new();
        for (k, &st) in starts.iter().enumerate() {
            let from = if k == 0 { 0 } else { starts[k - 1] };
            let lab = if st > from && is_label(&paras[st - 1]) { paras[st - 1].clone() } else { String::new() };
            labels.push(lab);
        }
        let head_end = if labels.first().map(|l| !l.is_empty()).unwrap_or(false) { first - 1 } else { first };
        sch.head = paras[..head_end.min(paras.len())].iter().take(8).cloned().collect();
        let y = finish_head(&mut sch);
        let mut part = 0;
        for (k, t) in tables.iter().enumerate() {
            let before = sch.rows.len();
            rows_of_table(t, y, part, &mut sch);
            if sch.rows.len() > before {
                let lab = labels[k].clone();
                sch.parts.push(if lab.is_empty() { format!("Таблица {}", part + 1) } else { lab });
                part += 1;
            }
        }
        if tables.is_empty() {
            return Err("В документе нет таблицы. Нужна таблица с колонками «Дата», «Вид занятия», «Тема» — скачайте шаблон.".into());
        }
    } else if low.ends_with(".xlsx") || low.ends_with(".csv") || low.ends_with(".txt") || low.ends_with(".tsv") {
        let sheets: Vec<(String, Vec<Vec<String>>)> = if low.ends_with(".xlsx") {
            super::docview::xlsx_table_rows(bytes)?
        } else if low.ends_with(".txt") && super::text::decode_bytes(bytes).contains(" | ") {
            vec![(String::new(), super::text::decode_bytes(bytes).lines().map(|l| l.split(" | ").map(|c| c.trim().to_string()).collect()).collect())]
        } else {
            vec![(String::new(), super::moodle::table_rows(name, bytes))]
        };
        let mut y = None;
        let mut part = 0;
        for (sheet, table) in &sheets {
            if !table.iter().take(8).any(|r| find_cols(r).is_some()) {
                continue;
            }
            // строки до шапки — заголовок
            let hi = table.iter().position(|r| find_cols(r).is_some()).unwrap_or(0);
            if sch.head.is_empty() {
                sch.head = table[..hi].iter().map(|r| r.iter().filter(|c| !c.trim().is_empty()).cloned().collect::<Vec<_>>().join(" ")).collect();
                // «Заголовок. Подзаголовок. Группа 1 — с …» из одной ячейки — на строки
                if sch.head.len() == 1 && sch.head[0].contains(". ") {
                    sch.head = sch.head[0].split(". ").map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && !x.contains(" — с ")).collect();
                }
            }
            let yy = *y.get_or_insert_with(|| finish_head(&mut sch));
            let before = sch.rows.len();
            rows_of_table(table, yy, part, &mut sch);
            if sch.rows.len() > before {
                let lab = if sheet.is_empty() || sheet == "График" || sheet.starts_with("Лист") || sheet.starts_with("Sheet") { format!("Таблица {}", part + 1) } else { sheet.clone() };
                sch.parts.push(lab);
                part += 1;
            }
        }
    } else if low.ends_with(".doc") || low.ends_with(".xls") || low.ends_with(".odt") || low.ends_with(".ods") {
        return Err("Сохраните график как .docx или .xlsx (Файл → Сохранить как) и загрузите снова.".into());
    } else {
        return Err("Поддерживаются графики в Word (.docx), Excel (.xlsx), CSV и фото".into());
    }
    if sch.rows.is_empty() {
        return Err("В таблице не нашлось строк с датами. Проверьте, что есть колонки «Дата» и «Тема» — или скачайте шаблон.".into());
    }
    Ok(sch)
}

pub const SYSTEM_VISION: &str = "Ты переписываешь с фотографии или скана график (расписание) занятий преподавателя. Перепиши шапку над таблицей и ВСЕ строки таблицы по порядку. Формат ответа строго такой:\nШАПКА: первая строка над таблицей\nШАПКА: следующая строка (название дисциплины, группа, специальность, семестр, учебный год)\nЧАСТЬ: подпись прямо над таблицей, если есть (например «Группа 1 — с 23.10.2026 по 04.12.2026»)\nДата | Часы | Вид занятия | № | Тема\n20.11.2026 | 6 | Лекция / Практика | 1, 2 | Лекция 1. Название / ПР 1. Название / ПР 2. Название\n…\nЕсли таблиц несколько (подгруппы) — перед каждой пиши свою строку «ЧАСТЬ:». Объединённую строку «Раздел N. Название» перед занятиями перепиши отдельной строкой без колонок, даты и часов. Даты пиши полностью ДД.ММ.ГГГГ. Если в ячейке несколько тем или видов занятия — раздели их знаком « / »; одна тема, перенесённая на следующую строку ячейки, — это одна тема, пиши её целиком. Номера работ («ПР 4.1») переписывай точно. Колонку «№» с номерами работ переноси как есть, пустую оставь пустой. Колонки «№ занятия» и «День» не нужны. Если ячейка объединена на несколько колонок — пиши текст в колонку «Тема». Неразборчивое восстанови по смыслу. Ничего не добавляй от себя и не пиши пояснений.";

/// Разобрать ответ нейросети (строки « | »).
#[cfg(test)]
fn from_vision_text(t: &str) -> Schedule {
    vision_page(t, "")
}

fn vision_page(t: &str, previous_section: &str) -> Schedule {
    let mut sch = Schedule::default();
    let head_row = || vec!["Дата".to_string(), "Часы".into(), "Вид занятия".into(), "№".into(), "Тема".into()];
    let mut tables: Vec<(String, Vec<Vec<String>>)> = vec![(String::new(), vec![head_row()])];
    for line in t.lines() {
        let l = line.trim().trim_matches('`').trim();
        if l.is_empty() {
            continue;
        }
        if let Some(h) = l.strip_prefix("ШАПКА:") {
            sch.head.push(h.trim().to_string());
            continue;
        }
        if let Some(h) = l.strip_prefix("ЧАСТЬ:") {
            if tables.last().map(|t| t.1.len() > 1).unwrap_or(false) {
                tables.push((h.trim().to_string(), vec![head_row()]));
            } else if let Some(t) = tables.last_mut() {
                t.0 = h.trim().to_string();
            }
            continue;
        }
        let cells: Vec<String> = l.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect();
        if let Some(label) = section_marker(&cells) {
            tables.last_mut().unwrap().1.push(vec![if label.is_empty() { "Без раздела".into() } else { label }]);
            continue;
        }
        if cells.len() < 2 || find_cols(&cells).is_some() || cells.iter().all(|c| c.chars().all(|x| x == '-' || x == ':' || x == ' ')) {
            continue;
        }
        let mut row = cells;
        // меньше колонок — тема последняя, остальное пусто
        while row.len() < 5 {
            let last = row.pop().unwrap_or_default();
            row.push(String::new());
            row.push(last);
        }
        // « / » между темами и видами — новые строки
        let topic = row[4..].join(" | ");
        row[4] = topic.split(" / ").map(|x| x.trim()).collect::<Vec<_>>().join("\n");
        row[2] = row[2].split(" / ").map(|x| x.trim()).collect::<Vec<_>>().join("\n");
        row.truncate(5);
        tables.last_mut().unwrap().1.push(row);
    }
    let y = finish_head(&mut sch);
    let mut part = 0;
    for (lab, t) in &tables {
        let before = sch.rows.len();
        let carry = if part == 0 && lab.is_empty() { previous_section } else { "" };
        rows_of_table_from(t, y, part, carry, &mut sch);
        if sch.rows.len() > before {
            sch.parts.push(if lab.is_empty() { format!("Таблица {}", part + 1) } else { lab.clone() });
            part += 1;
        }
    }
    sch
}

/// График с фотографий.
#[cfg(not(feature = "journal-only"))]
pub fn read_photos(core: &std::sync::Arc<super::core::Core>, images: &[(String, String)]) -> Result<Schedule, String> {
    if images.is_empty() {
        return Err("Выберите фото графика".into());
    }
    let mut all = Schedule::default();
    for (i, img) in images.iter().enumerate() {
        (core.emit)("gen", Json::obj().with("done", i).with("total", images.len()).with("msg", format!("Нейросеть читает фото {} из {}", i + 1, images.len())).to_string());
        let ask = format!("Перепиши график занятий с этого фото (страница {} из {}).", i + 1, images.len());
        let t = super::grader::vision_text(core, SYSTEM_VISION, &ask, std::slice::from_ref(img), false)?;
        let t = super::json::strip_think(&t);
        let s = vision_page(&t, all.rows.last().map(|r| r.section.as_str()).unwrap_or(""));
        if all.head.is_empty() {
            all.head = s.head.clone();
            all.title = s.title.clone();
            all.semester = s.semester.clone();
        }
        // таблица, начатая на прошлой странице, продолжается без новой подписи
        let shift = if all.parts.is_empty() { 0 } else if s.parts.first().map(|p| p.starts_with("Таблица ")).unwrap_or(true) { all.parts.len() - 1 } else { all.parts.len() };
        for (k, p) in s.parts.iter().enumerate() {
            if k + shift >= all.parts.len() {
                all.parts.push(p.clone());
            }
        }
        all.rows.extend(s.rows.into_iter().map(|mut r| { r.part += shift; r }));
    }
    if all.rows.is_empty() {
        return Err("Нейросеть не нашла на фото строк с датами. Сфотографируйте таблицу ровнее и ближе или загрузите файл.".into());
    }
    Ok(all)
}

// ------------------------------------------------------------------ строки → задания

/// Префикс и номер работы в начале строки: «ПР 1.», «Практическая работа №3», «ЛР-2».
fn work_head(line: &str) -> Option<(String, String, usize)> {
    let low = norm(line);
    const PREF: [(&str, &str); 12] = [
        ("практическая работа", "ПР"),
        ("практическое занятие", "ПР"),
        ("практическая", "ПР"),
        ("лабораторная работа", "ЛР"),
        ("лабораторное занятие", "ЛР"),
        ("контрольная работа", "КР"),
        ("самостоятельная работа", "СР"),
        ("п/р", "ПР"),
        ("л/р", "ЛР"),
        ("пр", "ПР"),
        ("лр", "ЛР"),
        ("кр", "КР"),
    ];
    for (p, code) in PREF {
        if !low.starts_with(p) {
            continue;
        }
        let rest = &low[p.len()..];
        let skip = rest.len() - rest.trim_start_matches(|c: char| c == ' ' || c == '№' || c == '-' || c == '.' || c == '\u{a0}').len();
        let mut num: String = rest[skip..].chars().take_while(|c| c.is_ascii_digit()).collect();
        if num.is_empty() {
            continue;
        }
        // «ПР 4.1.» — подномер работы (но не «ПР 4. Название»)
        let tail = &rest[skip + num.len()..];
        if let Some(t2) = tail.strip_prefix('.') {
            let sub: String = t2.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !sub.is_empty() && sub.len() <= 2 {
                num = format!("{}.{}", num, sub);
            }
        }
        let end = p.len() + skip + num.len();
        // «ПР 1.1» — номер с точкой не разбираем, «ПР1а» — тоже работа 1
        return Some((code.to_string(), num, end));
    }
    None
}

fn is_test_text(low: &str) -> bool {
    low.contains("тест") || low.contains("quiz") || low.contains("контроль за") || low.contains("итоговый контроль") || low.contains("рубежный контроль") || low.contains("зачет") || low.contains("экзамен") || low.contains("аттестац") || low.contains("промежуточный контроль")
}

/// Разрезать текст ячейки на темы: по строкам, « / » и перед «ПР N» / «Тестирование…» внутри строки.
pub fn split_topics(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // строка с маленькой буквы — продолжение предыдущей темы, перенесённой в ячейке
    let mut lines: Vec<String> = Vec::new();
    for l in text.split('\n').flat_map(|l| l.split(" / ")) {
        let l = l.trim();
        if l.is_empty() {
            continue;
        }
        match (l.chars().next().map(|c| c.is_lowercase()).unwrap_or(false), lines.last_mut()) {
            (true, Some(prev)) => {
                prev.push(' ');
                prev.push_str(l);
            }
            _ => lines.push(l.to_string()),
        }
    }
    for part in &lines {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        // границы внутри строки (из Excel переводы строк приходят пробелами)
        let mut cuts: Vec<usize> = Vec::new();
        let idx: Vec<(usize, char)> = part.char_indices().collect();
        for (k, &(i, _)) in idx.iter().enumerate() {
            if i == 0 || k == 0 || !idx[k - 1].1.is_whitespace() {
                continue;
            }
            let rest = &part[i..];
            let is_work = work_head(rest).is_some() && rest.chars().next().map(|c| c.is_uppercase()).unwrap_or(false);
            let is_lect = ["Лекция ", "Лекция№", "Лек. "].iter().any(|w| rest.starts_with(w)) && rest.chars().skip(6).take(4).any(|c| c.is_ascii_digit());
            let is_test = is_lect || ["Тестирование", "Тест ", "Тест№", "Контроль за", "Итоговый контроль", "Итоговое тестирование", "Зачёт", "Зачет", "Экзамен", "Дифференцированный зачёт", "Дифференцированный зачет"].iter().any(|w| rest.starts_with(w));
            if !(is_work || is_test) {
                continue;
            }
            // левая часть должна быть содержательной, а не «ПР 5.» перед «Контроль версий»
            let from = cuts.last().copied().unwrap_or(0);
            let left = part[from..i].trim();
            let left_body = match work_head(left) {
                Some((_, _, end)) => left[end..].trim_matches(|c: char| c == '.' || c == ':' || c == ' ' || c == '-' || c == '–' || c == '—').to_string(),
                None => left.to_string(),
            };
            if left_body.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
                cuts.push(i);
            }
        }
        let mut from = 0;
        for c in cuts.into_iter().chain(std::iter::once(part.len())) {
            let s = part[from..c].trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
            from = c;
        }
    }
    out
}

fn num_list(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for p in s.split(|c: char| c == ',' || c == ';' || c == ' ' || c == '/').filter(|x| !x.trim().is_empty()) {
        let p = p.trim().trim_start_matches('№');
        if let Some((a, b)) = p.split_once(|c: char| c == '-' || c == '–' || c == '—') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                if a <= b && b - a < 30 {
                    out.extend((a..=b).map(|x| x.to_string()));
                    continue;
                }
            }
        }
        let n: String = p.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect::<String>().trim_matches('.').to_string();
        if !n.is_empty() {
            out.push(n);
        }
    }
    out
}

fn clean_title(s: &str) -> String {
    s.trim_matches(|c: char| c == '.' || c == ':' || c == ' ' || c == '-' || c == '–' || c == '—' || c == '\u{a0}').trim().to_string()
}

/// Задания из строк графика.
pub fn items(sch: &Schedule) -> Vec<Item> {
    let mut out = Vec::new();
    for r in &sch.rows {
        let kind = norm(&r.kind);
        let lecture_row = kind.contains("лекц") || kind.contains("теор") || kind.contains("консульт");
        let lab_row = kind.contains("лаб");
        let practice_row = kind.contains("практ") || lab_row || kind.contains("семин");
        let test_row = is_test_text(&kind) || kind.contains("контрол");
        let mut nums = num_list(&r.nums).into_iter();
        let topics = split_topics(&r.topic);
        let topics = if topics.is_empty() { vec![r.kind.clone()] } else { topics };
        let single = topics.len() == 1;
        for line in &topics {
            let low = norm(line);
            if let Some((prefix, num, end)) = work_head(line) {
                // номер указан в теме — номера в колонке «№» идут по порядку, пропускаем один
                nums.next();
                if prefix == "КР" && is_test_text(&low) {
                    out.push(Item { date: r.date.clone(), kind: "test".into(), prefix: String::new(), num: String::new(), title: line.clone(), text: line.clone(), section: r.section.clone(), part: r.part });
                } else {
                    out.push(Item { date: r.date.clone(), kind: "work".into(), prefix, num, title: clean_title(&line[end..]), text: line.clone(), section: r.section.clone(), part: r.part });
                }
                continue;
            }
            if is_test_text(&low) || (test_row && !practice_row && !lecture_row) {
                out.push(Item { date: r.date.clone(), kind: "test".into(), prefix: String::new(), num: String::new(), title: line.clone(), text: line.clone(), section: r.section.clone(), part: r.part });
                continue;
            }
            if practice_row && !lecture_row {
                let rest: Vec<String> = nums.by_ref().collect();
                let rest = if rest.is_empty() { vec![String::new()] } else { rest };
                // одна тема на несколько номеров — каждая работа с этим названием
                let take: Vec<String> = if single { rest } else { rest.into_iter().take(1).collect() };
                for n in take {
                    out.push(Item { date: r.date.clone(), kind: "work".into(), prefix: if lab_row { "ЛР".into() } else { "ПР".into() }, num: n, title: clean_title(line), text: line.clone(), section: r.section.clone(), part: r.part });
                }
                continue;
            }
            out.push(Item { date: r.date.clone(), kind: "lecture".into(), prefix: String::new(), num: String::new(), title: line.clone(), text: line.clone(), section: r.section.clone(), part: r.part });
        }
    }
    out
}

// ------------------------------------------------------------------ сопоставление с журналом

/// Ключи темы для сопоставления: «пр:1», «тест:р1», «тест:итог», «txt:…».
pub fn keys_of(code: &str, title: &str, kind: &str) -> Vec<String> {
    let mut k = Vec::new();
    for src in [code, title] {
        if let Some((p, n, _)) = work_head(src.trim()) {
            k.push(format!("{}:{}", norm(&p), n.trim_start_matches('0')));
        }
    }
    let both = norm(&format!("{} {}", code, title));
    if kind == "test" || is_test_text(&both) {
        let num_after = |w: &str| -> Option<String> {
            let i = both.find(w)? + w.len();
            let n: String = both[i..].chars().skip_while(|c| c.is_alphabetic() || *c == ' ' || *c == '№' || *c == '.').take_while(|c| c.is_ascii_digit()).collect();
            if n.is_empty() { None } else { Some(n) }
        };
        for (w, s) in [("раздел", "р"), ("модул", "м"), ("тем", "т")] {
            if let Some(n) = num_after(w) {
                k.push(format!("тест:{}{}", s, n));
            }
        }
        // «Тест Р1», «Тест М2»
        for (i, _) in both.match_indices("тест ") {
            let rest = &both[i + "тест ".len()..];
            let mut ch = rest.chars();
            let first = ch.next();
            let n: String = ch.clone().take_while(|c| c.is_ascii_digit()).collect();
            if let Some(f) = first {
                if (f == 'р' || f == 'м' || f == 'т') && !n.is_empty() {
                    k.push(format!("тест:{}{}", f, n));
                }
            }
            let n: String = rest.trim_start_matches('№').trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
            if !n.is_empty() {
                k.push(format!("тест:{}", n));
            }
        }
        if both.contains("итог") || both.contains("за семестр") || both.contains("семестров") || both.contains("промежуточн") || both.contains("зачет") || both.contains("экзамен") || both.contains("контроль за") {
            k.push("тест:итог".into());
        }
    }
    let letters: String = both.chars().filter(|c| c.is_alphanumeric()).collect();
    if !letters.is_empty() {
        k.push(format!("txt:{}", letters));
    }
    k
}

fn item_keys(it: &Item) -> Vec<String> {
    let mut k = Vec::new();
    if it.kind == "work" && !it.num.is_empty() {
        k.push(format!("{}:{}", norm(&it.prefix), it.num.trim_start_matches('0')));
    } else {
        k = keys_of(&it.title, "", &it.kind);
        // «Тестирование по разделу №1» ↔ «Тест 1» — после точных совпадений
        if let Some(r) = k.iter().find(|x| x.starts_with("тест:р") || x.starts_with("тест:м")).cloned() {
            k.push(format!("тест:{}", &r["тест:р".len()..]));
        }
    }
    k
}

/// Новый шифр: в стиле уже существующих шифров группы («ПР1» или «ПР 1»).
fn new_code(it: &Item, existing: &[String]) -> String {
    if it.kind == "work" && !it.num.is_empty() {
        let spaced = existing.iter().any(|c| work_head(c).map(|(_, _, _)| c.contains(' ')).unwrap_or(false) && c.split_whitespace().count() == 2);
        return if spaced { format!("{} {}", it.prefix, it.num) } else { format!("{}{}", it.prefix, it.num) };
    }
    let t: String = it.title.chars().take(60).collect();
    t.trim().to_string()
}

#[derive(Clone, Debug, Default)]
pub struct Opts {
    /// none | next | days | same
    pub deadline: String,
    pub days: i64,
    /// тесты — срок в день теста
    pub tests_same: bool,
    /// заменить уже указанные даты
    pub overwrite: bool,
    /// создать темы, которых нет в журнале
    pub create: bool,
    /// какая таблица (подгруппа) графика; None — все
    pub part: Option<usize>,
}

/// План: что поменяется в журнале группы.
pub fn plan(j: &Journal, group: &str, sch: &Schedule, o: &Opts) -> Json {
    let list: Vec<Item> = items(sch).into_iter().filter(|i| o.part.map(|p| p == i.part).unwrap_or(true)).collect();
    let has_sections = sch.rows.iter().any(|r| o.part.is_none_or(|p| p == r.part) && !r.section.is_empty());
    let codes = j.codes_of(group);
    let keyed: Vec<(String, Vec<String>)> = codes.iter().map(|c| {
        let t = j.topic(group, c);
        (c.clone(), keys_of(super::journal::topic_label(c), &t.title, &j.kind_of(group, c)))
    }).collect();
    let mut dates: Vec<String> = sch.rows.iter().filter(|r| o.part.map(|p| p == r.part).unwrap_or(true)).map(|r| r.date.clone()).collect();
    dates.sort();
    dates.dedup();
    let mut out = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for it in &list {
        let mut row = Json::obj()
            .with("date", it.date.as_str())
            .with("kind", it.kind.as_str())
            .with("num", it.num.as_str())
            .with("prefix", it.prefix.as_str())
            .with("title", it.title.as_str())
            .with("text", it.text.as_str());
        if has_sections { row = row.with("section", it.section.as_str()); }
        if it.kind == "lecture" {
            out.push(row.with("action", "skip"));
            continue;
        }
        let keys = item_keys(it);
        let mut found: Option<String> = None;
        let mut ambiguous = false;
        for k in &keys {
            let hits: Vec<_> = keyed.iter().filter(|(c, ks)| ks.contains(k) && !used.contains(c)).collect();
            match hits.as_slice() {
                [] => continue,
                [(c, _)] => found = Some(c.clone()),
                _ => {
                    let term = j.semester_for(group, &it.date);
                    let scoped: Vec<_> = hits.iter().filter(|(c, _)| {
                        let t = j.topic(group, c);
                        !term.is_empty() && j.topic_dates(group, c, &t, 0).1 == term
                    }).collect();
                    if let [(c, _)] = scoped.as_slice() { found = Some(c.clone()); }
                    else { ambiguous = true; }
                }
            }
            break;
        }
        let code = found.clone().unwrap_or_else(|| new_code(it, &codes));
        if found.is_some() {
            used.push(code.clone());
        }
        let deadline = if it.kind == "test" {
            if o.tests_same || o.deadline == "same" { format!("{}T23:59", it.date) } else { String::new() }
        } else {
            match o.deadline.as_str() {
                "same" => format!("{}T23:59", it.date),
                "days" => format!("{}T23:59", add_days(&it.date, o.days.clamp(0, 365))),
                "next" => {
                    let next = dates.iter().find(|d| d.as_str() > it.date.as_str()).cloned().unwrap_or_else(|| add_days(&it.date, 7));
                    format!("{}T23:59", next)
                }
                _ => String::new(),
            }
        };
        let old = j.topic(group, &code);
        let action = if ambiguous { "skip" } else if found.is_some() { "update" } else if o.create { "create" } else { "skip" };
        row = row
            .with("code", code.as_str())
            .with("code_label", super::journal::topic_label(&code))
            .with("ambiguous", ambiguous)
            .with("exists", found.is_some())
            .with("old_issued", old.issued.as_str())
            .with("old_deadline", old.deadline.as_str())
            .with("issued", if !o.overwrite && !old.issued.is_empty() { old.issued.clone() } else { it.date.clone() })
            .with("deadline", if !o.overwrite && !old.deadline.is_empty() || deadline.is_empty() { old.deadline.clone() } else { deadline })
            .with("action", action);
        out.push(row);
    }
    Json::obj()
        .with("title", sch.title.as_str())
        .with("head", Json::Arr(sch.head.iter().map(|h| Json::from(h.as_str())).collect()))
        .with("semester", sch.semester.as_str())
        .with("rows", sch.rows.len())
        .with("parts", Json::Arr(sch.parts.iter().map(|h| Json::from(h.as_str())).collect()))
        .with("items", Json::Arr(out))
}

/// Применить выбранные строки плана: [{code, kind, title, issued, deadline}].
pub fn apply(j: &mut Journal, group: &str, items: &[Json], semester: &str) -> (usize, usize) {
    let (mut upd, mut created) = (0, 0);
    j.ensure_group(group);
    for it in items {
        let requested = it.get("code").str_or("").trim().to_string();
        if requested.is_empty() { continue; }
        let issued = it.get("issued").str_or("");
        let deadline = it.get("deadline").str_or("");
        let label = super::journal::topic_label(&requested);
        let explicit = it.get("topic_key").str_or("");
        let code = if !explicit.is_empty() && j.codes_of(group).iter().any(|key| key == &explicit && super::journal::topic_label(key) == label) {
            explicit
        } else {
            let keys = j.topic_keys_named(group, label);
            match keys.as_slice() {
                [] if requested == label => requested,
                [key] => key.clone(),
                _ => continue, // Нельзя изменять одну из одноимённых тем наугад.
            }
        };
        let exists = j.codes_of(group).contains(&code);
        let mut t: Topic = j.topic(group, &code);
        let before = t.clone();
        // Omitted in a legacy flat schedule; explicit empty means «Без раздела».
        if !it.get("section").is_null() {
            t.section = it.get("section").str_or("").trim().to_owned();
        }
        if !issued.is_empty() {
            t.issued = issued.clone();
        }
        if !deadline.is_empty() {
            t.deadline = deadline;
        }
        let kind = it.get("kind").str_or("");
        if !exists {
            if kind == "test" || kind == "work" {
                if kind != super::journal::auto_kind(super::journal::topic_label(&code), "") {
                    t.kind = kind.clone();
                }
            }
            let title = it.get("title").str_or("");
            if !title.is_empty() && title != super::journal::topic_label(&code) {
                t.title = title;
            }
            if t.short.is_empty() {
                t.short = super::journal::auto_short(super::journal::topic_label(&code), &t.title);
            }
        } else if t.title.is_empty() {
            let title = it.get("title").str_or("");
            if !title.is_empty() && title != super::journal::topic_label(&code) {
                t.title = title;
            }
        }
        if !semester.is_empty() && t.semester.is_empty() && j.semester_for(group, &t.issued) != semester {
            t.semester = semester.to_string();
        }
        if t != before || !exists {
            if t.is_empty() {
                t.kind = super::journal::auto_kind(super::journal::topic_label(&code), "").to_string();
            }
            j.set_topic(group, &code, t);
            if exists { upd += 1 } else { created += 1 }
        }
    }
    (upd, created)
}

/// График из журнала: темы групп с датами выдачи — по таблице на группу.
pub fn from_journal(j: &Journal, groups: &[String], subject: &str) -> Schedule {
    let mut sch = Schedule::default();
    sch.title = if subject.is_empty() { "График занятий".into() } else { format!("График занятий по дисциплине «{}»", subject) };
    sch.head = vec![sch.title.clone()];
    let mut sems: Vec<String> = Vec::new();
    for (k, g) in groups.iter().enumerate() {
        sch.parts.push(g.clone());
        // дата: заданная в теме или первой оценки
        let mut by_date: std::collections::BTreeMap<(String, String), Vec<(String, String, String)>> = std::collections::BTreeMap::new();
        for code in j.codes_of(g) {
            let t = j.topic(g, &code);
            let kind = j.kind_of(g, &code);
            if kind == "custom" || (!subject.is_empty() && !t.subject.is_empty() && t.subject != subject) {
                continue;
            }
            let date = if t.issued.len() >= 10 {
                t.issued[..10].to_string()
            } else {
                match j.entries.iter().filter(|e| &e.group == g && e.code == code && e.date > 0).map(|e| e.date).min() {
                    Some(d) => super::core::ymd(d as i64),
                    None => continue,
                }
            };
            let sem = j.semester_for(g, &date);
            if !sems.contains(&sem) {
                sems.push(sem);
            }
            by_date.entry((date, t.section.clone())).or_default().push((super::journal::topic_label(&code).to_owned(), t.title.clone(), kind));
        }
        for ((date, section), list) in by_date {
            let mut kinds: Vec<&str> = Vec::new();
            let mut nums: Vec<String> = Vec::new();
            let mut lines: Vec<String> = Vec::new();
            for (code, title, kind) in &list {
                if kind == "test" {
                    if !kinds.contains(&"Тест") { kinds.push("Тест") }
                    lines.push(if title.is_empty() { code.clone() } else { title.clone() });
                } else {
                    if !kinds.contains(&"Практика") { kinds.insert(0, "Практика") }
                    if let Some((_, n, _)) = work_head(code) {
                        nums.push(n);
                    }
                    lines.push(if title.is_empty() { code.clone() } else { format!("{}. {}", code, title) });
                }
            }
            sch.rows.push(Row { date, section, kind: kinds.join("\n"), nums: nums.join(", "), topic: lines.join("\n"), hours: String::new(), part: k });
        }
    }
    if sems.len() == 1 && !sems[0].is_empty() {
        let full = sems[0].replace("/", "/20");
        sch.head.push(format!("{} учебного года", full));
        sch.semester = sems[0].clone();
    }
    sch
}

// ------------------------------------------------------------------ шаблон

const T_HEADS: [&str; 7] = ["№", "Дата", "День", "Часы", "Вид занятия", "№", "Тема"];

const T_HELP: [&str; 8] = [
    "Как заполнять: одна строка — одно занятие (учебный день). Дата — ДД.ММ.ГГГГ.",
    "Перед первым занятием раздела можно вставить объединённую строку «Раздел 1. Название» на всю ширину. Она не имеет даты, номера и часов.",
    "«Вид занятия» — что будет на занятии, каждое с новой строки: Лекция, Практика, Лабораторная, Тест. Лекции в журнал не попадают.",
    "Колонка «№» — номера практических работ этого занятия через запятую: «3, 4» или «4.1, 4.2».",
    "«Тема» — каждая лекция, работа и тест с новой строки и со своим шифром: «Лекция 3. …», «ПР 3. …», «ПР 4.1. …», «Тестирование по разделу №1», «Итоговое тестирование».",
    "Если подгрупп несколько — у каждой своя таблица, а над ней строка «Группа 1 — с … по …». При загрузке выберете, какая таблица для какой группы журнала.",
    "Колонки «№» (первая), «День» и «Часы» приложению не нужны, их можно не заполнять.",
    "Готовый график загрузите в журнал: Журнал → «График занятий» → «Из файла».",
];

const WD: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
const WD_FULL: [&str; 7] = ["понедельник", "вторник", "среда", "четверг", "пятница", "суббота", "воскресенье"];

fn wd_index(date: &str) -> Option<usize> {
    let p = |a: usize, b: usize| date.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (p(0, 4), p(5, 7), p(8, 10)) else { return None };
    // 1970-01-01 — четверг
    Some(((days_from_civil(y, m as u32, d as u32) + 3).rem_euclid(7)) as usize)
}

/// День недели «2026-11-20» → «пт».
pub fn weekday(date: &str) -> &'static str {
    wd_index(date).map(|i| WD[i]).unwrap_or("")
}

fn dmy(date: &str) -> String {
    if date.len() >= 10 { format!("{}.{}.{}", &date[8..10], &date[5..7], &date[0..4]) } else { date.to_string() }
}

/// Подпись таблицы: «Группа 1 — с 23.10.2026 по 04.12.2026 (пятница, 6 ч в неделю)».
pub fn part_label(name: &str, rows: &[&Row]) -> String {
    let name = name.trim();
    if name.contains(" — с ") || rows.is_empty() {
        return name.to_string();
    }
    let first = rows.iter().map(|r| r.date.as_str()).min().unwrap_or("");
    let last = rows.iter().map(|r| r.date.as_str()).max().unwrap_or("");
    let mut days: Vec<usize> = rows.iter().filter_map(|r| wd_index(&r.date)).collect();
    days.sort();
    days.dedup();
    let days_s = match days.len() {
        0 => String::new(),
        1 => WD_FULL[days[0]].to_string(),
        _ => { let v: Vec<&str> = days.iter().map(|d| WD_FULL[*d]).collect(); format!("{} и {}", v[..v.len() - 1].join(", "), v[v.len() - 1]) }
    };
    // часов в неделю — чаще всего встречающаяся сумма за неделю
    let mut weeks: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
    for r in rows {
        let p = |a: usize, b: usize| r.date.get(a..b).and_then(|x| x.parse::<i64>().ok());
        if let (Some(y), Some(m), Some(d), Ok(h)) = (p(0, 4), p(5, 7), p(8, 10), r.hours.replace(',', ".").parse::<f64>()) {
            *weeks.entry((days_from_civil(y, m as u32, d as u32) + 3).div_euclid(7)).or_default() += h;
        }
    }
    let mut cnt: Vec<(String, usize)> = Vec::new();
    for h in weeks.values() {
        let k = super::core::fmt_grade(*h);
        match cnt.iter_mut().find(|x| x.0 == k) { Some(x) => x.1 += 1, None => cnt.push((k, 1)) }
    }
    let per_week = cnt.iter().max_by_key(|x| x.1).map(|x| x.0.clone());
    let mut extra: Vec<String> = Vec::new();
    if !days_s.is_empty() {
        extra.push(days_s);
    }
    if let Some(h) = per_week {
        extra.push(format!("{} ч в неделю", h));
    }
    let span = format!("с {} по {}", dmy(first), dmy(last));
    let base = if name.is_empty() { span } else { format!("{} — {}", name, span) };
    if extra.is_empty() { base } else { format!("{} ({})", base, extra.join(", ")) }
}

/// Строки документа: №, Дата, День, Часы, Вид, №, Тема.
fn doc_rows(rows: &[&Row]) -> Vec<Vec<String>> {
    rows.iter().enumerate().map(|(i, r)| vec![(i + 1).to_string(), dmy(&r.date), weekday(&r.date).to_string(), r.hours.clone(), r.kind.clone(), r.nums.clone(), r.topic.clone()]).collect()
}

/// Позиции разделителей в пределах одной подгруппы; сквозные номера занятий не меняются.
fn dividers(rows: &[&Row]) -> Vec<(usize, String)> {
    let mut headings = Vec::new();
    let mut prev = "";
    for (i, row) in rows.iter().enumerate() {
        let cur = row.section.trim();
        if cur != prev {
            headings.push((i, if cur.is_empty() { "Без раздела".into() } else { cur.into() }));
            prev = cur;
        }
    }
    headings
}

/// Таблицы по подгруппам: (подпись, строки).
fn parts_of(sch: &Schedule) -> Vec<(String, Vec<&Row>)> {
    let n = sch.rows.iter().map(|r| r.part + 1).max().unwrap_or(0).max(sch.parts.len()).max(1);
    (0..n)
        .map(|k| {
            let rows: Vec<&Row> = sch.rows.iter().filter(|r| r.part == k).collect();
            let name = sch.parts.get(k).cloned().unwrap_or_default();
            let name = if name.starts_with("Таблица ") { String::new() } else { name };
            (if n == 1 && name.is_empty() { String::new() } else { part_label(&name, &rows) }, rows)
        })
        .filter(|(_, r)| !r.is_empty() || n == 1)
        .collect()
}

fn head_lines(sch: &Schedule) -> (String, String) {
    let title = if sch.title.trim().is_empty() { sch.head.first().cloned().unwrap_or_else(|| "График занятий".into()) } else { sch.title.trim().to_string() };
    let sub = sch.head.iter().filter(|h| h.trim() != title).cloned().collect::<Vec<_>>().join(", ");
    (title, sub)
}

/// График в Word (`help` — с подсказкой, как заполнять).
pub fn to_docx(sch: &Schedule, help: bool) -> Vec<u8> {
    use super::report::Block;
    let (title, sub) = head_lines(sch);
    let mut blocks = vec![Block::Title(title)];
    if !sub.is_empty() {
        blocks.push(Block::SubBold(sub));
    }
    for (label, rows) in parts_of(sch) {
        if !label.is_empty() {
            blocks.push(Block::Bold(label));
        }
        let sections = dividers(&rows);
        let rows: Vec<Vec<(String, String)>> = doc_rows(&rows).into_iter().map(|r| r.into_iter().map(|c| (c, String::new())).collect()).collect();
        blocks.push(Block::SectionTable { sections, heads: T_HEADS.iter().map(|x| x.to_string()).collect(), widths: vec![450, 1250, 750, 750, 1350, 800, 4450], rows });
    }
    if help {
        blocks.push(Block::Heading("Как заполнять".into()));
        for h in T_HELP {
            blocks.push(Block::Para(h.into()));
        }
    }
    super::report::docx_blocks("График занятий", &blocks, false)
}

/// График в Excel: подгруппа — свой лист.
pub fn to_xlsx(sch: &Schedule, help: bool) -> Vec<u8> {
    let (title, sub) = head_lines(sch);
    let parts = parts_of(sch);
    let many = parts.len() > 1;
    let headings: Vec<_> = parts.iter().map(|(_, rows)| dividers(rows)).collect();
    let mut sheets: Vec<super::report::XSheet> = parts
        .iter()
        .enumerate()
        .map(|(k, (label, rows))| {
            let short = label.split(" — ").next().unwrap_or("").trim().to_string();
            super::report::XSheet {
                name: if many { if short.is_empty() { format!("График {}", k + 1) } else { short } } else { "График".into() },
                title: [title.clone(), sub.clone(), label.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(". "),
                heads: T_HEADS.iter().map(|x| x.to_string()).collect(),
                rows: doc_rows(rows),
                widths: vec![5, 12, 6, 6, 16, 9, 70],
                fills: Vec::new(),
                frozen: 1,
            }
        })
        .collect();
    if help {
        sheets.push(super::report::XSheet { name: "Как заполнять".into(), title: String::new(), heads: vec!["Подсказка".into()], rows: T_HELP.iter().map(|h| vec![h.to_string()]).collect(), widths: vec![120], fills: Vec::new(), frozen: 0 });
    }
    super::report::xlsx_sheets_with_sections(&sheets, &headings)
}

fn template() -> Schedule {
    let plan: [(&str, &str, &str, &str); 4] = [
        ("6", "Лекция\nПрактика", "1", "Лекция 1. Название первой лекции\nПР 1. Название первой практической работы"),
        ("6", "Лекция\nПрактика", "2, 3", "Лекция 2. Название второй лекции\nПР 2. Название второй работы\nПР 3. Название третьей работы"),
        ("6", "Лекция\nПрактика\nТест", "4.1, 4.2", "Лекция 3. Название третьей лекции\nПР 4.1. Первая часть четвёртой работы\nПР 4.2. Вторая часть четвёртой работы\nТестирование по разделу №1"),
        ("4", "Тест", "", "Итоговое тестирование"),
    ];
    let mut rows = Vec::new();
    for (part, start) in [(0usize, "2026-10-02"), (1, "2026-10-06")] {
        for (k, (h, kind, nums, topic)) in plan.iter().enumerate() {
            rows.push(Row { date: add_days(start, 7 * k as i64), kind: kind.to_string(), nums: nums.to_string(), topic: topic.to_string(), hours: h.to_string(), section: if k < 2 { "Раздел 1. Основы" } else { "Раздел 2. Практика" }.into(), part });
        }
    }
    Schedule {
        title: "График занятий по дисциплине КОД «Название дисциплины»".into(),
        head: vec!["График занятий по дисциплине КОД «Название дисциплины»".into(), "Курс или группа, специальность, 1 семестр 2026/2027 учебного года".into()],
        parts: vec!["Группа 1".into(), "Группа 2".into()],
        rows,
        ..Default::default()
    }
}

/// Шаблон графика в Word.
pub fn template_docx() -> Vec<u8> {
    to_docx(&template(), true)
}

/// Шаблон графика в Excel.
pub fn template_xlsx() -> Vec<u8> {
    to_xlsx(&template(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(d: &str, k: &str, n: &str, t: &str) -> Row {
        Row { date: d.into(), kind: k.into(), nums: n.into(), topic: t.into(), ..Default::default() }
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("20.11.2026", 2026).as_deref(), Some("2026-11-20"));
        assert_eq!(parse_date("20.11.26", 2026).as_deref(), Some("2026-11-20"));
        assert_eq!(parse_date("15.01", 2026).as_deref(), Some("2027-01-15"));
        assert_eq!(parse_date("20 ноября", 2026).as_deref(), Some("2026-11-20"));
        assert_eq!(parse_date("2026-11-20", 2026).as_deref(), Some("2026-11-20"));
        assert_eq!(parse_date("46346", 2026).as_deref(), Some("2026-11-20"));
        assert_eq!(parse_date("31.02.2026", 2026), None);
        assert_eq!(parse_date("Практика", 2026), None);
        assert_eq!(add_days("2026-12-30", 5), "2027-01-04");
        assert_eq!(weekday("2026-11-20"), "пт");
        assert_eq!(weekday("2026-09-01"), "вт");
        let (s, y) = semester_of_head(&["Группа Т-1 (на базе 9 классов), 1 семестр 2026/2027 учебного года".to_string()]);
        assert_eq!((s.as_str(), y), ("1 семестр 2026/27", Some(2026)));
    }

    #[test]
    fn split_and_items() {
        assert_eq!(split_topics("ПР 1. Информация и процессы\nПР 2. Измерение"), vec!["ПР 1. Информация и процессы", "ПР 2. Измерение"]);
        // из Excel переводы строк приходят пробелами
        assert_eq!(split_topics("ПР 11. Таблицы истинности Тестирование по разделу №1"), vec!["ПР 11. Таблицы истинности", "Тестирование по разделу №1"]);
        // «Контроль версий» — часть названия работы
        assert_eq!(split_topics("ПР 5. Контроль версий в Git"), vec!["ПР 5. Контроль версий в Git"]);
        let sch = Schedule {
            rows: vec![
                row("2026-11-18", "Лекция", "", "Введение"),
                row("2026-11-20", "Практика", "1, 2", "ПР 1. Информация\nПР 2. Измерение информации"),
                row("2026-11-25", "Практика", "3", "Кодирование"),
                row("2026-12-17", "Практика / Тест", "11", "ПР 11. Логика\nТестирование по разделу №1"),
                row("2026-12-24", "Тест", "", "Контроль за семестр"),
                row("2026-12-25", "Лабораторная", "1-2", "Сети"),
            ],
            ..Default::default()
        };
        let it = items(&sch);
        let short: Vec<(String, String, String)> = it.iter().map(|i| (i.kind.clone(), format!("{}{}", i.prefix, i.num), i.title.clone())).collect();
        assert_eq!(
            short,
            vec![
                ("lecture".into(), "".into(), "Введение".into()),
                ("work".into(), "ПР1".into(), "Информация".into()),
                ("work".into(), "ПР2".into(), "Измерение информации".into()),
                ("work".into(), "ПР3".into(), "Кодирование".into()),
                ("work".into(), "ПР11".into(), "Логика".into()),
                ("test".into(), "".into(), "Тестирование по разделу №1".into()),
                ("test".into(), "".into(), "Контроль за семестр".into()),
                ("work".into(), "ЛР1".into(), "Сети".into()),
                ("work".into(), "ЛР2".into(), "Сети".into()),
            ]
        );
    }

    #[test]
    fn keys_match() {
        assert!(keys_of("ПР 1", "", "work").contains(&"пр:1".to_string()));
        assert!(keys_of("Практическая работа №01", "", "work").contains(&"пр:1".to_string()));
        assert!(keys_of("Тест Р1", "", "test").contains(&"тест:р1".to_string()));
        assert!(keys_of("Тестирование по разделу 1", "", "test").contains(&"тест:р1".to_string()));
        assert!(keys_of("Итоговый тест", "", "test").contains(&"тест:итог".to_string()));
        let it = Item { kind: "test".into(), title: "Контроль за семестр".into(), ..Default::default() };
        assert!(item_keys(&it).contains(&"тест:итог".to_string()));
    }

    #[test]
    fn xlsx_schedule_keeps_late_rows_and_cell_punctuation() {
        use super::super::zip::ZipWriter;
        let mut book = ZipWriter::new();
        book.add_str("xl/workbook.xml", r#"<workbook><sheets><sheet name="Группа" r:id="rId1"/></sheets></workbook>"#);
        book.add_str("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#);
        let mut xml = String::from(r#"<worksheet><sheetData><row r="1">
<c r="A1" t="inlineStr"><is><t>Дата</t></is></c><c r="B1" t="inlineStr"><is><t>Вид занятия</t></is></c>
<c r="C1" t="inlineStr"><is><t>Тема</t></is></c></row>"#);
        for r in 2..=510 {
            xml.push_str(&format!(r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>01.09.2026</t></is></c>
<c r="B{r}" t="inlineStr"><is><t>Практика</t></is></c><c r="C{r}" t="inlineStr"><is><t>Тема {r} | пример</t></is></c></row>"#));
        }
        xml.push_str("</sheetData></worksheet>");
        book.add_str("xl/worksheets/sheet1.xml", &xml);
        let schedule = read_file("График.xlsx", &book.finish()).unwrap();
        assert_eq!(schedule.rows.len(), 509);
        assert_eq!(schedule.rows.last().unwrap().topic, "Тема 510 | пример");
    }

    #[test]
    fn template_roundtrip() {
        let d = template_docx();
        let s = read_file("График.docx", &d).unwrap();
        assert_eq!(s.semester, "1 семестр 2026/27");
        assert_eq!(s.rows.len(), 8);
        assert_eq!(s.parts.len(), 2, "{:?}", s.parts);
        assert!(s.parts[0].starts_with("Группа 1 — с 02.10.2026 по 23.10.2026 (пятница, 6 ч в неделю)"), "{:?}", s.parts);
        assert_eq!(s.rows[2].hours, "6");
        let it: Vec<Item> = items(&s).into_iter().filter(|i| i.part == 0).collect();
        let codes: Vec<String> = it.iter().filter(|i| i.kind == "work").map(|i| format!("{}{}", i.prefix, i.num)).collect();
        assert_eq!(codes, vec!["ПР1", "ПР2", "ПР3", "ПР4.1", "ПР4.2"]);
        assert_eq!(it.iter().filter(|i| i.kind == "test").count(), 2);
        assert_eq!(it.iter().filter(|i| i.kind == "lecture").count(), 3);
        let x = template_xlsx();
        let s2 = read_file("График.xlsx", &x).unwrap();
        assert_eq!(s2.rows.len(), 8, "{:?}", s2.rows);
        assert_eq!(s2.parts, vec!["Группа 1".to_string(), "Группа 2".into()]);
        let it2: Vec<Item> = items(&s2).into_iter().filter(|i| i.part == 0).collect();
        assert_eq!(it2.iter().map(|i| (i.kind.clone(), i.num.clone())).collect::<Vec<_>>(), it.iter().map(|i| (i.kind.clone(), i.num.clone())).collect::<Vec<_>>());
        assert_eq!(s2.semester, "1 семестр 2026/27");
        // сохранённый из приложения и прочитанный снова — те же строки
        let s3 = read_file("x.docx", &to_docx(&s, false)).unwrap();
        assert_eq!(s3.rows, s.rows);
    }

    #[test]
    fn sections_roundtrip_merged_rows_without_changing_lesson_numbers_or_subgroups() {
        let mut sch = Schedule::default();
        for (i, section) in ["", "Раздел 1. Данные", "Раздел 1. Данные", "Раздел 2. Связи", "", ""].into_iter().enumerate() {
            let mut r = row(&add_days("2026-10-01", i as i64), "Практика", &(i + 1).to_string(), &format!("Практикум {}", i + 1));
            r.section = section.into();
            r.part = usize::from(i == 5);
            sch.rows.push(r);
        }
        let doc = to_docx(&sch, false);
        let xls = to_xlsx(&sch, false);
        let word = super::super::zip::ZipArchive::open(&doc).unwrap().read_string("word/document.xml").unwrap();
        assert_eq!(word.matches("<w:gridSpan w:val=\"7\"/>").count(), 3); // includes returning to no section
        assert_eq!(word.matches("w:fill=\"D9E2F3\"").count(), 3);
        let sheet = super::super::zip::ZipArchive::open(&xls).unwrap().read_string("xl/worksheets/sheet1.xml").unwrap();
        for m in ["A4:G4", "A7:G7", "A9:G9"] {
            assert!(sheet.contains(&format!("<mergeCell ref=\"{m}\"/>")));
        }
        for (name, data) in [("plan.docx", doc), ("plan.xlsx", xls)] {
            let back = read_file(name, &data).unwrap();
            assert_eq!(back.rows, sch.rows);
            assert_eq!(items(&back).len(), 6);
            assert_eq!(items(&back)[3].num, "4");
        }
        let text = "Дата | Вид занятия | № | Тема\nРаздел 1. Данные\n01.10.2026 | Практика | 1 | Основы\nРаздел 2. Связи\n02.10.2026 | Тест | | Тест по разделу 1";
        let vision = from_vision_text(text);
        assert_eq!(vision.rows.len(), 2);
        assert_eq!(vision.rows[1].section, "Раздел 2. Связи");
        let next = "03.10.2026 | 3 | Практика | 2 | Новая тема";
        assert_eq!(vision_page(next, "Раздел 2. Связи").rows[0].section, "Раздел 2. Связи");
        assert_eq!(vision_page(&format!("ЧАСТЬ: Другая группа\n{next}"), "Раздел 2. Связи").rows[0].section, "");
        assert_eq!(vision_page(&format!("Без раздела\n{next}"), "Раздел 2. Связи").rows[0].section, "");
    }

    #[test]
    fn section_persists_in_journal_without_replacing_grades_or_merging_sections_on_one_date() {
        let dir = std::env::temp_dir().join(format!("pv_sched_sections_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut j = Journal::load(&dir);
        j.ensure_group("А");
        j.upsert(super::super::journal::Entry { group: "А".into(), student: "Студент 01".into(), code: "ПР1".into(), grade: Some(5.0), ..Default::default() });
        let mut sch = Schedule::default();
        for (n, section) in [("1", "Раздел 1. Данные"), ("2", "Раздел 2. Связи")] {
            let mut r = row("2026-10-01", "Практика", n, &format!("ПР {n}. Тема"));
            r.section = section.into();
            sch.rows.push(r);
        }
        let o = Opts { deadline: "same".into(), tests_same: true, overwrite: true, create: true, days: 0, part: None };
        let p = plan(&j, "А", &sch, &o);
        apply(&mut j, "А", p.get("items").as_arr(), "");
        j.save().unwrap();
        let mut j = Journal::load(&dir);
        assert_eq!(j.entries.len(), 1);
        assert_eq!(j.entries[0].grade, Some(5.0));
        assert_eq!(j.topic("А", "ПР1").section, "Раздел 1. Данные");
        let from = from_journal(&j, &["А".into()], "");
        assert_eq!(from.rows.len(), 2);
        assert_eq!(from.rows[1].section, "Раздел 2. Связи");
        // Legacy imports cannot erase an assigned section; explicit clearing can.
        for r in &mut sch.rows { r.section.clear(); }
        let old = plan(&j, "А", &sch, &o);
        apply(&mut j, "А", old.get("items").as_arr(), "");
        assert_eq!(j.topic("А", "ПР1").section, "Раздел 1. Данные");
        apply(&mut j, "А", &[Json::obj().with("code", "ПР1").with("section", "")], "");
        assert!(j.topic("А", "ПР1").section.is_empty());
        assert_eq!(j.entries[0].grade, Some(5.0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn vision_rows() {
        let t = "ШАПКА: График занятий по дисциплине «Информатика»\nШАПКА: Группа Т-1, 1 семестр 2026/2027 учебного года\nДата | Вид занятия | № | Тема\n---|---|---|---\n20.11.2026 | Практика | 1, 2 | ПР 1. Информация / ПР 2. Измерение\n24.12.2026 | Тест | | Контроль за семестр";
        let s = from_vision_text(t);
        assert_eq!(s.semester, "1 семестр 2026/27");
        assert_eq!(s.rows.len(), 2);
        assert_eq!(items(&s).len(), 3);
    }

    #[test]
    fn plan_and_apply() {
        let dir = std::env::temp_dir().join(format!("pv_sched_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut j = Journal::load(&dir);
        j.ensure_group("Т-1");
        j.set_topic("Т-1", "ПР1", Topic { kind: "work".into(), issued: "2026-11-01".into(), ..Default::default() });
        j.set_topic("Т-1", "Тест Р1", Topic { kind: "test".into(), ..Default::default() });
        let sch = Schedule {
            rows: vec![
                row("2026-11-20", "Практика", "1, 2", "ПР 1. Информация\nПР 2. Измерение"),
                row("2026-11-27", "Практика / Тест", "", "Тестирование по разделу №1"),
            ],
            ..Default::default()
        };
        let o = Opts { deadline: "next".into(), tests_same: true, overwrite: false, create: true, days: 0, part: None };
        let p = plan(&j, "Т-1", &sch, &o);
        let its = p.get("items").as_arr().to_vec();
        assert_eq!(its.len(), 3);
        assert_eq!(its[0].get("code").str_or(""), "ПР1");
        assert_eq!(its[0].get("issued").str_or(""), "2026-11-01"); // не заменяем
        assert_eq!(its[0].get("deadline").str_or(""), "2026-11-27T23:59");
        assert_eq!(its[1].get("code").str_or(""), "ПР2");
        assert_eq!(its[1].get("action").str_or(""), "create");
        assert_eq!(its[2].get("code").str_or(""), "Тест Р1");
        assert_eq!(its[2].get("deadline").str_or(""), "2026-11-27T23:59");
        let (u, c) = apply(&mut j, "Т-1", &its, "");
        assert_eq!((u, c), (2, 1));
        assert_eq!(j.topic("Т-1", "ПР2").issued, "2026-11-20");
        assert_eq!(j.topic("Т-1", "ПР2").title, "Измерение");
        assert_eq!(j.topic("Т-1", "Тест Р1").issued, "2026-11-27");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
