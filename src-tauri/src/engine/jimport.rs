//! Журнал из Excel: оценки и посещаемость из готовой таблицы (своей выгрузки или журнала
//! преподавателя) — в журнал группы. Блоки на листе ищутся по шапке «Студент» / «ФИО»:
//! первый блок и явно названные семестровые блоки — оценки; условные двойки пропускаются,
//! блок с датами в шапке — посещаемость.

use super::journal::{att_norm, auto_kind, numbered_period, Entry, Journal};
use super::json::Json;
use std::collections::{BTreeMap, BTreeSet};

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
    first_row: usize,
    periods: Vec<String>,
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
        || h.starts_with("за выбранные семестры:")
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
        || h.starts_with("зачет за семестр (+/-)")
        || h.starts_with("зачет с оценкой за семестр (балл)")
        || h.starts_with("экзамен за семестр (балл)")
        || h == "округленный средний"
        || h.starts_with("медиана")
        || h.starts_with("сдано")
}

/// В общей таблице заголовки идут с префиксом семестра, в том числе
/// пользовательским. Не отбрасываем произвольное «Тема: Средний» или
/// «1 сем.: Средний балл выборки» только из-за двоеточия или начала названия.
fn computed_columns(heads: &[String]) -> Vec<bool> {
    let labels: Vec<_> = heads.iter().map(|h| norm(h)).collect();
    let mut metrics = BTreeMap::<&str, BTreeSet<&str>>::new();
    for h in &labels {
        if let Some((term, metric)) = h.rsplit_once(": ") {
            if matches!(metric, "средний" | "средний по работам и тестам" | "оценок" | "долги" | "нарушения" | "сдано, %") {
                metrics.entry(term).or_default().insert(metric);
            }
        }
    }
    labels.iter().map(|h| {
        if is_computed_head(h) { return true; }
        let Some((term, metric)) = h.rsplit_once(": ") else { return false };
        let mut parts = term.split_whitespace();
        let numbered = parts.next().is_some_and(|s| s.parse::<u8>().is_ok())
            && matches!(parts.next(), Some("сем." | "семестр"))
            && parts.next().is_none_or(|s| s.split_once('/').is_some_and(|(a, b)| a.len() == 4 && matches!(b.len(), 2 | 4)
                && a.parse::<u16>().is_ok() && b.parse::<u16>().is_ok()))
            && parts.next().is_none();
        let stats = metrics.get(term);
        if !numbered && !stats.is_some_and(|set| set.len() >= 2) { return false; }
        // Тема «Итоговая аттестация» в обычном журнале — настоящая оценка.
        // В сводке semester_summary она идёт вместе с количеством оценок.
        matches!(metric, "средний" | "средний по работам и тестам" | "средний по работам"
            | "средний по тестам" | "оценок" | "долги" | "нарушения" | "сдано, %" | "ии" | "списано"
            | "итог по среднему" | "итог" | "округленный средний" | "посещаемость")
            || (metric == "итоговая аттестация" && stats.is_some_and(|set| set.contains("оценок")))
    }).collect()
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

fn is_semester_grades(s: &str) -> bool {
    s.split_once('·').is_some_and(|(label, sem)| norm(label) == "оценки" && !sem.trim().is_empty())
}

fn is_export_separator(s: &str) -> bool {
    let v = norm(s);
    // В выгрузке с выключенным «№» и ФИО, и объединённые строки
    // начинаются в A. Число заполненных клеток их не различает.
    is_semester_grades(s) || ["дисциплина:", "пояснение:", "компетенции ·", "посещаемость группы ",
        "с учетом того, что несданные работы"].iter().any(|label| v.starts_with(label))
}

fn band_periods(row: Option<&Vec<String>>, size: usize, known: &BTreeSet<String>) -> Vec<String> {
    let mut out = vec![String::new(); size];
    let Some(row) = row else { return out; };
    let filled: Vec<_> = row.iter().enumerate().filter(|(_, s)| !s.trim().is_empty()).collect();
    if filled.is_empty() || filled.iter().any(|(_,s)| norm(s)!="итого за выбранные семестры" && numbered_period(s).is_none() && !known.contains(s.trim())) { return out; }
    let mut active = "";
    for (i,p) in out.iter_mut().enumerate() {
        if let Some(s) = row.get(i).filter(|s| !s.trim().is_empty()) { active=if norm(s)=="итого за выбранные семестры" {""} else {s.trim()}; }
        *p = active.to_owned();
    }
    out
}

/// Блоки всех листов книги.
fn blocks(sheets: &[(String, Vec<Vec<String>>)], start_year: i64, known: &BTreeSet<String>) -> Vec<Block> {
    let mut out = Vec::new();
    for (sheet, rows) in sheets {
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
                if nonempty == 0 || x.iter().take(4).any(|c| is_name_head(c))
                    || (nonempty == 1 && (x.get(nc).is_none_or(|c| c.trim().is_empty() || is_export_separator(c))))
                {
                    break;
                }
                body.push(x.clone());
                k += 1;
            }
            out.push(Block { kind: if dates > 0 { "attendance".into() } else { "grades".into() }, sheet: sheet.clone(), title: last_text.clone(), heads, name_col: nc, group_col, rows: body, periods: band_periods(i.checked_sub(1).and_then(|n| rows.get(n)), r.len(), known), first_row: i + 1 });
            last_text.clear();
            i = k;
        }
    }
    out
}

/// No metadata in older exports and teacher-made charts. Infer only visible layout,
/// never rubrics, marks, colours, absent sections or arbitrary Excel formatting.
fn visible_preset(blocks:&[Block], sheets:usize)->Option<Json> {
    if sheets!=1{return None;}
    let mut grade_blocks=blocks.iter().filter(|b|b.kind=="grades" && b.heads.iter().any(|h|
        norm(h).starts_with("зачет за семестр (+/-)")) && b.periods.iter().any(|s|!s.is_empty()));
    let b=grade_blocks.next()?;
    if grade_blocks.next().is_some(){return None;}
    let mut terms=Vec::new();
    for t in b.periods.iter().filter(|s|!s.is_empty()){
        if t.chars().count()>100 || t.chars().any(|c|c.is_control()) {return None;}
        if !terms.contains(t){terms.push(t.clone());}
    }
    if terms.len()>32{return None;}
    let mut parts=vec!["grades".to_string()];
    if blocks.iter().any(|b|b.kind=="attendance"){parts.push("attendance".into());}
    let total=b.heads.iter().any(|h|norm(h).starts_with("за выбранные семестры:"));
    Some(Json::obj().with("sem_mode",if total {"template_total"}else{"template"}).with("semesters",terms)
        .with("parts",parts).with("cols",Json::obj().with("num",b.heads.first().is_some_and(|s|s.trim()=="№"))))
}

/// Оценка из ячейки: «4», «4,5», «2*», «2•» → число; пусто и текст — None.
pub fn cell_grade(s: &str) -> Option<f64> {
    let t: String = s.trim().trim_end_matches(['*', '•', ' ']).replace(',', ".");
    t.parse::<f64>().ok().filter(|x| x.is_finite() && (0.0..=100.0).contains(x))
}

// Читаем служебные формулы только для совместимости со старыми выгрузками.
const RETURN_FORMULA: &str = r#"IF(N("pv.work")=0,"—",0)"#;

fn test_formula(kind: &str, raw: f64, suffix: &str) -> String {
    let mut formula = format!(r#"MAX(2,{raw})+N("pv.{kind}")"#);
    if !suffix.is_empty() {
        formula.push_str(&format!(r#"&"{suffix}""#));
    }
    formula
}

fn source_grade(formula: &str, shown: &str) -> Option<(&'static str, f64, &'static str)> {
    if formula == RETURN_FORMULA {
        return matches!(shown, "" | "—").then_some(("work", 0.0, "—"));
    }
    let raw: f64 = formula.strip_prefix("MAX(2,")?.split_once(')')?.0.parse().ok()?;
    if !(0.0..2.0).contains(&raw) { return None; }
    // Не доверять одной только подписи или одной только формуле.
    for expected in ["2", "2*", "2•", "2*•"] {
        if !shown.is_empty() && shown != expected { continue; }
        for kind in ["test", "exam"] {
            if test_formula(kind, raw, &expected[1..]) == formula {
                return Some((kind, raw, expected));
            }
        }
    }
    None
}

fn looks_like_student(name: &str) -> bool {
    let n = name.trim();
    let low = norm(n);
    // пояснения под таблицей («• — „2“ за ИИ…», «В ячейках +- …») — не студенты
    !n.is_empty() && n.chars().count() <= 80 && n.split_whitespace().count() <= 5 && !n.chars().any(|c| c.is_ascii_digit() || "+«»;:=•*()".contains(c)) && n.chars().any(|c| c.is_alphabetic()) && !low.starts_with("было") && !low.starts_with("итого") && !low.starts_with("всего") && !low.starts_with("средн")
}

/// Источник может содержать инициалы или запись без отчества. Не теряем
/// однобуквенные части и не считаем два разных полных отчества совпадением.
fn abbreviated(a: &str, b: &str) -> bool {
    let parts = |s: &str| s.split([' ', '.']).filter(|p| !p.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (a, b) = (parts(a), parts(b));
    let same = |x: &str, y: &str| x == y || x.chars().count() == 1 && y.starts_with(x) || y.chars().count() == 1 && x.starts_with(y);
    (2..=3).contains(&a.len()) && (2..=3).contains(&b.len())
        && (a.len() != 3 || b.len() != 3 || same(&a[2], &b[2]))
        && (a[0] == b[0] && same(&a[1], &b[1]) || a[0] == b[1] && same(&a[1], &b[0])
            || b[0] == a[1] && same(&b[1], &a[0]))
}

enum Match {
    Exact(String),
    Short(String),
    Ambiguous,
    New,
}

fn match_student(j: &Journal, group: &str, name: &str) -> Match {
    let mut exact = None;
    let mut short = Vec::new();
    for student in j.rosters.get(group).into_iter().flatten() {
        let aliases = j.aliases_of(group, student);
        let names = std::iter::once(student).chain(&aliases).map(|s| norm(s));
        if names.clone().any(|s| s == name) {
            if exact.is_some() { return Match::Ambiguous; }
            exact = Some(student);
        } else if names.into_iter().any(|s| abbreviated(name, &s)) {
            short.push(student);
        }
    }
    if let Some(student) = exact { return Match::Exact(student.clone()); }
    match short.as_slice() {
        [] => Match::New,
        [only] => Match::Short((*only).clone()),
        _ => Match::Ambiguous,
    }
}

fn row_group<'a>(b: &Block, r: &'a [String], o: &'a Opts) -> &'a str {
    b.group_col.and_then(|c| r.get(c)).map(|x| x.trim()).filter(|x| !x.is_empty()).unwrap_or(&o.group)
}

/// Все решения принимаются по исходному списку и псевдонимам, до первой
/// записи. Если одному сокращённому ФИО в группе подходят несколько ФИО из
/// файла, не перезаписываем одну и ту же оценку в порядке строк.
fn plan_students(j: &Journal, blocks: &[&Block], o: &Opts) -> BTreeMap<(String, String), Match> {
    let mut plan = BTreeMap::new();
    let mut hits = BTreeMap::new();
    for b in blocks {
        for r in &b.rows {
            let Some(name) = r.get(b.name_col).filter(|n| looks_like_student(n)) else { continue };
            let g = row_group(b, r, o);
            let name = norm(name);
            plan.entry((g.to_owned(), name.clone())).or_insert_with(|| {
                let found = match_student(j, g, &name);
                if let Match::Exact(s) | Match::Short(s) = &found {
                    *hits.entry((g.to_owned(), s.clone())).or_insert(0) += 1;
                }
                found
            });
        }
    }
    for ((g, _), found) in &mut plan {
        if let Match::Short(s) = found {
            if hits[&(g.clone(), s.clone())] > 1 { *found = Match::Ambiguous; }
        }
    }
    plan
}

#[derive(Default, Debug)]
pub struct Opts {
    /// что значат пометки у оценок: «•» и «*» → ai | plagiarism | mixed | none
    /// (пусто — как сказано в пояснении под таблицей, без пояснения — mixed)
    pub marks: std::collections::BTreeMap<String, String>,
    pub subject: String,
    pub semester: String,
    pub group: String,
    pub add_students: bool,
    pub overwrite: bool,
    pub grades: bool,
    pub attendance: bool,
    /// загрузить только эти темы (None — все)
    pub only_codes: Option<Vec<String>>,
    /// Physical columns (independent of same-named topics and changes to their target scope).
    pub column_semesters: BTreeMap<String, String>,
    pub skip_columns: BTreeSet<String>,
    pub import_credits: bool,
    pub replace_credits: bool,
    pub credit_year: String,
    pub rules: Json,
    /// загрузить посещаемость только за эти даты «2026-11-20» (None — все)
    pub only_dates: Option<Vec<String>>,
    /// студенты, которых нет в списке группы: ФИО из файла → «add» (добавить), «skip»
    /// (не загружать) или ФИО из списка (это он; файловое ФИО запоминается как другое ФИО)
    pub who: std::collections::BTreeMap<String, String>,
    /// свои слова в посещаемости («Уваж», «не был») → «+» | «+-» | «н» | «у» | «» (не учитывать)
    pub att_words: std::collections::BTreeMap<String, String>,
    /// свои слова вместо оценок («зачёт», «н/я») → оценка «5» … «2» или «» (не учитывать)
    pub grade_words: std::collections::BTreeMap<String, String>,
}

/// Слово из клетки — ключ словаря: нижний регистр, «ё» → «е», без точки и лишних пробелов.
pub fn word_key(s: &str) -> String {
    s.trim().trim_end_matches('.').to_lowercase().replace('ё', "е").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Кто из списка, скорее всего, этот студент: то же имя и отчество (сменил фамилию)
/// или та же фамилия и имя.
fn suggest(roster: &[String], name: &str) -> String {
    let n: Vec<String> = norm(name).split(' ').map(|x| x.to_string()).collect();
    if n.len() < 2 {
        return String::new();
    }
    let hits: Vec<&String> = roster
        .iter()
        .filter(|r| {
            let r: Vec<String> = norm(r).split(' ').map(|x| x.to_string()).collect();
            r.len() >= 2 && ((n.len() >= 3 && r.len() >= 3 && n[1..3] == r[1..3]) || (n.len() == 2 && r[1] == n[1]) || r[..2] == n[..2])
        })
        .collect();
    if hits.len() == 1 { hits[0].clone() } else { String::new() }
}

// «Уваж» — подпись уважительного пропуска в печатной ведомости.
// Произвольные подписи по-прежнему уточняются в окне импорта.
fn attendance_mark(raw: &str) -> String {
    if norm(raw) == "уваж" { "у".into() } else { att_norm(raw) }
}

/// Что значат «•» и «*» по пояснениям в книге («• - «2» за ИИ или списывание»,
/// «* — „2“ за нарушение (ИИ или списывание)»): ai | plagiarism | mixed.
fn legend_marks(sheets: &[(String, Vec<Vec<String>>)]) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for (_, rows) in sheets {
        for r in rows {
            for cell in r {
                if cell.chars().filter(|c| c.is_alphabetic()).count() < 4 {
                    continue;
                }
                for sym in ["•", "*"] {
                    let Some(i) = cell.find(sym) else { continue };
                    // пояснение — от знака до «;» или следующего знака
                    let rest = &cell[i + sym.len()..];
                    let end = rest.find([';', '•', '*']).unwrap_or(rest.len());
                    let low = norm(&rest[..end]);
                    let ai = low.contains("ии") || low.contains("нейросет") || low.contains(" ai");
                    let cp = low.contains("списыв") || low.contains("списан") || low.contains("плагиат") || low.contains("чуж");
                    let m = match (ai, cp) {
                        (true, true) => "mixed",
                        (true, false) => "ai",
                        (false, true) => "plagiarism",
                        _ => continue,
                    };
                    out.entry(sym.to_string()).or_insert_with(|| m.to_string());
                }
            }
        }
    }
    out
}

fn credit_value(s: &str) -> Option<&'static str> {
    match s.trim() { "+" => Some("+"), "-" | "−" => Some("-"), _ => None }
}
/// Our non-template layouts may suffix the credit heading with the semester and/or subject.
fn credit_heading<'a>(head: &'a str, fallback: &'a str, rules: &Json, known: &BTreeSet<String>) -> Option<(&'a str,&'a str)> {
    let mut parts = head.split(" · ");
    if !matches!(norm(parts.next()?).as_str(),"зачет за семестр (+/-)"|"итог по семестру (+/-)") {return None;}
    let mut subject = fallback;
    let mut term = "";
    for suffix in parts {
        if suffix=="Без привязки к предмету" {subject="";}
        else if numbered_period(suffix).is_some() || known.contains(suffix) {term=suffix;}
        else if suffix==fallback || matches!(rules.get(suffix),Json::Obj(_)) {subject=suffix;}
        else {return None;}
    }
    Some((subject,term))
}

/// No global rule is installed by import. Without a local credit rule, keep an explicit
/// outcome only when the receiving course, term and academic year are unambiguous.
fn credit_year(o:&Opts, subject:&str, semester:&str, local:Option<&Json>)->Option<(String,bool)> {
    if semester.is_empty() {return None;}
    let rule=if subject.is_empty(){local.unwrap_or(&Json::Null)}else{o.rules.get(subject)};
    if !rule.is_null() {
        if rule.get("kind").as_str()!=Some("credit") || !rule.get("semesters").as_arr().iter()
            .any(|s|s.get("semester").as_str().is_some_and(|t|t==semester || numbered_period(t).zip(numbered_period(semester)).is_some_and(|((i,x),(j,y))|
                i==j && (x.is_empty() || Some(x.as_str())==rule.get("academic_year").as_str()) && (y.is_empty() || Some(y.as_str())==rule.get("academic_year").as_str())))) {return None;}
        return rule.get("academic_year").as_str().filter(|s|!s.is_empty()).map(|y|(y.to_string(),false));
    }
    let from_term=numbered_period(semester).map(|p|p.1).filter(|s|!s.is_empty());
    let from_user=numbered_period(&format!("1 семестр {}",o.credit_year)).map(|p|p.1).filter(|s|!s.is_empty());
    from_term.or(from_user).map(|y|(y,true))
}

/// Пометка у оценки: «2•» → «•».
fn mark_of(s: &str) -> &'static str {
    if s.contains('•') {
        "•"
    } else if s.contains('*') {
        "*"
    } else {
        ""
    }
}

/// Разобрать (и при `apply` — записать) книгу. Возвращает сводку по группам.
pub fn run(j: &mut Journal, bytes: &[u8], o: &Opts, apply: bool, start_year: i64, now: u64) -> Result<Json, String> {
    let preset=super::journal_preset::read(bytes);
    // Apply this workbook’s custom attendance legend to this import only. Ambiguous labels get no automatic mapping.
    let mut legend_att=BTreeMap::<String,String>::new();
    if let Some(p)=&preset {
        for (code,v) in p.get("att_labels").as_obj() {
            if let Some(value)=v.as_str(){
                legend_att.entry(word_key(value)).and_modify(|old|old.clear()).or_insert_with(||code.clone());
            }
        }
    }
    let read_att=|raw:&str|{
        let k=word_key(raw);
        let literal=attendance_mark(raw);
        if !literal.is_empty(){return literal;}
        if let Some(v)=o.att_words.get(&k){return att_norm(v);}
        legend_att.get(&k).cloned().unwrap_or_default()
    };
    let mut sources = std::collections::BTreeMap::new();
    let mut topic_plan = j.clone();
    let local_rules=j.unassigned_rules.clone();
    let mut yellow = BTreeMap::<String,BTreeSet<(usize,usize)>>::new();
    let mut source_rows = BTreeMap::<String,Vec<usize>>::new();
    let sheets = super::docview::xlsx_table_rows_with_styles(bytes, |sheet, row, col, formula, value| {
        let (kind, raw, shown) = source_grade(formula, value)?;
        sources.entry(sheet.to_owned()).or_insert_with(std::collections::BTreeMap::new)
            .insert((row, col), (kind, raw));
        Some(shown)
    }, |sheet,row,actual,col,value,fill| {
        let v = source_rows.entry(sheet.to_owned()).or_default();
        if v.len()==row {v.push(actual);}
        if value.parse::<f64>()==Ok(5.) && fill.eq_ignore_ascii_case("#FFFF00") {
            yellow.entry(sheet.to_owned()).or_default().insert((row,col));
        }
    })?;
    let mut known: BTreeSet<_> = j.sem_periods.iter().map(|p|p.name.clone()).collect();
    known.extend(j.topics.values().flat_map(|m|m.values().map(|t|t.semester.clone())).filter(|s|!s.is_empty()));
    known.extend(o.rules.as_obj().iter().flat_map(|(_,r)|r.get("semesters").as_arr().iter()
        .filter_map(|t|t.get("semester").as_str().map(str::to_owned))));
    let bl = blocks(&sheets, start_year,&known);
    let inferred=if preset.is_none(){visible_preset(&bl,sheets.len())}else{None};
    if bl.is_empty() {
        return Err("В файле не нашлось таблицы со столбцом «Студент» или «ФИО».".into());
    }
    let legend = legend_marks(&sheets);
    drop(sheets);
    let meaning = |sym: &str| -> String {
        if sym.is_empty() {
            return String::new();
        }
        let m = o.marks.get(sym).cloned().filter(|x| !x.is_empty()).or_else(|| legend.get(sym).cloned()).unwrap_or_else(|| "mixed".into());
        if m == "none" { String::new() } else { m }
    };
    let mut seen_marks: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    // студенты считаются один раз, хоть они и в нескольких блоках
    let mut counted: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    // всё, что есть в файле, — для выбора тем и дат в окне: (тема, оценок, новая) и (дата, пометка, отметок)
    let mut all_codes: Vec<(String, i64, bool, String)> = Vec::new();
    let mut input_columns = Vec::new();
    let mut term_marks=BTreeMap::new();
    let mut written_sources = BTreeMap::new();
    let mut conflicts = BTreeSet::new();
    let mut code_scopes = std::collections::BTreeMap::new();
    let mut all_dates: Vec<(String, String, i64)> = Vec::new();
    // Первый блок и явно озаглавленные семестры — настоящие оценки.
    // Повторы без заголовка и блоки «…несданные — это 2» пропускаем.
    let mut used_sheets: Vec<String> = Vec::new();
    let mut per: std::collections::BTreeMap<String, Json> = std::collections::BTreeMap::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut unknown_seen: Vec<String> = Vec::new();
    let mut unknown_info: Vec<Json> = Vec::new();
    let mut att_unknown: std::collections::BTreeMap<String, (String, i64)> = std::collections::BTreeMap::new();
    let mut grade_unknown: std::collections::BTreeMap<String, (String, i64)> = std::collections::BTreeMap::new();
    let stat = |per: &mut std::collections::BTreeMap<String, Json>, g: &str, k: &str, n: i64| {
        let e = per.entry(g.to_string()).or_insert_with(Json::obj);
        let v = e.get(k).i64_or(0) + n;
        e.set(k, v);
    };
    let mut selected = Vec::new();
    for b in &bl {
        let tl = norm(&b.title);
        if b.kind == "grades" {
            if !o.grades || !is_semester_grades(&b.title)
                && (tl.contains("несданн") || tl.contains("не сданн") || used_sheets.contains(&b.sheet))
            {
                skipped.push(format!("{}: {}", b.sheet, if b.title.is_empty() { "повтор оценок" } else { &b.title }));
                continue;
            }
            used_sheets.push(b.sheet.clone());
        } else if !o.attendance {
            continue;
        }
        selected.push(b);
    }
    let people = plan_students(j, &selected, o);
    let rosters = j.rosters.clone();
    for b in selected {
        let computed = computed_columns(&b.heads);

        let mut new_topics: Vec<(String, String)> = Vec::new();
        // столбцы не с оценками: числа больше 5 (проценты, суммы) или расчётные столбцы журнала
        let calc_names: Vec<String> = j.calcs.values().flatten().map(|c| norm(&c.name)).collect();
        let bad_cols: Vec<usize> = (0..b.heads.len())
            .filter(|&c| calc_names.contains(&norm(&b.heads[c])) || b.rows.iter().any(|r| r.get(c).and_then(|x| cell_grade(x)).map(|v| v > 5.0).unwrap_or(false)))
            .collect();
        for c in &bad_cols {
            if b.kind == "grades" && !computed[*c] {
                let note = format!("столбец «{}» — не оценки 2–5 (расчётный или проценты)", b.heads[*c]);
                if !skipped.contains(&note) {
                    skipped.push(note);
                }
            }
        }
        // Даже при произвольном заголовке («Модуль 1») вид новой темы
        // можно определить по нашей формуле. Существующую тему не переназначаем.
        let mut hints = std::collections::BTreeMap::new();
        let sheet = sources.get(&b.sheet);
        if b.kind == "grades" {
            if let Some(sheet) = sheet {
                for ((_, c), (kind, _)) in sheet.range((b.first_row, 0)..(b.first_row + b.rows.len(), 0)) {
                    hints.insert(*c, *kind);
                }
            }
        }
        let mut cols = Vec::new();
        // Combined exports can have distinct attestation rules per group in the same workbook.
        let mut credit_groups:BTreeMap<String,String>=BTreeMap::new();
        // Column defaults can use a group rule only when the whole block has one destination.
        let mut group_names=b.rows.iter().filter(|r|r.get(b.name_col).is_some_and(|s|looks_like_student(s))).map(|r|row_group(b,r,o));
        let one=group_names.next().filter(|g|!g.is_empty() && group_names.all(|x|x==*g));
        let group_rule=one.and_then(|g|local_rules.get(g));
        // Precompute physically distinct columns even for an anonymised/empty template.
        // Never invent students or turn empty template columns into mandatory work.
        for (c,h) in b.heads.iter().enumerate() {
            let letter = super::docview::col_letters(c);
            let xrow=source_rows.get(&b.sheet).and_then(|v|v.get(b.first_row-1)).copied().unwrap_or(b.first_row);
            let id = format!("{}!{}{}", b.sheet, letter, xrow);
            let heading = h.split_whitespace().collect::<Vec<_>>().join(" ");
            let (joined_period,head)=heading.split_once(": ").filter(|(p,_)| known.contains(*p) || numbered_period(p).is_some()).unwrap_or(("",&heading));
            let (label,subject,stamped) = super::journal::split_topic_heading(head,&o.subject,joined_period);
            let heading_group=head.rsplit_once(" · Без привязки к предмету · группа ");
            let credit_scope = if let Some((base,g))=heading_group.filter(|(_,g)|!g.is_empty()) {
                credit_heading(base,"",&o.rules,&known).map(|(_,t)|{credit_groups.insert(id.clone(),g.to_owned());("",t)})
            } else {credit_heading(head,subject,&o.rules,&known)};
            let credit = credit_scope.is_some();
            let (subject,stamped) = credit_scope.map(|(s,t)|(s,if t.is_empty(){stamped}else{t})).unwrap_or((subject,stamped));
            let band = b.periods.get(c).map_or("", String::as_str);
            let block_term = b.title.split_once('·').filter(|_| is_semester_grades(&b.title)).map_or("", |(_, t)| t.trim());
            let sheet_term=if known.contains(&b.sheet) || numbered_period(&b.sheet).is_some() {b.sheet.as_str()} else {""};
            let from_book=preset.as_ref().and_then(|p|p.get("f_semester").as_str().or_else(||
                if p.get("semesters").as_arr().len()==1 {p.get("semesters").idx(0).as_str()} else {None})).unwrap_or("");
            let default = [stamped, band, block_term, sheet_term, &o.semester,from_book].into_iter().find(|t| !t.is_empty()).unwrap_or("");
            // Full and abbreviated years in the workbook are the same academic year.
            // Reuse the exact spelling from the subject's rules so attestation finds the data.
            let rule = if subject.is_empty(){credit_groups.get(&id).and_then(|g|local_rules.get(g)).or(group_rule).unwrap_or(&Json::Null)}else{o.rules.get(subject)};
            let saved_terms=preset.as_ref().map(|p|p.get("semesters").as_arr()).unwrap_or_default();
            let short_period=numbered_period(default).filter(|(_,y)|y.is_empty());
            let mut candidates=saved_terms.iter().filter_map(Json::as_str).filter(|s|
                short_period.as_ref().zip(numbered_period(s)).is_some_and(|((i,_),(k,y))|*i==k&&!y.is_empty()));
            let saved=candidates.next();
            let default=saved.filter(|_|candidates.next().is_none()).unwrap_or(default);
            let term = o.column_semesters.get(&id).map(String::as_str).unwrap_or_else(||
                rule.get("semesters").as_arr().iter().filter_map(|t| t.get("semester").as_str())
                    .find(|t| *t==default || numbered_period(t).zip(numbered_period(default)).is_some_and(|((i,y),(k,z))|
                        i==k && (y==z || y.is_empty() && Some(z.as_str())==rule.get("academic_year").as_str())))
                    .unwrap_or(default));
            let active = (b.kind == "grades" || (credit && o.grades)) && c != b.name_col && Some(c)!=b.group_col
                && ((!computed[c] && !is_computed_head(label)) || credit) && !bad_cols.contains(&c);
            let used = b.rows.iter().filter(|r| r.get(c).is_some_and(|s| if credit {credit_value(s).is_some()} else {!matches!(s.trim(),""|"-"|"—")})).count();
            if active {
                input_columns.push(Json::obj().with("id", &id).with("letter",&letter).with("sheet",&b.sheet)
                    .with("row",xrow).with("label",label).with("semester",term).with("detected",default)
                    .with("subject",subject).with("n",used).with("credit",credit));
            }
            cols.push((id,label.to_owned(),subject.to_owned(),term.to_owned(),credit,active,used, label!=head));
        }
        let comparable=|term:&str|numbered_period(term).map(|(i,y)|format!("{i} семестр {y}")).unwrap_or_else(||term.to_owned());
        let mut targets = BTreeMap::new();
        for (id,label,subject,semester,credit,active,n,_) in &cols {
            if *active && *n>0 && !o.skip_columns.contains(id) {
                *targets.entry((label,subject,comparable(semester),credit,credit_groups.get(id))).or_insert(0usize)+=1;
            }
        }
        let mut rejected = BTreeSet::new();
        for (id,label,subject,semester,credit,active,n,_) in &cols {
            if !active || *n==0 || o.skip_columns.contains(id) {continue;}
            if targets.get(&(label,subject,comparable(semester),credit,credit_groups.get(id))).copied().unwrap_or(0)>1 {
                rejected.insert(id.clone());
                let note=format!("«{label}» повторяется в одном предмете и семестре. Укажите разные семестры или оставьте один столбец.");
                if !skipped.contains(&note) { skipped.push(note); }
            }
            if *credit && o.import_credits && (!subject.is_empty() || one.is_some()) {
                if credit_year(o,subject,semester,credit_groups.get(id).and_then(|g|local_rules.get(g)).or(group_rule)).is_none() {
                    rejected.insert(id.clone());
                    let note=format!("Отметки {id} пропущены: укажите семестр и учебный год. Если правила уже есть, семестр и тип «Зачёт» должны совпадать.");
                    if !skipped.contains(&note) {skipped.push(note);}
                }
            }
        }
        if b.kind=="grades" && !cols.iter().any(|x| x.5) {continue;}
        for (row, r) in b.rows.iter().enumerate() {
            let name = r.get(b.name_col).cloned().unwrap_or_default();
            if !looks_like_student(&name) {
                continue;
            }
            let g = row_group(b, r, o).to_owned();
            if g.is_empty() {
                return Err("Выберите группу журнала".into());
            }
            let roster = rosters.get(&g).map(Vec::as_slice).unwrap_or_default();
            let choice = o.who.get(&name).cloned().unwrap_or_default();
            let (found, ambiguous) = match &people[&(g.clone(), norm(&name))] {
                Match::Exact(s) | Match::Short(s) => (Some(s.clone()), false),
                Match::Ambiguous => (None, true),
                Match::New => (None, false),
            };
            let add_it = choice == "add" || (choice.is_empty() && !ambiguous && (o.add_students || roster.is_empty()));
            if found.is_none() && !unknown_seen.contains(&name) {
                unknown_seen.push(name.clone());
                unknown_info.push(Json::obj().with("name", name.as_str()).with("group", g.as_str())
                    .with("suggest", if ambiguous { String::new() } else { suggest(roster, &name) })
                    .with("ambiguous", ambiguous).with("choice", if add_it { "add" } else { &choice }));
            }
            // не нашёлся — как решил преподаватель: это студент из списка, добавить или пропустить
            let mapped = if found.is_none() && !choice.is_empty() && choice != "add" && choice != "skip" && roster.contains(&choice) {
                if apply {
                    let mut al = j.aliases_of(&g, &choice);
                    if !al.iter().any(|a| norm(a) == norm(&name)) {
                        al.push(name.split_whitespace().collect::<Vec<_>>().join(" "));
                        j.set_aliases(&g, &choice, &al);
                    }
                }
                Some(choice.clone())
            } else {
                found
            };
            // строку не загрузим — но непонятные слова в ней всё равно покажем (выбрать, что они значат)
            if mapped.is_none() && (choice == "skip" || !add_it) {
                if b.kind == "grades" {
                    for c in 0..b.heads.len() {
                        if !cols[c].5 || cols[c].4 || o.skip_columns.contains(&cols[c].0) || c >= r.len() || cell_grade(&r[c]).is_some() {
                            continue;
                        }
                        let k = word_key(r[c].trim().trim_end_matches(['*', '•']));
                        if !k.is_empty() && k != "-" && k != "—" {
                            grade_unknown.entry(k).or_insert_with(|| (r[c].trim().to_string(), 0)).1 += 1;
                        }
                    }
                } else {
                    for (c, h) in b.heads.iter().enumerate() {
                        if c <= b.name_col || head_date(h, start_year).is_none() {
                            continue;
                        }
                        let raw = r.get(c).map(|x| x.as_str()).unwrap_or("");
                        if !raw.trim().is_empty() && read_att(raw).is_empty() {
                            att_unknown.entry(word_key(raw)).or_insert_with(|| (raw.trim().to_string(), 0)).1 += 1;
                        }
                    }
                }
            }
            let student = match mapped {
                Some(s) => s,
                None if choice == "skip" => continue,
                None if add_it => {
                    let s = name.split_whitespace().collect::<Vec<_>>().join(" ");
                    if apply {
                        j.ensure_group(&g);
                        let l = j.rosters.entry(g.clone()).or_default();
                        if !l.contains(&s) {
                            l.push(s.clone());
                        }
                    }
                    if !counted.contains(&(g.clone(), s.clone())) {
                        stat(&mut per, &g, "students_new", 1);
                    }
                    s
                }
                None => {
                    if !unknown.contains(&name) {
                        unknown.push(name.clone());
                    }
                    continue;
                }
            };
            if counted.insert((g.clone(), student.clone())) {
                stat(&mut per, &g, "students", 1);
            }
            let auto5 = |index:usize| {
                let (_,label,subject,semester,_,_,_,_) = &cols[index];
                let named_final=matches!(norm(label).as_str(),"итоговый тест"|"итоговый тест за семестр");
                let selected=if subject.is_empty(){local_rules.get(&g).unwrap_or(&Json::Null)}else{o.rules.get(subject)}.get("semesters").as_arr().iter().any(|t|
                    t.get("semester").as_str()==Some(semester) && t.get("test_code").as_str()
                    .is_some_and(|s|!s.is_empty() && super::journal::topic_label(s)==label));
                (named_final || selected) && yellow.get(&b.sheet).is_some_and(|m|m.contains(&(b.first_row+row,index)))
                    && cols.iter().enumerate().any(|(i,col)| col.4 && col.2==*subject && col.3==*semester
                        && credit_groups.get(&col.0).is_none_or(|dest|*dest==g) && r.get(i).is_some_and(|x|x.trim()=="+"))
            };
            for (c,_) in b.heads.iter().enumerate() {
                let (id, _, subject, semester, credit, active, _, _) = &cols[c];
                if !active || o.skip_columns.contains(id) || rejected.contains(id) || c >= r.len() { continue; }
                if *credit {
                    if credit_groups.get(id).is_some_and(|dest|*dest!=g){continue;}
                    if let Some(mark) = credit_value(&r[c]).filter(|_|o.import_credits) {
                        let Some((year,deferred))=credit_year(o,subject,semester,local_rules.get(&g)) else {
                            let note=format!("Отметки {id} пропущены для группы «{g}»: проверьте вид аттестации, семестр и учебный год.");
                            if !skipped.contains(&note){skipped.push(note);}continue
                        };
                        let yellow_five=mark=="+" && cols.iter().enumerate().any(|(i,col)| col.5 && !col.4
                            && !o.skip_columns.contains(&col.0) && !rejected.contains(&col.0) && col.2==*subject
                            && col.3==*semester && auto5(i));
                        let entry=term_marks.entry((g.clone(),student.clone(),subject.clone(),semester.clone(),year))
                            .or_insert((mark,false,deferred,id.clone()));
                        if entry.0!=mark {
                            conflicts.insert(format!("Разные отметки за один семестр: {} и {}. Оставьте один столбец.",entry.3,id));
                        } else {entry.1 |= yellow_five;}

                    }
                }
            }
            if b.kind == "grades" {
                for (c, h) in b.heads.iter().enumerate() {
                    let (id, label, subject, semester, credit, active, _, qualified) = &cols[c];
                    if *credit || !active || o.skip_columns.contains(id) || rejected.contains(id) || c >= r.len() { continue; }
                    let (label,subject,semester,qualified)=(label.as_str(),subject.as_str(),semester.as_str(),*qualified);
                    if auto5(c) {
                        stat(&mut per,&g,"display_fives",1);
                        continue;
                    }
                    let heading = h.trim();
                    let codes = topic_plan.topic_keys_named(&g, label);
                    let explicit = qualified || !subject.is_empty() || !semester.is_empty() || local_rules.contains_key(&g);
                    let tz = super::report::TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
                    let options: Vec<_> = codes.iter().filter(|key| {
                        let t = topic_plan.topic(&g, key);
                        ((!qualified && subject.is_empty() && !local_rules.contains_key(&g)) || t.subject == subject)
                            && ((!qualified && semester.is_empty()) || {
                                let actual=topic_plan.topic_dates(&g,key,&t,tz).1;
                                actual==semester || numbered_period(&actual).zip(numbered_period(semester)).is_some_and(|(a,b)|a==b)
                            })
                    }).collect();
                    if options.len() > 1 {
                        let note = format!("«{heading}» в группе «{g}» неоднозначна. Выберите предмет и семестр перед импортом.");
                        if !skipped.contains(&note) { skipped.push(note); }
                        continue;
                    }
                    let code = if let Some(key) = options.first() { (*key).clone() }
                        else if explicit { topic_plan.fresh_topic_key(&g, label, subject, semester) }
                        else { label.to_owned() };
                    // расчётные столбцы журнала этой группы не загружаем
                    if j.calcs.get(&g).map(|l| l.iter().any(|x| norm(&x.name) == norm(&code))).unwrap_or(false) {
                        continue;
                    }
                    let kind = hints.get(&c).copied().unwrap_or_else(|| auto_kind(label, ""));
                    let source = sheet.and_then(|m| m.get(&(b.first_row + row, c)));
                    let original = source.filter(|(k, _)| !j.codes_of(&g).contains(&code) || j.kind_of(&g, &code) == *k);
                    let v = match original.map(|(_, raw)| *raw).or_else(|| cell_grade(&r[c])) {
                        Some(v) => v,
                        None => {
                            let raw = r[c].trim();
                            let k = word_key(raw.trim_end_matches(['*', '•']));
                            if k.is_empty() || k == "-" || k == "—" {
                                continue;
                            }
                            let e = grade_unknown.entry(k.clone()).or_insert_with(|| (raw.to_string(), 0));
                            e.1 += 1;
                            match o.grade_words.get(&k).and_then(|x| x.replace(',', ".").parse::<f64>().ok()) {
                                Some(v) => v,
                                None => continue,
                            }
                        }
                    };
                    if options.is_empty() {
                        topic_plan.set_topic(&g, &code, super::journal::Topic {
                            kind: kind.to_owned(), subject: subject.to_owned(), semester: semester.to_owned(), ..Default::default()
                        });
                    }
                    code_scopes.entry(code.clone()).or_insert_with(|| {
                        let t = topic_plan.topic(&g, &code);
                        let term = topic_plan.topic_dates(&g, &code, &t, tz).1;
                        [t.subject, term].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
                    });
                    match all_codes.iter_mut().find(|x| x.0 == code) {
                        Some(x) => x.1 += 1,
                        None => all_codes.push((code.clone(), 1, !j.codes_of(&g).contains(&code), kind.to_string())),
                    }
                    if o.only_codes.as_ref().map(|l| !l.contains(&code)).unwrap_or(false) {
                        continue;
                    }
                    // «2•», «2*» — нарушение (ИИ, списывание или то и другое — по пояснению)
                    let target=(g.clone(),student.clone(),code.clone());
                    let prior=written_sources.entry(target).or_insert_with(||id.to_owned());
                    if prior!=id {
                        let note=format!("«{label}»: {prior} и {id} адресуют одну оценку. Разведите столбцы по семестрам или снимите выбор с одного.");
                        if apply {return Err(note);}
                        conflicts.insert(note);
                        continue;
                    }
                    let sym = mark_of(&r[c]);
                    if !sym.is_empty() {
                        *seen_marks.entry(sym.to_string()).or_insert(0) += 1;
                    }
                    let viol = meaning(sym);
                    let exists = j.codes_of(&g).contains(&code);
                    if !exists && !new_topics.iter().any(|(x, _)| x == &code) {
                        new_topics.push((code.clone(), kind.to_string()));
                        stat(&mut per, &g, "topics_new", 1);
                    }
                    let old = j.entries.iter().find(|e| e.group == g && e.student == student && e.code == code).cloned();
                    match &old {
                        Some(e) if e.grade.map(|x| (x - v).abs() < 1e-9).unwrap_or(false) && (viol.is_empty() || e.violation == viol) => {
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
                    if !viol.is_empty() {
                        stat(&mut per, &g, "violations", 1);
                    }
                    if apply {
                        j.ensure_group(&g);
                        if !exists {
                            j.set_topic(&g, &code, super::journal::Topic {
                                kind: kind.to_owned(), subject: subject.to_owned(), semester: semester.to_owned(), ..Default::default()
                            });
                        }
                        let mut e = old.unwrap_or(Entry { group: g.clone(), student: student.clone(), code: code.clone(), date: now, ..Default::default() });
                        e.grade = Some(v);
                        if e.file.is_empty() {
                            e.file = "из Excel".into();
                        }
                        if !viol.is_empty() {
                            e.violation = viol.clone();
                        }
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
                    let raw = r.get(c).map(|x| x.as_str()).unwrap_or("");
                    let mut m = read_att(raw);
                    if m.is_empty() && !raw.trim().is_empty() {
                        let k = word_key(raw);
                        match o.att_words.get(&k) {
                            Some(v) => m = att_norm(v),
                            None => {}
                        }
                        let e = att_unknown.entry(k).or_insert_with(|| (raw.trim().to_string(), 0));
                        e.1 += 1;
                    }
                    match all_dates.iter_mut().find(|x| x.0 == date) {
                        Some(x) => x.2 += !m.is_empty() as i64,
                        None => all_dates.push((date.clone(), note.clone(), !m.is_empty() as i64)),
                    }
                    if o.only_dates.as_ref().map(|l| !l.contains(&date)).unwrap_or(false) {
                        continue;
                    }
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
                let n = b.heads.iter().skip(b.name_col + 1).filter_map(|h| head_date(h, start_year)).filter(|(d, _)| o.only_dates.as_ref().map(|l| l.contains(d)).unwrap_or(true)).count() as i64;
                let e = per.entry(o.group.clone()).or_insert_with(Json::obj);
                e.set("lessons", n);
            }
        }
    }
    if apply && !conflicts.is_empty(){return Err(conflicts.iter().cloned().collect::<Vec<_>>().join("; "));}
    for ((g,student,subject,semester,year),(mark,yellow_five,deferred,_)) in term_marks {
        let prior=j.attestation_history.get(&g).into_iter().flatten().find(|x|
            super::attestation::match_history(x,&student,&subject,&semester,&year));
        let prior_mark=prior.map_or("",super::attestation::manual_term_mark);
        let prior_five=prior.is_some_and(|x|x.get("imported_auto_five").bool_or(false));
        if !prior_mark.is_empty() && prior_mark!=mark && !o.replace_credits {
            stat(&mut per,&g,"credit_kept",1);
        } else if prior_mark!=mark || (yellow_five && !prior_five) {
            stat(&mut per,&g,if mark=="+" {"credits"} else {"noncredits"},1);
            if deferred {stat(&mut per,&g,"deferred_credits",1);}
            if apply {
                if !subject.is_empty() {
                    let subjects=j.assigned_subjects.entry(g.clone()).or_default();
                    if !subjects.contains(&subject) {subjects.push(subject.clone());}
                }
                super::attestation::set_semester_mark(j,&g,&student,&subject,&semester,&year,mark,yellow_five);
            }
        }
    }
    let groups = Json::Arr(per.iter().map(|(g, v)| v.clone().with("group", g.as_str())).collect());
    let words = |m: &std::collections::BTreeMap<String, (String, i64)>, dict: &std::collections::BTreeMap<String, String>| -> Json {
        Json::Arr(m.iter().map(|(k, (sample, n))| Json::obj().with("word", k.as_str()).with("sample", sample.as_str()).with("n", *n).with("value", dict.get(k).cloned().map(Json::Str).unwrap_or(Json::Null))).collect())
    };
    let mut marks = Json::obj();
    for (sym, n) in &seen_marks {
        marks.set(sym, Json::obj().with("count", *n).with("legend", legend.get(sym).cloned().unwrap_or_default()).with("meaning", { let m = meaning(sym); if m.is_empty() { "none".to_string() } else { m } }));
    }
    all_dates.sort();
    let codes_j = Json::Arr(all_codes.iter().map(|(c, n, new, k)| Json::obj().with("code", c.as_str()).with("code_label", super::journal::topic_label(c)).with("scope_label", code_scopes.get(c).map_or("", String::as_str)).with("n", *n).with("new", *new).with("kind", k.as_str())).collect());
    let dates_j = Json::Arr(all_dates.iter().map(|(d, note, n)| Json::obj().with("date", d.as_str()).with("note", note.as_str()).with("n", *n)).collect());
    Ok(Json::obj()
        .with("conflicts", conflicts.into_iter().collect::<Vec<_>>())
        .with("preset_inferred",inferred.is_some())
        .with("export_preset",preset.or(inferred))
        .with("columns", Json::Arr(input_columns))
        .with("codes", codes_j)
        .with("dates", dates_j)
        .with("groups", groups)
        .with("unknown", unknown)
        .with("unknown_info", Json::Arr(unknown_info))
        .with("att_words", words(&att_unknown, &o.att_words))
        .with("grade_words", words(&grade_unknown, &o.grade_words))
        .with("skipped", skipped)
        .with("blocks", bl.len())
        .with("marks", marks))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_is_restored_only_from_the_unchanged_generated_cell() {
        assert_eq!(source_grade("", "—"), None);
        assert_eq!(source_grade(RETURN_FORMULA,"4"), None);
        assert_eq!(source_grade("MAX(2,1.2)", "2"), None);
        let f = test_formula("test", 1.2, "*");
        assert_eq!(source_grade(&f,"2*"),Some(("test",1.2,"2*")));
        assert_eq!(source_grade(&f,""),Some(("test",1.2,"2*")));
        assert_eq!(source_grade(&f,"2"), None);
        assert_eq!(source_grade(&f,"3*"), None);
        assert_eq!(source_grade("", "2*"), None);
    }

    #[test]
    fn horizontal_terms_remap_preserves_credits_and_real_fives() {
        let mut zip=super::super::zip::ZipWriter::new();
        zip.add_str("xl/workbook.xml",r#"<workbook xmlns:r="r"><sheets><sheet name="Журнал" sheetId="1" r:id="w"/></sheets></workbook>"#);
        zip.add_str("xl/_rels/workbook.xml.rels",r#"<Relationships><Relationship Id="w" Target="worksheets/sheet.xml"/></Relationships>"#);
        zip.add_str("xl/styles.xml",r#"<styleSheet><fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><cellXfs><xf fillId="0"/><xf fillId="1"/></cellXfs></styleSheet>"#);
        let text=|pos:&str,v:&str|format!(r#"<c r="{pos}" t="inlineStr"><is><t>{v}</t></is></c>"#);
        let test="Итоговый тест за семестр";
        let credit="Зачёт за семестр (+/-)";
        let a="1 семестр 2026/27"; let b="2 семестр 2026/27";
        let mut xml=String::from("<worksheet><sheetData>");
        let mut row=|i:usize,items:&[(&str,&str)]|{
            xml.push_str(&format!(r#"<row r="{i}">"#));
            for (col,v) in items {if *v=="yellow"{xml.push_str(&format!(r#"<c r="{col}{i}" s="1"><v>5</v></c>"#))}
                else {xml.push_str(&text(&format!("{col}{i}"),v));}}
            xml.push_str("</row>");
        };
        row(3,&[("A","1 семестр 2026/2027"),("G","2 семестр 2026/2027")]);
        row(4,&[("A","Студент"),("B","ПР1"),("C",test),("D",credit),("E","Долги"),
            ("G","ПР1"),("H",test),("I",credit),("J","Резерв"),("K","Пусто")]);
        row(5,&[("A","Тестов Иван"),("B","4"),("C","yellow"),("D","+"),("E","4"),("G","3"),("H","5"),("I","+"),("J","4")]);
        row(6,&[("A","Петров Олег"),("B","3"),("C","5"),("D","-"),("G","4")]);
        xml.push_str("</sheetData></worksheet>");
        zip.add_str("xl/worksheets/sheet.xml",&xml);
        let file=zip.finish();
        let mut j=Journal::default();
        let rule=Json::obj().with("kind","credit").with("academic_year","2026/2027").with("semesters",
            Json::Arr(vec![Json::obj().with("semester",a),Json::obj().with("semester",b)]));
        let mut o=Opts {subject:"ИТ".into(),group:"Г".into(),grades:true, import_credits:true, overwrite:true,
            rules:Json::obj().with("ИТ",rule), ..Default::default()};
        o.column_semesters.insert("Журнал!J4".into(),a.into());
        let dry=run(&mut j,&file,&o,false,2026,1).unwrap();
        assert_eq!(dry.get("columns").as_arr().len(),8);
        assert!(dry.get("columns").as_arr().iter().any(|c|c.get("id").as_str()==Some("Журнал!K4") && c.get("n").i64_or(-1)==0));
        assert!(j.entries.is_empty() && j.attestation_history.is_empty());
        let done=run(&mut j,&file,&o,true,2026,1).unwrap();
        assert_eq!(done.get("groups").as_arr()[0].get("credits").i64_or(0),2);
        assert_eq!(done.get("groups").idx(0).get("noncredits").i64_or(0),1);
        assert_eq!(done.get("export_preset").get("sem_mode").as_str(),Some("template"));
        assert!(done.get("preset_inferred").bool_or(false));
        assert!(j.attestation_history["Г"].iter().any(|r|r.get("student").as_str()==Some("Петров Олег") && r.get("manual_minus").bool_or(false)));
        assert_eq!(credit_value("−"),Some("-")); assert_eq!(credit_value(""),None); assert_eq!(credit_value("—"),None);
        let grade=|n:&str,label:&str,sem:&str| j.entries.iter().find(|e|e.student==n && super::super::journal::topic_label(&e.code)==label && j.topic("Г",&e.code).semester==sem).and_then(|e| e.grade);
        assert_eq!(grade("Тестов Иван","ПР1",a),Some(4.));
        assert_eq!(grade("Тестов Иван","ПР1",b),Some(3.));
        assert_eq!(grade("Тестов Иван","Резерв",a),Some(4.));
        assert_eq!(grade("Тестов Иван",test,a),None);
        assert_eq!(grade("Тестов Иван",test,b),Some(5.));
        assert_eq!(grade("Петров Олег",test,a),Some(5.));
        assert!(!j.codes_of("Г").iter().any(|c|matches!(c.as_str(),"Долги"|"Пусто")));
        // Same destination conflict skips both inputs instead of combining their marks.
        o.column_semesters.insert("Журнал!G4".into(),a.into());
        let conflict=run(&mut j,&file,&o,false,2026,1).unwrap();
        assert!(conflict.get("skipped").str_list().iter().any(|s|s.contains("повторяется")));
        o.skip_columns.insert("Журнал!B4".into());
        let fixed=run(&mut j,&file,&o,false,2026,1).unwrap();
        assert!(!fixed.get("skipped").str_list().iter().any(|s|s.contains("повторяется")));
    }

    #[test]
    fn heads() {
        assert!(is_computed_head("Средний по работам и тестам"));
        assert!(is_computed_head("Итог (тесты+задания+итоговый тест)"));
        assert!(is_computed_head("Зачёт за семестр (+/-) · 1 сем. · Тест"));
        assert!(is_computed_head("Зачёт с оценкой за семестр (балл)"));
        assert!(is_computed_head("Экзамен за семестр (балл) · 2 сем."));
        assert!(is_computed_head("Итог по предмету: экзамен"));
        assert!(!is_computed_head("Экзамен"));
        assert!(!is_computed_head("Итоговый тест"));
        assert!(!is_computed_head("ПР4.1"));
        assert_eq!(head_date("27.11 (Д)", 2026), Some(("2026-11-27".into(), "Д".into())));
        assert_eq!(head_date("15.01", 2026).map(|x| x.0), Some("2027-01-15".into()));
        assert_eq!(head_date("ПР1", 2026), None);
        assert_eq!(cell_grade("2•"), Some(2.0));
        assert_eq!(cell_grade("4,5*"), Some(4.5));
        assert_eq!(cell_grade("+"), None);
        assert_eq!(attendance_mark("Уваж"), "у");
        assert_eq!(attendance_mark(""), "");
        assert_eq!(attendance_mark("  "), "");
    }

    #[test]
    fn joined_and_summary_skip_metrics_not_work_titles() {
        let cols = |items: &[&str]| computed_columns(&items.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for term in ["1 сем. 2026/27", "2 семестр 2026/2027", "1 сем.", "2 семестр", "I", "Осень"] {
            let heads = ["Средний по работам и тестам", "Средний по тестам", "Сдано, %", "Долги",
                "Нарушения", "Округлённый средний", "Итоговый тест", "Итоговая аттестация",
                "Тест: Долги", "Средний балл выборки"].map(|h| format!("{term}: {h}"));
            assert_eq!(computed_columns(&heads), [true,true,true,true,true,true,false,false,false,false]);
        }
        assert_eq!(cols(&["Осень: средний", "Осень: оценок", "Осень: итоговая аттестация"]), [true;3]);
        assert_eq!(cols(&["Тест: Средний", "Проект: Долги", "ПР: Округлённый средний"]), [false;3]);
        assert_eq!(cols(&["1 сем.: Средний", "2 сем. 2026/27: Долги"]), [true;2]);
    }

    #[test]
    fn import_keeps_names_distinct_in_preview_and_on_write() {
        use super::super::report::{xlsx_pages, XBlock, XPage};
        let book = |names: &[&str]| xlsx_pages(&[XPage {
            name: "Журнал".into(), widths: vec![30, 12, 12], frozen: 1,
            blocks: vec![XBlock {
                bands: vec![], period: String::new(), notes: vec![], lead: 1, formulas: Default::default(),
                title: String::new(), heads: vec!["Студент".into(), "1 сем.: ПР1".into(), "1 сем.: Долги".into()],
                rows: names.iter().enumerate().map(|(i, n)| vec![n.to_string(), (i+3).to_string(), "0".into()]).collect(),
                fills: vec![],
            }],
        }]);
        let mut o = Opts { group: "Г".into(), grades: true, overwrite: true, ..Default::default() };
        for names in [["Пример А", "Пример Б", "Пример В"],
            ["Тестов Лев Иванович", "Тестов Лев Петрович", "Тестов Иван Сергеевич"]] {
            for add in [false, true] {
                o.add_students = add;
                let mut j = Journal::default();
                let bytes = book(&names);
                let dry = run(&mut j, &bytes, &o, false, 2026, 0).unwrap();
                assert!(j.entries.is_empty() && j.rosters.is_empty());
                let applied = run(&mut j, &bytes, &o, true, 2026, 0).unwrap();
                assert_eq!(dry.get("groups"), applied.get("groups"));
                assert_eq!(j.rosters["Г"], names);
                assert_eq!(j.entries.len(), 3);
                for (i, n) in names.into_iter().enumerate() {
                    assert_eq!(j.entries[i].student, n);
                    assert_eq!(j.entries[i].grade, Some((i+3) as f64));
                }
                run(&mut j, &bytes, &o, true, 2026, 1).unwrap();
                assert_eq!((j.rosters["Г"].len(), j.entries.len()), (3, 3));
            }
        }
        let mut j = Journal::default();
        j.rosters.insert("Г".into(), vec!["Тестов Лев Иванович".into(),"Тестов Лев Петрович".into()]);
        let bytes = book(&["Тестов Лев", "Тестов Л. П."]);
        let applied = run(&mut j, &bytes, &o, true, 2026, 0).unwrap();
        assert_eq!(applied.get("unknown").str_list(), ["Тестов Лев"]);
        assert_eq!(j.rosters["Г"].len(), 2);
        assert_eq!(j.entries.len(), 1);
        assert_eq!(j.entries[0].student, "Тестов Лев Петрович");
        let mut j = Journal::default();
        j.rosters.insert("Г".into(), vec!["Тестов Лев".into()]);
        let bytes = book(&["Тестов Лев Иванович", "Тестов Лев Петрович"]);
        let dry = run(&mut j, &bytes, &o, false, 2026, 0).unwrap();
        assert_eq!(dry.get("unknown").as_arr().len(), 2);
        run(&mut j, &bytes, &o, true, 2026, 0).unwrap();
        assert!(j.entries.is_empty());
        o.who.insert("Тестов Лев Петрович".into(), "Тестов Лев".into());
        run(&mut j, &bytes, &o, true, 2026, 0).unwrap();
        assert_eq!(j.entries.len(), 1);
        assert_eq!(j.entries[0].grade, Some(4.));
    }

    #[test]
    fn imports_rows_after_preview_limit_and_preserves_cell_text() {
        use super::super::report::{xlsx_pages, XBlock, XPage};
        let mut rows = vec![vec!["Грушин Олег".into(), "3".into()]; 510];
        rows.push(vec!["Сливкина Ада".into(), "4,5".into()]);
        let book = xlsx_pages(&[XPage {
            name: "Журнал «сети»".into(), widths: vec![30, 30], frozen: 1,
            blocks: vec![XBlock {
                bands: vec![], period: String::new(),
                notes: Vec::new(),
                lead: 1,
                formulas: Default::default(),
                title: "Журнал Т-1".into(),
                heads: vec!["Студент".into(), "Вычисления | C: сложение\nи округление".into()],
                rows, fills: vec![],
            }],
        }]);
        let sheets = super::super::docview::xlsx_table_rows(&book).unwrap();
        let blocks = blocks(&sheets, 2026, &BTreeSet::new());
        assert_eq!(blocks[0].sheet, "Журнал «сети»");
        assert_eq!(blocks[0].heads[1], "Вычисления | C: сложение\nи округление");
        assert_eq!(blocks[0].rows.len(), 511);

        let dir = std::env::temp_dir().join(format!("pv-jimport-large-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut journal = Journal::load(&dir);
        let opts = Opts { group: "Т-1".into(), add_students: true, grades: true, ..Default::default() };
        run(&mut journal, &book, &opts, true, 2026, 1).unwrap();
        assert!(journal.entries.iter().any(|e| e.student == "Сливкина Ада" && e.grade == Some(4.5)));
        std::fs::remove_dir_all(dir).unwrap();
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
                XBlock { bands: vec![], period: String::new(), notes: Vec::new(), lead: 2, formulas: Default::default(), title: "Журнал группы Т-1".into(), heads: s(&["№", "Студент", "ПР1", "ПР4.1", "Тест 1", "Средний", "Долги", "Итоговый тест", "Итог"]), rows: vec![s(&["1", "Грушин Олег", "5", "4,5", "3", "4,17", "0", "4", "4,1"]), s(&["2", "Сливкина Ада", "", "2•", "4", "3", "1", "", ""])], fills: vec![] },
                XBlock { bands: vec![], period: String::new(), notes: Vec::new(), lead: 2, formulas: Default::default(), title: "С учётом того, что несданные работы — это «2»".into(), heads: s(&["№", "Студент", "ПР1"]), rows: vec![s(&["1", "Грушин Олег", "5"]), s(&["2", "Сливкина Ада", "2"])], fills: vec![] },
                XBlock { bands: vec![], period: String::new(), notes: Vec::new(), lead: 2, formulas: Default::default(), title: "• — «2» за списывание; пустая клетка — оценки нет".into(), heads: vec![], rows: vec![], fills: vec![] },
                XBlock { bands: vec![], period: String::new(), notes: Vec::new(), lead: 2, formulas: Default::default(), title: "Посещаемость".into(), heads: s(&["№", "ФИО", "23.10", "27.11 (Д)", "Посещено"]), rows: vec![s(&["1", "Грушин Олег", "+", "+-", "2"]), s(&["2", "Сливкина Ада", "", "н", "0"]), s(&["", "Было на занятии", "1", "1", ""])], fills: vec![] },
            ],
        }]);
        let dir = std::env::temp_dir().join(format!("pv_jimp_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut j = Journal::load(&dir);
        j.ensure_group("Т-1");
        j.rosters.insert("Т-1".into(), vec!["Грушин Олег".into(), "Сливкина Ада".into()]);
        let o = Opts { group: "Т-1".into(), add_students: false, overwrite: true, grades: true, attendance: true, ..Default::default() };
        let dry = run(&mut j, &book, &o, false, 2026, 1).unwrap();
        let g = &dry.get("groups").as_arr()[0];
        assert_eq!(g.get("grades_new").i64_or(0), 6, "{}", dry.to_string());
        assert_eq!(g.get("topics_new").i64_or(0), 4);
        assert!(j.entries.is_empty());
        run(&mut j, &book, &o, true, 2026, 1).unwrap();
        let e = j.entries.iter().find(|e| e.student == "Сливкина Ада" && e.code == "ПР4.1").unwrap();
        assert_eq!((e.grade, e.violation.as_str()), (Some(2.0), "plagiarism"));
        assert_eq!(dry.get("marks").get("•").get("meaning").str_or(""), "plagiarism");
        // «2» за несданные из второго блока не попали
        assert!(!j.entries.iter().any(|e| e.student == "Сливкина Ада" && e.code == "ПР1"));
        assert_eq!(j.kind_of("Т-1", "Итоговый тест"), "exam");
        assert!(!j.codes_of("Т-1").contains(&"Итог".to_string()));
        assert_eq!(j.lessons_of("Т-1").len(), 2);
        assert_eq!(j.lessons_of("Т-1")[1].note, "Д");
        assert_eq!(j.mark("Т-1", "Грушин Олег", "2026-11-27"), "+-");
        assert_eq!(j.mark("Т-1", "Сливкина Ада", "2026-11-27"), "н");
        // только выбранные темы и даты
        let mut j2 = Journal::load(&dir.join("b"));
        j2.ensure_group("Т-1");
        j2.rosters.insert("Т-1".into(), vec!["Грушин Олег".into(), "Сливкина Ада".into()]);
        let o2 = Opts { only_codes: Some(vec!["ПР1".into()]), only_dates: Some(vec!["2026-10-23".into()]), ..o };
        let r = run(&mut j2, &book, &o2, true, 2026, 1).unwrap();
        assert_eq!(r.get("codes").as_arr().len(), 4);
        assert_eq!(j2.entries.len(), 1);
        assert_eq!(j2.lessons_of("Т-1").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_students_and_words() {
        use super::super::report::{xlsx_pages, XBlock, XPage};
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let book = xlsx_pages(&[XPage {
            name: "Журнал".into(),
            widths: vec![5, 30],
            frozen: 2,
            blocks: vec![
                XBlock { bands: vec![], period: String::new(), notes: Vec::new(), lead: 2, formulas: Default::default(), title: "Журнал".into(), heads: s(&["№", "Студент", "ПР1", "Зачёт"]), rows: vec![s(&["1", "Морошкина Ада Петровна", "5", "зачтено"]), s(&["2", "Новенький Лев", "4", "н/я"])], fills: vec![] },
                XBlock { bands: vec![], period: String::new(), notes: Vec::new(), lead: 2, formulas: Default::default(), title: "Посещаемость".into(), heads: s(&["№", "ФИО", "23.10", "30.10"]), rows: vec![s(&["1", "Морошкина Ада Петровна", "Уваж.", "не был"]), s(&["2", "Новенький Лев", "+", "был"])], fills: vec![] },
            ],
        }]);
        let dir = std::env::temp_dir().join(format!("pv_jimp2_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut j = Journal::load(&dir);
        j.ensure_group("Т-1");
        // сменила фамилию: в списке — новая, в файле — прежняя
        j.rosters.insert("Т-1".into(), vec!["Сливкина Ада Петровна".into(), "Грушин Олег".into()]);
        let o = Opts { group: "Т-1".into(), overwrite: true, grades: true, attendance: true, ..Default::default() };
        let dry = run(&mut j, &book, &o, false, 2026, 1).unwrap();
        let info = dry.get("unknown_info").as_arr();
        assert_eq!(info.len(), 2);
        assert_eq!(info[0].get("suggest").str_or(""), "Сливкина Ада Петровна", "то же имя и отчество");
        let aw: Vec<String> = dry.get("att_words").as_arr().iter().map(|w| w.get("word").str_or("")).collect();
        assert_eq!(aw, vec!["не был", "уваж"]);
        let gw: Vec<String> = dry.get("grade_words").as_arr().iter().map(|w| w.get("word").str_or("")).collect();
        assert_eq!(gw, vec!["зачтено", "н/я"]);
        let mut o2 = o;
        o2.who.insert("Морошкина Ада Петровна".into(), "Сливкина Ада Петровна".into());
        o2.who.insert("Новенький Лев".into(), "skip".into());
        o2.att_words.insert("уваж".into(), "у".into());
        o2.att_words.insert("не был".into(), "н".into());
        o2.grade_words.insert("зачтено".into(), "5".into());
        run(&mut j, &book, &o2, true, 2026, 1).unwrap();
        assert_eq!(j.mark("Т-1", "Сливкина Ада Петровна", "2026-10-23"), "у");
        assert_eq!(j.mark("Т-1", "Сливкина Ада Петровна", "2026-10-30"), "н");
        assert_eq!(j.entries.iter().find(|e| e.code == "Зачёт").and_then(|e| e.grade), Some(5.0));
        assert!(!j.rosters["Т-1"].iter().any(|n| n.contains("Новенький")));
        // прежняя фамилия запомнилась: в следующий раз находится сама
        assert_eq!(j.find_student("Т-1", "Морошкина Ада"), Some("Сливкина Ада Петровна".into()));
        assert_eq!(j.student_for("Т-1", "Морошкина_ПР1.docx", None).0, "Сливкина Ада Петровна");
        // переименование сохраняет прежнее ФИО
        j.rename_student("Т-1", "Грушин Олег", "Грушин-Лесной Олег");
        assert_eq!(j.find_student("Т-1", "Олег Грушин"), Some("Грушин-Лесной Олег".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
