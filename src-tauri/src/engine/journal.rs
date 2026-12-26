//! Журнал группы за семестр: списки студентов, оценки по всем работам (ПР1…ПРn).
//! Хранится в `journal.json` рядом с настройками и не зависит от текущей сессии.

use super::json::{self, Json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Recognise only a semester band, not arbitrary headings which happen to contain a number.
/// The second result is empty for a label without an academic year.
pub(super) fn numbered_period(s: &str) -> Option<(u8, String)> {
    let n = s.to_lowercase();
    let mut w = n.split_whitespace();
    let number: u8 = w.next()?.trim_end_matches("-й").parse().ok()?;
    if !(1..=2).contains(&number) || !matches!(w.next(), Some("семестр" | "сем.")) { return None; }
    let Some(year) = w.next() else { return Some((number, String::new())); };
    if w.next().is_some() { return None; }
    let (a,b) = year.split_once('/')?;
    let first = a.parse::<u16>().ok()?;
    if !(1000..=9998).contains(&first) || !(b == (first+1).to_string() || b == format!("{:02}",(first+1)%100)) { return None; }
    Some((number, format!("{first}/{}",first+1)))
}

/// Исходный балл нужен для порога теста. Ноль не округляем: у него отдельная настройка.
pub fn test_grade(value: f64) -> f64 {
    if value > 0.0 && value < 2.0 { 2.0 } else { value }
}

/// У работы ноль означает возврат на доработку, а не выставленную оценку.
pub fn returned_work(kind: &str, raw: Option<f64>) -> bool {
    kind == "work" && raw == Some(0.0)
}

// A legacy code remains its own key. Only colliding displays need an
// opaque key; metadata, grades and references still use the same key on disk.
const TOPIC_KEY_PREFIX: &str = "@pv-pr:";
pub fn topic_label(code: &str) -> &str {
    code.strip_prefix(TOPIC_KEY_PREFIX)
        .and_then(|s| s.split_once(':'))
        .filter(|(id, label)| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) && !label.is_empty())
        .map_or(code, |(_, label)| label)
}

pub fn topic_heading(code: &str, subject: &str, semester: &str) -> String {
    format!("{} [предмет: {subject}; семестр: {semester}]", topic_label(code))
}

pub fn split_topic_heading<'a>(head: &'a str, subject: &'a str, semester: &'a str) -> (&'a str, &'a str, &'a str) {
    if let Some((label, scope)) = head.strip_suffix(']').and_then(|h| h.rsplit_once(" [предмет: ")) {
        if let Some((s, t)) = scope.split_once("; семестр: ") {
            return (label, s, t);
        }
    }
    (head, subject, semester)
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub group: String,
    pub student: String,
    /// None для ручных оценок и старых записей без доказуемой связи с работой.
    pub origin: Option<super::submission::Origin>,
    pub code: String,
    pub grade: Option<f64>,
    pub violation: String,
    pub date: u64,
    pub file: String,
    pub variant: String,
    pub comment: String,
    /// признаки стиля работы (`detect::style_features`) — для сравнения со следующими работами
    pub style: Vec<f64>,
    /// пометка: «ai_text» — в отзыве (например, из Moodle) упоминается ИИ или нейросеть
    pub flag: String,
    /// Темы ошибок и баллы по компетенциям на момент записи оценки.
    pub learning: Json,
}

/// Тема журнала (столбец) в группе: вид, предмет, семестр, когда выдана и до какого срока.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Topic {
    /// "" — определить по названию, "work" — работа, "test" — тест, "exam" — итоговая
    /// аттестация (итоговый тест, зачёт, экзамен: в средний не входит, своё значение «итоговая»),
    /// "custom" — свой столбец (пропуски, посещения…): в средний балл и долги не входит
    pub kind: String,
    pub title: String,
    /// Заголовок раздела для графика занятий; не входит в идентификатор темы.
    pub section: String,
    pub subject: String,
    /// "" — по дате выдачи или первой оценки
    pub semester: String,
    /// дата выдачи «2026-09-12»
    pub issued: String,
    /// срок сдачи «2026-09-20T23:59» или ""
    pub deadline: String,
    pub note: String,
    /// единица своего столбца: «пар», «ч»
    pub unit: String,
    /// короткое имя для шапки журнала («Тест Р1» вместо длинного названия теста)
    pub short: String,
    /// заголовок элемента в Moodle («Задание:Практическая работа 1») — под ним оценки уходят обратно
    pub moodle: String,
    /// шкала элемента в Moodle («100»), если не 5
    pub mscale: String,
    /// не ставить «2» за несдачу (необязательная работа): в выгрузке «несданные — это 2»
    /// и в тепловой карте с двойками клетка остаётся пустой
    pub no_two: bool,
    /// не считать долгом: несданная тема не идёт в «Долги», «2» за неё не ставится (доп. задание, по желанию)
    pub no_debt: bool,
}

impl Topic {
    pub fn to_json(&self) -> Json {
        Json::obj()
            .with("kind", self.kind.as_str())
            .with("title", self.title.as_str())
            .with("section", self.section.as_str())
            .with("subject", self.subject.as_str())
            .with("semester", self.semester.as_str())
            .with("issued", self.issued.as_str())
            .with("deadline", self.deadline.as_str())
            .with("note", self.note.as_str())
            .with("unit", self.unit.as_str())
            .with("short", self.short.as_str())
            .with("moodle", self.moodle.as_str())
            .with("mscale", self.mscale.as_str())
            .with("no_two", self.no_two)
            .with("no_debt", self.no_debt)
    }
    pub fn from_json(j: &Json) -> Topic {
        let f = |k: &str| j.get(k).str_or("").trim().to_string();
        Topic { kind: f("kind"), title: f("title"), section: f("section"), subject: f("subject"), semester: f("semester"), issued: f("issued"), deadline: f("deadline"), note: f("note"), unit: f("unit"), short: f("short"), moodle: f("moodle"), mscale: f("mscale"), no_two: j.get("no_two").bool_or(false), no_debt: j.get("no_debt").bool_or(false) }
    }
    pub fn is_empty(&self) -> bool {
        *self == Topic::default()
    }
}

/// Короткое имя для шапки журнала, если шифр длинный: «Тестирование по Разделу 1. …» → «Тест Р1»,
/// «Итоговый тест» → «Итог. тест». Пустая строка — сокращать не нужно или не получается.
pub fn auto_short(code: &str, title: &str) -> String {
    if code.chars().count() <= 14 {
        return String::new();
    }
    let src = if title.is_empty() { code } else { title };
    let low = src.to_lowercase().replace('ё', "е");
    let is_test = matches!(auto_kind(code, title), "test" | "exam");
    // номер после «раздел», «модуль», «тема»
    let num_after = |w: &str| -> Option<String> {
        let i = low.find(w)? + w.len();
        let rest: String = low[i..].chars().skip_while(|c| c.is_alphabetic() || *c == ' ' || *c == '№').take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let rest = rest.trim_end_matches('.').to_string();
        if rest.is_empty() { None } else { Some(rest) }
    };
    for (w, short) in [("раздел", "Р"), ("модул", "М"), ("тема", "Т"), ("глав", "Гл")] {
        if let Some(n) = num_after(w) {
            return if is_test { format!("Тест {}{}", short, n) } else { format!("{}{}", short, n) };
        }
    }
    if is_test {
        let pre = if low.contains("общий итогов") {
            "Общий итог. тест"
        } else if low.contains("итогов") {
            "Итог. тест"
        } else if low.contains("ознакомит") {
            "Ознак. тест"
        } else if low.contains("семестров") {
            "Сем. тест"
        } else if low.contains("входн") {
            "Входной тест"
        } else if low.contains("промежуточн") {
            "Промеж. тест"
        } else {
            ""
        };
        if !pre.is_empty() {
            return pre.to_string();
        }
    }
    // работы: «1.3. Задание 2. …» → «1.3.2», «1.4. Практическая работа …» → «1.4»
    let lead: String = low.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let lead = lead.trim_end_matches('.').to_string();
    let num_word = |words: &[&str]| -> Option<String> {
        for w in words {
            if let Some(i) = low.find(w) {
                let rest: String = low[i + w.len()..].chars().skip_while(|c| *c == ' ' || *c == '№' || *c == '#').take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                let rest = rest.trim_end_matches('.').to_string();
                return Some(rest);
            }
        }
        None
    };
    if !lead.is_empty() && lead.chars().any(|c| c.is_ascii_digit()) {
        return match num_word(&["задание", "задача", "упражнение"]) {
            Some(n) if !n.is_empty() => format!("{}.{}", lead, n),
            _ => lead,
        };
    }
    for (words, ab) in [(&["практическая работа", "практическое занятие", "практическ"][..], "ПР"), (&["лабораторная работа", "лабораторн"][..], "ЛР"), (&["контрольная работа"][..], "КР"), (&["самостоятельная работа"][..], "СР"), (&["курсовая работа", "курсовой проект"][..], "Курс."), (&["задание"][..], "Зад.")] {
        if let Some(n) = num_word(words) {
            return if n.is_empty() { ab.to_string() } else { format!("{}{}", ab, n) };
        }
    }
    // тест без номера: «Тест по разделу "Базы данных и запросы"» → «Тест: Базы данных»
    if is_test {
        let q: String = src.chars().skip_while(|c| !matches!(c, '"' | '«' | '“')).skip(1).take_while(|c| !matches!(c, '"' | '»' | '”')).collect();
        let words: Vec<&str> = q.split_whitespace().take(2).collect();
        if !words.is_empty() {
            return format!("Тест: {}", words.join(" ")).chars().take(24).collect();
        }
    }
    String::new()
}

/// Вид темы по названию: «Тестирование по разделу 2», «Итоговый тест», «Quiz 1» — тест.
pub fn auto_kind(code: &str, title: &str) -> &'static str {
    let t = format!("{} {}", code, title).to_lowercase().replace('ё', "е");
    if is_exam_text(&t) {
        "exam"
    } else if t.contains("тест") || t.contains("test") || t.contains("quiz") || t.contains("опрос") || t.contains("зачёт по тест") {
        "test"
    } else {
        "work"
    }
}

/// Итоговая аттестация: итоговый тест, зачёт, экзамен, контроль за семестр.
pub fn is_exam_text(low: &str) -> bool {
    let low = low.to_lowercase().replace('ё', "е");
    low.contains("экзамен") || low.contains("итоговый тест") || low.contains("итоговое тест") || low.contains("итоговая аттестац") || low.contains("промежуточная аттестац") || low.contains("контроль за семестр") || low.contains("итоговый контроль") || (low.contains("зачет") && !low.contains("зачет по тест"))
}

/// Отметка посещаемости: «+» был, «+-» опоздал или ушёл раньше, «н» не был, «у» — уважительная.
pub fn att_norm(m: &str) -> String {
    let m = m.trim().to_lowercase();
    match m.as_str() {
        "+" | "п" | "1" | "да" | "был" | "✓" | "v" => "+".into(),
        "+-" | "±" | "+/-" | "оп" | "о" | "-+" => "+-".into(),
        "н" | "-" | "0" | "нб" | "н/б" | "нет" => "н".into(),
        "у" | "ув" | "б" => "у".into(),
        _ => String::new(),
    }
}

/// Занятие группы: дата «2026-10-23» и пометка («Д» — дистанционно).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lesson {
    pub subject: String,
    pub date: String,
    pub note: String,
    /// отработка: отсутствие на ней — не пропуск, а приход закрывает пропуск основного занятия
    pub makeup: bool,
    /// отработка за это занятие (дата), если пусто — за самый ранний незакрытый пропуск
    pub for_date: String,
    /// отработка не засчитывается за пару: приход только отмечается, пропуски остаются
    pub no_credit: bool,
}

impl Lesson {
    pub fn from_json(l: &Json) -> Lesson {
        Lesson { subject: l.get("subject").str_or(""), date: l.get("date").str_or(""), note: l.get("note").str_or(""), makeup: l.get("makeup").bool_or(false), for_date: l.get("for").str_or(""), no_credit: l.get("no_credit").bool_or(false) }
    }
    pub fn to_json(&self) -> Json {
        let mut j = Json::obj().with("date", self.date.as_str()).with("note", self.note.as_str());
        if !self.subject.is_empty() { j.set("subject", self.subject.as_str()); }
        if self.makeup {
            j.set("makeup", true);
            if !self.for_date.is_empty() {
                j.set("for", self.for_date.as_str());
            }
            if self.no_credit {
                j.set("no_credit", true);
            }
        }
        j
    }
}

/// Отметка с выбранным пропуском для отработки: «+>2026-10-12» → («+», «2026-10-12»).
pub fn split_mark(m: &str) -> (&str, &str) {
    match m.split_once('>') {
        Some((a, b)) => (a, b),
        None => (m, ""),
    }
}

/// Слова в отзыве, по которым оценка помечается «упоминается ИИ».
pub fn mentions_ai(text: &str) -> bool {
    let low = format!(" {} ", text.to_lowercase().replace('ё', "е"));
    let words = [" ии ", " ии,", " ии.", "(ии", " ии)", " ии!", "нейросет", "нейронн", "chatgpt", "chat gpt", "gpt", "искусственн", "сгенерир", "генерац", "deepseek", "gigachat", "гигачат", "yandexgpt", "алиса", " ai ", "claude", "gemini", "copilot", "чат-бот", "чатбот", "чат бот"];
    words.iter().any(|w| low.contains(w)) && !denies(&low, &["сгенерир", "chatgpt", "сделано нейросет", "сделана нейросет", "написано нейросет", "написана нейросет"])
}

/// В отзыве сказано, что нарушения НЕТ («ИИ не обнаружено», «без нейросетей», «совпадений нет»), и нет явного «да» (`strong`).
fn denies(low: &str, strong: &[&str]) -> bool {
    let low: String = low.split_whitespace().collect::<Vec<_>>().join(" ");
    let no = ["не обнаруж", "не выявл", "не найден", "не замечен", "не подтверд", "нет признаков", "нет следов", "признаков нет", "следов нет", "без ии", "без нейросет", "без использования", "не списан", "не списыв", "без списыван", "совпадений нет", "нет совпадений", "не плагиат", "плагиата нет", "оригинальн"];
    let padded = format!(" {} ", low.replace([',', '.', '!', ';', ':'], " "));
    let sign_no = (padded.contains("признак") || padded.contains(" следов")) && padded.contains(" нет ");
    (sign_no || no.iter().any(|w| low.contains(w))) && !strong.iter().any(|w| low.contains(w))
}

/// Отзыв говорит, что в работе не указан вариант: «Вариант?», «Какой вариант?», «вариант не указан».
pub fn mentions_no_variant(text: &str) -> bool {
    let low = text.to_lowercase().replace('ё', "е");
    let compact: String = low.split_whitespace().collect::<Vec<_>>().join(" ");
    ["вариант?", "вариант ?", "какой вариант", "вариант не указан", "не указан вариант", "не указали вариант", "не указал вариант", "не указала вариант", "нет варианта", "без варианта", "номер варианта?", "укажите вариант", "вариант не подписан"]
        .iter()
        .any(|w| compact.contains(w))
}

/// Отзыв говорит о списывании: «списано», «чужая работа», «работа как у …», «плагиат».
pub fn mentions_copy(text: &str) -> bool {
    let low = format!(" {} ", text.to_lowercase().replace('ё', "е"));
    let low: String = low.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = format!(" {} ", low);
    [
        "списан", "списал", "списыва", "списала", "чужая работа", "чужую работу", "чужой работ", "не своя работа", "не свою работу", "не ваша работа", "не твоя работа",
        "плагиат", "антиплагиат", "одинаковые работы", "одинаковая работа", "такая же работа", "та же работа", "копия работы", "копия чужой", "скопирован", "скопировал",
        "копипаст", "работа другого", "работа другой", "работу другого", "работу другой", "совпадает с работой", "совпадение с работой", "сдал чужую", "сдала чужую",
    ]
    .iter()
    .any(|w| low.contains(w))
        && !denies(&low, &["списал", "списала", "скопировал", "чужая работа", "чужую работу", "сдал чужую", "сдала чужую", "копия работы"])
}

/// Пометки оценки по отзыву: «ai_text» (упоминается ИИ), «copy_text» (говорится о списывании),
/// «no_variant» (не указан вариант), через запятую.
pub fn comment_flags(text: &str) -> String {
    let mut f: Vec<&str> = Vec::new();
    if mentions_ai(text) {
        f.push("ai_text");
    }
    if mentions_copy(text) {
        f.push("copy_text");
    }
    if mentions_no_variant(text) {
        f.push("no_variant");
    }
    f.join(",")
}

/// «2026-09-20T23:59» / «2026-09-20» → секунды (как будто UTC, без часового пояса).
pub fn parse_local(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 10 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let (hh, mm) = if s.len() >= 16 { (s.get(11..13)?.parse().ok()?, s.get(14..16)?.parse().ok()?) } else { (23i64, 59i64) };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // дни от 1970-01-01 (алгоритм Хиннанта)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60)
}

/// Заменить имя темы в формуле: «ПР1» целым словом и «[ПР1]».
pub fn rename_in_formula(expr: &str, from: &str, to: &str) -> String {
    let new = if to.chars().all(|c| c.is_alphanumeric() || c == '_') { to.to_string() } else { format!("[{}]", to) };
    let mut out = expr.replace(&format!("[{}]", from), &format!("[{}]", to));
    if from.chars().all(|c| c.is_alphanumeric() || c == '_') {
        let ch: Vec<char> = out.chars().collect();
        let f: Vec<char> = from.chars().collect();
        let mut res = String::new();
        let mut i = 0;
        let mut in_br = false;
        while i < ch.len() {
            if ch[i] == '[' {
                in_br = true;
            } else if ch[i] == ']' {
                in_br = false;
            }
            let word_start = i == 0 || !(ch[i - 1].is_alphanumeric() || ch[i - 1] == '_');
            if !in_br && word_start && ch[i..].starts_with(&f) && ch.get(i + f.len()).map(|c| !(c.is_alphanumeric() || *c == '_')).unwrap_or(true) {
                res.push_str(&new);
                i += f.len();
                continue;
            }
            res.push(ch[i]);
            i += 1;
        }
        out = res;
    }
    out
}

fn split_aliases(v: &str) -> Vec<String> {
    v.split([';', '\n']).map(|x| x.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|x| !x.is_empty()).collect()
}

/// ФИО для сравнения: нижний регистр, «ё» → «е», одиночные пробелы.
pub fn norm_person(s: &str) -> String {
    s.to_lowercase().replace('ё', "е").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Семестр по дате «2026-10-05»: сентябрь–январь — 1-й, февраль–август — 2-й семестр учебного года.
pub fn semester_of_date(ymd: &str) -> String {
    let (Some(y), Some(m)) = (ymd.get(0..4).and_then(|x| x.parse::<i64>().ok()), ymd.get(5..7).and_then(|x| x.parse::<i64>().ok())) else { return String::new() };
    match m {
        9..=12 => format!("1 семестр {}/{}", y, (y + 1) % 100),
        1 => format!("1 семестр {}/{}", y - 1, y % 100),
        _ => format!("2 семестр {}/{}", y - 1, y % 100),
    }
}

impl Entry {
    pub(super) fn to_json(&self) -> Json {
        let mut row = Json::obj()
            .with("group", self.group.as_str())
            .with("student", self.student.as_str())
            .with("code", self.code.as_str())
            .with("grade", self.grade)
            .with("violation", self.violation.as_str())
            .with("date", self.date)
            .with("file", self.file.as_str())
            .with("variant", self.variant.as_str())
            .with("comment", self.comment.as_str())
            .with("style", Json::Arr(self.style.iter().map(|v| Json::Num((v * 1000.0).round() / 1000.0)).collect()))
            .with("flag", self.flag.as_str())
            .with("learning", self.learning.clone());
        if let Some(origin) = &self.origin {
            row.set("origin", origin.to_json());
        }
        row
    }
    fn from_json(j: &Json) -> Entry {
        Entry {
            group: j.get("group").str_or(""),
            student: j.get("student").str_or(""),
            origin: super::submission::Origin::read(j.get("origin")),
            code: j.get("code").str_or(""),
            grade: j.get("grade").as_f64(),
            violation: j.get("violation").str_or(""),
            date: j.get("date").i64_or(0) as u64,
            file: j.get("file").str_or(""),
            variant: j.get("variant").str_or(""),
            comment: j.get("comment").str_or(""),
            style: j.get("style").as_arr().iter().filter_map(|v| v.as_f64()).collect(),
            flag: j.get("flag").str_or(""),
            learning: j.get("learning").clone(),
        }
    }
}

/// Учебная группа: название (как папка с её работами) и направление обучения.
#[derive(Clone, Debug, Default)]
pub struct GroupInfo {
    pub name: String,
    /// СПО-9, СПО-11, Специалитет, Бакалавриат, Магистратура или своё
    pub program: String,
    pub note: String,
}

#[derive(Clone, Debug, Default)]
pub struct Journal {
    /// Долги на момент аттестации и подтверждённое преподавателем списывание.
    pub attestation_history: BTreeMap<String, Vec<Json>>,
    /// Правила только для столбцов БЕЗ предмета, по группе (не запись в справочнике).
    pub unassigned_rules: BTreeMap<String, Json>,
    pub(super) preview_only: bool,
    /// Ошибка открытия запрещает запись. После ошибки записи изменения остаются в памяти.
    pub read_error: Option<String>,
    pub save_error: Option<String>,
    pub path: PathBuf,
    pub(super) legacy_digest: Option<[u8;32]>,
    pub(super) lossy_source: bool,
    pub(super) storage_revision: Option<super::journal_store::Revision>,
    pub(super) source_projection: Option<std::sync::Arc<(Json, Json)>>,
    pub groups: Vec<GroupInfo>,
    /// группа → список студентов (порядок = номер варианта, если так принято)
    pub rosters: BTreeMap<String, Vec<String>>,
    /// Явные назначения, независимо от фильтра и уже имеющихся тем.
    pub assigned_subjects: BTreeMap<String, Vec<String>>,
    pub entries: Vec<Entry>,
    /// Старые идентификаторы → актуальное ФИО при переименовании или объединении профилей.
    pub profile_names: BTreeMap<String, BTreeMap<String, String>>,
    pub variant_is_number: bool,
    /// группа → ФИО → вариант, назначенный преподавателем (по списку, вручную, случайно)
    pub assigned: BTreeMap<String, BTreeMap<String, String>>,
    /// группа → ФИО → номер пары (подгруппы): у напарников одинаковый номер
    pub teams: BTreeMap<String, BTreeMap<String, String>>,
    /// группа → ФИО → почта из Moodle (для выгрузки оценок обратно в Moodle)
    pub emails: BTreeMap<String, BTreeMap<String, String>>,
    /// группа → ФИО → другие ФИО студента через «;» (прежняя фамилия, латиница, как в Moodle):
    /// по ним студент находится при загрузке оценок, посещаемости и работ
    pub aliases: BTreeMap<String, BTreeMap<String, String>>,
    /// группа → код → тема (вид, предмет, семестр, даты) — это же календарь заданий
    pub topics: BTreeMap<String, BTreeMap<String, Topic>>,
    /// группа → свои средние: (название, коды тем)
    pub averages: BTreeMap<String, Vec<(String, Vec<String>)>>,
    /// группа → расчётные столбцы (формулы), по порядку
    pub calcs: BTreeMap<String, Vec<Calc>>,
    /// группа → занятия по датам (посещаемость)
    pub lessons: BTreeMap<String, Vec<Lesson>>,
    /// группа → ФИО → дата → отметка («+», «+-», «н», «у»)
    pub attend: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
    /// календарь семестров: название, начало, конец (включительно), для каких групп (пусто — для всех)
    pub sem_periods: Vec<SemPeriod>,
}

/// Семестр по календарю преподавателя: «1 семестр 2026/27» с 01.09.2026 по 31.01.2027.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SemPeriod {
    pub name: String,
    pub start: String,
    pub end: String,
    pub groups: Vec<String>,
}

impl SemPeriod {
    pub fn from_json(j: &Json) -> SemPeriod {
        SemPeriod { name: j.get("name").str_or("").trim().to_string(), start: j.get("start").str_or(""), end: j.get("end").str_or(""), groups: j.get("groups").str_list().into_iter().filter(|g| !g.trim().is_empty()).collect() }
    }
    pub fn to_json(&self) -> Json {
        Json::obj().with("name", self.name.as_str()).with("start", self.start.as_str()).with("end", self.end.as_str()).with("groups", self.groups.clone())
    }
    fn has(&self, ymd: &str) -> bool {
        self.start.len() == 10 && self.end.len() == 10 && ymd >= self.start.as_str() && ymd <= self.end.as_str()
    }
}

/// Расчётный столбец: название, формула (`calc.rs`), точность (-1 — оценкой 2–5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calc {
    pub name: String,
    pub expr: String,
    pub digits: i64,
    /// подсветка как у оценок (цвет по значению 2–5)
    pub as_grade: bool,
}

impl Calc {
    pub fn from_json(j: &Json) -> Calc {
        Calc { name: j.get("name").str_or("").trim().to_string(), expr: j.get("expr").str_or("").trim().to_string(), digits: j.get("digits").i64_or(2).clamp(-1, 4), as_grade: j.get("as_grade").bool_or(false) }
    }
    pub fn to_json(&self) -> Json {
        Json::obj().with("name", self.name.as_str()).with("expr", self.expr.as_str()).with("digits", self.digits).with("as_grade", self.as_grade)
    }
}

impl Journal {
    /// Семестр даты для группы: сначала календарь этой группы, потом общий,
    /// иначе — по месяцу (сентябрь–январь — 1-й, февраль–август — 2-й).
    pub fn semester_for(&self, group: &str, ymd: &str) -> String {
        if ymd.len() < 10 {
            return String::new();
        }
        let d = &ymd[..10];
        self.sem_periods
            .iter()
            .find(|p| p.groups.iter().any(|g| g == group) && p.has(d))
            .or_else(|| self.sem_periods.iter().find(|p| p.groups.is_empty() && p.has(d)))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| semester_of_date(d))
    }

    /// Порядок семестров: по началу из календаря, остальные — по названию
    /// («1 семестр 2026/27» → учебный год и номер).
    pub fn semester_order(&self, name: &str) -> String {
        if let Some(p) = self.sem_periods.iter().filter(|p| p.name == name).map(|p| p.start.clone()).min() {
            return p;
        }
        let digits: Vec<i64> = name.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
        let year = digits.iter().find(|x| **x > 1900).copied().unwrap_or(0);
        let n = digits.iter().find(|x| **x < 100).copied().unwrap_or(0);
        format!("{:04}-{:02}~{}", year, n, name)
    }

    pub fn load(dir: &Path) -> Journal {
        Self::try_load(dir).unwrap_or_else(|error| Journal {
            read_error: Some(error), path: dir.join("journal.json"), ..Default::default()
        })
    }

    pub fn parse_document(text: &str) -> Result<Json, String> {
        let doc = json::parse(text)?;
        Self::validate_document(&doc)?;
        Ok(doc)
    }

    pub(super) fn validate_document(doc: &Json) -> Result<(), String> {
        if !matches!(doc.get("entries"), Json::Arr(rows) if rows.iter().all(|row| matches!(row, Json::Obj(_)))) {
            return Err("нет корректного списка оценок".into());
        }
        for (key, value) in doc.as_obj() {
            let valid = match key.as_str() {
                "attestation_history" => matches!(value, Json::Obj(groups) if groups.iter().all(|(_, records)|
                    matches!(records, Json::Arr(rows) if rows.iter().all(|r|
                        r.get("subject").as_str().is_some() && ["student", "semester"].iter().all(|k| r.get(k).as_str().is_some_and(|s| !s.is_empty())))))),
                "unassigned_rules" => matches!(value, Json::Obj(groups) if groups.iter().all(|(g,r)| !g.trim().is_empty() && super::attestation::validate(r).is_ok())),
                "assigned_subjects" => matches!(value, Json::Obj(groups) if groups.iter().all(|(g, list)|
                    !g.trim().is_empty() && matches!(list, Json::Arr(items) if items.iter().all(|item|
                        item.as_str().is_some_and(|s| !s.trim().is_empty()))))),
                "groups" | "semester_periods" => matches!(value, Json::Arr(_)),
                "rosters" | "topics" | "lessons" | "attendance" | "averages" | "calcs" |
                "assigned" | "teams" | "emails" | "aliases" | "profile_names" => matches!(value, Json::Obj(_)),
                _ => true,
            };
            if !valid {
                return Err(format!("повреждён раздел «{}»", key));
            }
        }
        Ok(())
    }

    pub fn try_load(dir: &Path) -> Result<Journal, String> {
        let path = dir.join("journal.json");
        let mut j = Journal { path: path.clone(), variant_is_number: true, ..Default::default() };
        let (doc,rev,exact,hash) = match super::journal_store::load(&path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(j),
            Err(e) => return Err(format!("Не удалось открыть журнал: {}", e)),
        };
        j.storage_revision = rev;
        j.lossy_source = !exact;
        j.legacy_digest = hash;
        for (g, list) in doc.get("rosters").as_obj() {
            j.rosters.insert(g.clone(), list.str_list());
        }
        for (g, list) in doc.get("assigned_subjects").as_obj() {
            j.assigned_subjects.insert(g.clone(), list.str_list());
        }
        j.unassigned_rules = doc.get("unassigned_rules").as_obj().iter().cloned().collect();
        for (g, rows) in doc.get("attestation_history").as_obj() {
            j.attestation_history.insert(g.clone(), rows.as_arr().to_vec());
        }
        j.entries = doc.get("entries").as_arr().iter().map(Entry::from_json).collect();
        j.variant_is_number = doc.get("variant_is_number").bool_or(true);
        for (key, target) in [("assigned", &mut j.assigned), ("teams", &mut j.teams), ("emails", &mut j.emails), ("aliases", &mut j.aliases), ("profile_names", &mut j.profile_names)] {
            for (g, m) in doc.get(key).as_obj() {
                let map: BTreeMap<String, String> = m.as_obj().iter().map(|(k, v)| (k.clone(), v.str_or(""))).filter(|(_, v)| !v.is_empty()).collect();
                if !map.is_empty() {
                    target.insert(g.clone(), map);
                }
            }
        }
        for (g, m) in doc.get("topics").as_obj() {
            let map: BTreeMap<String, Topic> = m.as_obj().iter().map(|(k, v)| (k.clone(), Topic::from_json(v))).collect();
            if !map.is_empty() {
                j.topics.insert(g.clone(), map);
            }
        }
        for (g, list) in doc.get("averages").as_obj() {
            let v: Vec<(String, Vec<String>)> = list.as_arr().iter().map(|a| (a.get("name").str_or(""), a.get("codes").str_list())).filter(|(n, c)| !n.is_empty() && !c.is_empty()).collect();
            if !v.is_empty() {
                j.averages.insert(g.clone(), v);
            }
        }
        for (g, list) in doc.get("calcs").as_obj() {
            let v: Vec<Calc> = list.as_arr().iter().map(Calc::from_json).filter(|c| !c.name.is_empty() && !c.expr.is_empty()).collect();
            if !v.is_empty() {
                j.calcs.insert(g.clone(), v);
            }
        }
        j.sem_periods = doc.get("semester_periods").as_arr().iter().map(SemPeriod::from_json).filter(|x| !x.name.is_empty() && x.start.len() == 10 && x.end.len() == 10).collect();
        for (g, list) in doc.get("lessons").as_obj() {
            let mut v: Vec<Lesson> = list.as_arr().iter().map(Lesson::from_json).filter(|l| l.date.len() == 10).collect();
            v.sort_by(|a, b| a.date.cmp(&b.date));
            if !v.is_empty() {
                j.lessons.insert(g.clone(), v);
            }
        }
        for (g, m) in doc.get("attendance").as_obj() {
            let mut gm: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
            for (st, d) in m.as_obj() {
                let dm: BTreeMap<String, String> = d.as_obj().iter().map(|(k, v)| (k.clone(), v.str_or(""))).filter(|(_, v)| !v.is_empty()).collect();
                if !dm.is_empty() {
                    gm.insert(st.clone(), dm);
                }
            }
            if !gm.is_empty() {
                j.attend.insert(g.clone(), gm);
            }
        }
        j.groups = doc
            .get("groups")
            .as_arr()
            .iter()
            .map(|g| GroupInfo { name: g.get("name").str_or(""), program: g.get("program").str_or(""), note: g.get("note").str_or("") })
            .filter(|g| !g.name.is_empty())
            .collect();
        let model = j.model_document();
        if model != doc { j.source_projection = Some(std::sync::Arc::new((doc,model))); }
        Ok(j)
    }

    pub fn ensure_readable(&self) -> Result<(), String> {
        if let Some(error) = &self.read_error {
            return Err(error.clone());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn document(&self) -> Json {
        self.checked_document().expect("test fixture preserves all journal fields")
    }
    pub(super) fn checked_document(&self) -> Result<Json,String> {
        if self.lossy_source {return Err("Исходный JSON не сохраняется без потерь; файл не изменён.".into())}
        let current = self.model_document();
        match &self.source_projection {Some(p)=>super::journal_store::overlay(&p.0,&p.1,&current,""),None=>Ok(current)}
    }

    fn model_document(&self) -> Json {
        let mut ro = Json::obj();
        for (g, l) in &self.rosters {
            ro.set(g, l.clone());
        }
        let to_json = |src: &BTreeMap<String, BTreeMap<String, String>>| {
            let mut out = Json::obj();
            for (g, m) in src {
                let mut o = Json::obj();
                for (k, v) in m {
                    o.set(k, v.as_str());
                }
                out.set(g, o);
            }
            out
        };
        let mut topics = Json::obj();
        for (g, m) in &self.topics {
            let mut o = Json::obj();
            for (k, t) in m {
                if !t.is_empty() {
                    o.set(k, t.to_json());
                }
            }
            topics.set(g, o);
        }
        let mut avgs = Json::obj();
        for (g, list) in &self.averages {
            avgs.set(g, Json::Arr(list.iter().map(|(n, c)| Json::obj().with("name", n.as_str()).with("codes", c.clone())).collect()));
        }
        let mut calcs = Json::obj();
        for (g, list) in &self.calcs {
            calcs.set(g, Json::Arr(list.iter().map(|c| c.to_json()).collect()));
        }
        let mut lessons = Json::obj();
        for (g, list) in &self.lessons {
            if !list.is_empty() {
                lessons.set(g, Json::Arr(list.iter().map(|l| l.to_json()).collect()));
            }
        }
        let mut attendance = Json::obj();
        for (g, m) in &self.attend {
            let mut o = Json::obj();
            for (st, d) in m {
                let mut x = Json::obj();
                for (k, v) in d {
                    x.set(k, v.as_str());
                }
                o.set(st, x);
            }
            attendance.set(g, o);
        }
        let mut doc = Json::obj()
            .with("version", 2)
            .with("lessons", lessons)
            .with("attendance", attendance)
            .with("topics", topics)
            .with("averages", avgs)
            .with("calcs", calcs)
            .with("semester_periods", Json::Arr(self.sem_periods.iter().map(|x| x.to_json()).collect()))
            .with("assigned", to_json(&self.assigned))
            .with("teams", to_json(&self.teams))
            .with("emails", to_json(&self.emails))
            .with("aliases", to_json(&self.aliases))
            .with("profile_names", to_json(&self.profile_names))
            .with("variant_is_number", self.variant_is_number)
            .with("rosters", ro)
            .with(
                "groups",
                Json::Arr(self.groups.iter().map(|g| Json::obj().with("name", g.name.as_str()).with("program", g.program.as_str()).with("note", g.note.as_str())).collect()),
            )
            .with("entries", Json::Arr(self.entries.iter().map(|e| e.to_json()).collect()));
        if !self.assigned_subjects.is_empty() {
            let subjects = self.assigned_subjects.iter().map(|(g, names)| (g.clone(), Json::from(names.clone()))).collect();
            doc.set("assigned_subjects", Json::Obj(subjects));
        }
        if !self.unassigned_rules.is_empty() { doc.set("unassigned_rules", Json::Obj(self.unassigned_rules.iter().map(|(g,r)|(g.clone(),r.clone())).collect())); }
        let history: Vec<_> = self.attestation_history.iter().filter(|(_, v)| !v.is_empty())
            .map(|(g, rows)| (g.clone(), Json::Arr(rows.clone()))).collect();
        if !history.is_empty() { doc.set("attestation_history", Json::Obj(history)); }
        doc
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.ensure_readable()?;
        if self.preview_only { return Ok(()); }
        if self.lossy_source {
            let e="Исходный JSON содержит повторные ключи или число, которое программа округлила бы. Запись заблокирована, оригинал не изменён.".to_string();
            self.save_error=Some(e.clone());return Err(e)
        }
        let doc = self.checked_document().inspect_err(|e| self.save_error=Some(e.clone()))?;
        #[cfg(feature = "checking-only")]
        let doc = match super::edition::roster_only(&self.path, &doc) {
            Ok(Some(merged)) => merged,
            Ok(None) => { self.save_error = None; return Ok(()); }
            Err(e) => { self.save_error = Some(e.clone()); return Err(e); }
        };
        let result = super::journal_store::save_typed(&self.path,&doc,self.storage_revision,self.legacy_digest)
            .map(|(rev,hash)| {
                self.legacy_digest = hash;
                self.storage_revision = rev;
                // Новая база сопоставления относится только к зафиксированному
                // документу: удалённая строка не воскресает при новом вводе.
                let known = self.model_document();
                self.source_projection = (known != doc).then(||std::sync::Arc::new((doc,known)));
            })
            .map_err(|e| format!("Не удалось сохранить журнал: {}. Изменения остались в памяти. Повторите запись до выхода из программы.", e));
        self.save_error = result.as_ref().err().cloned();
        result
    }

    /// Тема группы (пустая, если не задана).
    pub fn topic(&self, group: &str, code: &str) -> Topic {
        self.topics.get(group).and_then(|m| m.get(code)).cloned().unwrap_or_default()
    }

    pub fn topic_dates(&self, group: &str, code: &str, t: &Topic, tz: i64) -> (String, String) {
        let issued = if t.issued.is_empty() {
            self.entries.iter().filter(|e| e.group == group && e.code == code && e.date > 0)
                .map(|e| e.date).min().map(|date| super::core::ymd(date as i64 + tz)).unwrap_or_default()
        } else {
            t.issued.clone()
        };
        let term = self.topic_term(group, t, &issued);
        (issued, term)
    }

    pub fn topic_term(&self, group: &str, t: &Topic, issued: &str) -> String {
        if !t.semester.is_empty() { return t.semester.clone(); }
        self.semester_for(group, if issued.is_empty() { t.deadline.get(..10).unwrap_or("") } else { issued })
    }

    pub fn topic_keys_named(&self, group: &str, label: &str) -> Vec<String> {
        self.codes_of(group).into_iter().filter(|c| topic_label(c) == label).collect()
    }

    pub fn topic_key_in(&self, group: &str, label: &str, subject: &str, term: &str, except: &str) -> Option<String> {
        let tz = super::report::TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
        self.topic_keys_named(group, label).into_iter().find(|code| {
            let topic = self.topic(group, code);
            code != except && topic.subject == subject && self.topic_dates(group, code, &topic, tz).1 == term
        })
    }

    pub fn fresh_topic_key(&self, group: &str, label: &str, subject: &str, term: &str) -> String {
        use std::hash::{Hash, Hasher};
        let occupied = self.codes_of(group);
        if !occupied.iter().any(|c| topic_label(c) == label) { return label.to_owned(); }
        for salt in 0u64.. {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (label, subject, term, salt).hash(&mut h);
            let key = format!("{TOPIC_KEY_PREFIX}{:016x}:{label}", h.finish());
            if !occupied.contains(&key) { return key; }
        }
        unreachable!()
    }

    /// В Moodle отдаём исходные баллы тестов, но не отправляем возврат как оценку.
    pub fn moodle_grade(&self, e: &Entry) -> Option<f64> {
        e.grade.filter(|&v| v != 0.0 || !returned_work(&self.kind_of(&e.group, &e.code), e.grade))
    }

    pub fn graded_count(&self, group: &str, code: &str, kind: &str) -> usize {
        self.entries.iter().filter(|e| e.group == group && e.code == code
            && e.grade.is_some() && !returned_work(kind, e.grade)).count()
    }

    /// Вид темы: work | test | exam | custom.
    pub fn kind_of(&self, group: &str, code: &str) -> String {
        let t = self.topic(group, code);
        if !t.kind.is_empty() {
            return t.kind;
        }
        auto_kind(topic_label(code), &t.title).to_string()
    }

    pub fn set_topic(&mut self, group: &str, code: &str, t: Topic) {
        let m = self.topics.entry(group.to_string()).or_default();
        if t.is_empty() {
            m.remove(code);
        } else {
            m.insert(code.to_string(), t);
        }
    }

    /// Дополнить тему, не затирая заданное вручную (импорт, запись проверки).
    pub fn touch_topic(&mut self, group: &str, code: &str, kind: &str, title: &str, subject: &str) {
        let mut t = self.topic(group, code);
        let before = t.clone();
        if t.kind.is_empty() && !kind.is_empty() && kind != auto_kind(topic_label(code), title) {
            t.kind = kind.to_string();
        }
        if t.title.is_empty() && !title.is_empty() && title != topic_label(code) {
            t.title = title.to_string();
        }
        if t.subject.is_empty() && !subject.is_empty() {
            t.subject = subject.to_string();
        }
        if t != before {
            self.set_topic(group, code, t);
        }
    }

    /// Тема пришла из Moodle: запомнить заголовок и шкалу элемента (для выгрузки обратно)
    /// и придумать короткое имя, если шифр длинный.
    pub fn note_moodle(&mut self, group: &str, code: &str, header: &str, scale: f64) {
        let mut t = self.topic(group, code);
        let before = t.clone();
        if !header.is_empty() {
            t.moodle = header.to_string();
        }
        if scale > 0.0 && (scale - 5.0).abs() > 1e-9 {
            t.mscale = super::core::fmt_grade(scale).replace(',', ".");
        }
        if t.short.is_empty() {
            t.short = auto_short(topic_label(code), &t.title);
        }
        if t != before {
            self.set_topic(group, code, t);
        }
    }

    /// Все коды тем группы: из оценок и из календаря.
    pub fn codes_of(&self, group: &str) -> Vec<String> {
        let mut c: Vec<String> = self.entries.iter().filter(|e| e.group == group).map(|e| e.code.clone()).collect();
        if let Some(m) = self.topics.get(group) {
            c.extend(m.keys().cloned());
        }
        c.sort();
        c.dedup();
        c
    }

    /// Удалить тему группы целиком: оценки, тему календаря, упоминания в своих средних.
    pub fn delete_topic(&mut self, group: &str, code: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| !(e.group == group && e.code == code));
        if let Some(m) = self.topics.get_mut(group) {
            m.remove(code);
        }
        if let Some(list) = self.averages.get_mut(group) {
            for (_, c) in list.iter_mut() {
                c.retain(|x| x != code);
            }
            list.retain(|(_, c)| !c.is_empty());
        }
        before - self.entries.len()
    }

    /// Скопировать или перенести тему в другую группу. Перенос забирает и оценки
    /// (у кого в группе-получателе по теме уже есть оценка — она остаётся).
    /// Возвращает, сколько оценок перенесено.
    pub fn copy_topic(&mut self, from: &str, code: &str, to: &str, move_it: bool) -> usize {
        if from == to {
            return 0;
        }
        self.ensure_group(to);
        let src = self.topic(from, code);
        let tz = super::report::TZ_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
        let term = self.topic_dates(from, code, &src, tz).1;
        let target = self.topic_key_in(to, topic_label(code), &src.subject, &term, "")
            .unwrap_or_else(|| self.fresh_topic_key(to, topic_label(code), &src.subject, &term));
        let mut dst = self.topic(to, &target);
        // у получателя заполняем всё, что задано у источника; заголовок Moodle — свой у каждой группы
        let fill = |d: &mut String, s: &String| {
            if !s.is_empty() {
                *d = s.clone();
            }
        };
        fill(&mut dst.kind, &src.kind);
        fill(&mut dst.title, &src.title);
        fill(&mut dst.subject, &src.subject);
        fill(&mut dst.semester, &src.semester);
        fill(&mut dst.issued, &src.issued);
        fill(&mut dst.deadline, &src.deadline);
        fill(&mut dst.note, &src.note);
        fill(&mut dst.unit, &src.unit);
        fill(&mut dst.short, &src.short);
        dst.no_two = dst.no_two || src.no_two;
        dst.no_debt = dst.no_debt || src.no_debt;
        if move_it {
            fill(&mut dst.moodle, &src.moodle);
            fill(&mut dst.mscale, &src.mscale);
        }
        if dst.is_empty() {
            dst.kind = auto_kind(topic_label(code), &dst.title).to_string();
        }
        if dst.semester.is_empty() { dst.semester = term; }
        self.set_topic(to, &target, dst);
        if !move_it {
            return 0;
        }
        let taken: Vec<String> = self.entries.iter().filter(|e| e.group == to && e.code == target).map(|e| e.student.clone()).collect();
        let mut n = 0;
        for e in self.entries.iter_mut() {
            if e.group == from && e.code == code && !taken.contains(&e.student) {
                e.group = to.to_string();
                e.code = target.clone();
                n += 1;
            }
        }
        // студентов с перенесёнными оценками — в список получателя, если список ведётся
        let moved: Vec<String> = self.entries.iter().filter(|e| e.group == to && e.code == target).map(|e| e.student.clone()).collect();
        if let Some(r) = self.rosters.get_mut(to) {
            if !r.is_empty() {
                for s in moved {
                    if !r.contains(&s) {
                        r.push(s);
                    }
                }
            }
        }
        self.delete_topic(from, code);
        n
    }

    /// Переименовать тему группы (код столбца). Если такая уже есть — оценки объединяются.
    pub fn rename_topic(&mut self, group: &str, from: &str, to: &str) {
        if from == to || to.trim().is_empty() {
            return;
        }
        let taken: Vec<String> = self.entries.iter().filter(|e| e.group == group && e.code == to).map(|e| e.student.clone()).collect();
        self.entries.retain(|e| !(e.group == group && e.code == from && taken.contains(&e.student)));
        for e in self.entries.iter_mut() {
            if e.group == group && e.code == from {
                e.code = to.to_string();
            }
        }
        if let Some(m) = self.topics.get_mut(group) {
            if let Some(t) = m.remove(from) {
                m.entry(to.to_string()).or_insert(t);
            }
        }
        // формулы расчётных столбцов: «ПР1» → новое имя («[Тест 1]» — в скобках)
        if let Some(list) = self.calcs.get_mut(group) {
            for c in list.iter_mut() {
                c.expr = rename_in_formula(&c.expr, from, to);
            }
        }
        if let Some(list) = self.averages.get_mut(group) {
            for (_, c) in list.iter_mut() {
                for x in c.iter_mut() {
                    if x == from {
                        *x = to.to_string();
                    }
                }
                // После объединения одинаковые коды не обязательно соседние.
                let mut seen = std::collections::BTreeSet::new();
                c.retain(|code| seen.insert(code.clone()));
            }
        }
    }

    /// «2» всем студентам списка, у кого нет оценки по теме (или по всем работам и тестам группы).
    pub fn fill_missing(&mut self, group: &str, codes: &[String], grade: f64, now: u64) -> usize {
        let roster = self.rosters.get(group).cloned().unwrap_or_default();
        let mut students = roster.clone();
        for e in self.entries.iter().filter(|e| e.group == group) {
            if !students.contains(&e.student) {
                students.push(e.student.clone());
            }
        }
        let mut n = 0;
        for c in codes {
            // Пропуск защищённой темы не превращается в выставленную оценку даже по старому списку кодов.
            let topic = self.topic(group, c);
            if topic.kind == "custom" || topic.no_two || topic.no_debt {
                continue;
            }
            for s in &students {
                if self.entries.iter().any(|e| e.group == group && &e.student == s && &e.code == c && (e.grade.is_some() || e.stale_grade())) {
                    continue;
                }
                self.upsert(Entry { group: group.into(), student: s.clone(), code: c.clone(), grade: Some(grade), date: now, file: "не сдано".into(), comment: "работа не сдана".into(), ..Default::default() });
                n += 1;
            }
        }
        n
    }

    /// Группа уже где-то есть: в реестре, со списком студентов или с оценками.
    pub fn has_group(&self, name: &str) -> bool {
        self.groups.iter().any(|g| g.name == name) || self.rosters.contains_key(name)
            || self.assigned_subjects.contains_key(name) || self.entries.iter().any(|e| e.group == name)
    }

    /// Группа есть в реестре (её видно в «Группы и направления» на всех шагах).
    pub fn ensure_group(&mut self, name: &str) {
        let name = name.trim();
        if !name.is_empty() && !self.groups.iter().any(|g| g.name == name) {
            self.groups.push(GroupInfo { name: name.to_string(), ..Default::default() });
        }
    }

    /// Удалить группу: реестр, список, варианты, пары, почту, темы и (по желанию) оценки.
    pub fn delete_group(&mut self, name: &str, with_entries: bool) {
        self.groups.retain(|g| g.name != name);
        self.rosters.remove(name);
        self.assigned.remove(name);
        self.teams.remove(name);
        if with_entries {
            self.unassigned_rules.remove(name);
            self.assigned_subjects.remove(name);
            self.attestation_history.remove(name);
            self.profile_names.remove(name);
            self.aliases.remove(name);
            self.emails.remove(name);
            self.topics.remove(name);
            self.averages.remove(name);
            self.calcs.remove(name);
            self.lessons.remove(name);
            self.attend.remove(name);
            self.entries.retain(|e| e.group != name);
        }
    }

    /// Номер пары студента в группе (если пары заданы).
    /// Другие ФИО студента.
    pub fn aliases_of(&self, group: &str, student: &str) -> Vec<String> {
        self.aliases.get(group).and_then(|m| m.get(student)).map(|v| split_aliases(v)).unwrap_or_default()
    }

    pub fn set_aliases(&mut self, group: &str, student: &str, list: &[String]) {
        let clean: Vec<String> = list.iter().map(|a| a.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|a| !a.is_empty() && norm_person(a) != norm_person(student)).collect();
        let m = self.aliases.entry(group.to_string()).or_default();
        if clean.is_empty() {
            m.remove(student);
        } else {
            m.insert(student.to_string(), clean.join("; "));
        }
    }

    /// Студент группы по ФИО из файла, Moodle, Excel: совпадение с ФИО из списка или с одним
    /// из его других ФИО (порядок слов, регистр и «ё» не важны; хватает фамилии и имени).
    pub fn find_student(&self, group: &str, name: &str) -> Option<String> {
        let list = self.rosters.get(group)?;
        let n = norm_person(name);
        if n.is_empty() {
            return None;
        }
        let same = |a: &str| super::moodle::same_person(a, name) || norm_person(a) == n;
        if let Some(x) = list.iter().find(|r| same(r)) {
            return Some(x.clone());
        }
        if let Some(x) = list.iter().find(|r| self.aliases_of(group, r).iter().any(|a| same(a))) {
            return Some(x.clone());
        }
        // фамилия и имя (без отчества) — если такой один
        let two: Vec<&str> = n.split(' ').take(2).collect();
        if two.len() == 2 {
            let hit = |a: &str| norm_person(a).split(' ').take(2).collect::<Vec<_>>() == two;
            let hits: Vec<&String> = list.iter().filter(|r| hit(r) || self.aliases_of(group, r).iter().any(|a| hit(a))).collect();
            if hits.len() == 1 {
                return Some(hits[0].clone());
            }
        }
        None
    }

    pub fn team_of(&self, group: &str, student: &str) -> Option<String> {
        self.teams.get(group).and_then(|m| m.get(student)).filter(|t| !t.is_empty()).cloned()
    }

    /// Убрать студента из группы: список, варианты, пары и все его оценки.
    pub fn delete_student(&mut self, group: &str, student: &str) -> usize {
        if let Some(h) = self.attestation_history.get_mut(group) {
            h.retain(|r| r.get("student").as_str() != Some(student));
        }
        if let Some(l) = self.rosters.get_mut(group) {
            l.retain(|n| n != student);
        }
        for m in [&mut self.assigned, &mut self.teams, &mut self.emails, &mut self.aliases] {
            if let Some(x) = m.get_mut(group) {
                x.remove(student);
            }
        }
        if let Some(x) = self.attend.get_mut(group) {
            x.remove(student);
        }
        if let Some(profiles) = self.profile_names.get_mut(group) {
            profiles.retain(|_, name| name != student);
        }
        let before = self.entries.len();
        self.entries.retain(|e| !(e.group == group && e.student == student));
        before - self.entries.len()
    }

    /// Переименовать студента (или объединить с другим): оценки переходят к новому имени.
    pub fn rename_student(&mut self, group: &str, from: &str, to: &str) {
        if from == to || to.trim().is_empty() {
            return;
        }
        for row in self.attestation_history.get_mut(group).into_iter().flatten() {
            if row.get("student").as_str() == Some(from) { row.set("student", to); }
        }
        self.redirect_profile(group, from, to);
        let exists = self.rosters.get(group).map(|l| l.iter().any(|n| n == to)).unwrap_or(false);
        if let Some(l) = self.rosters.get_mut(group) {
            if exists {
                l.retain(|n| n != from);
            } else if let Some(x) = l.iter_mut().find(|n| *n == from) {
                *x = to.to_string();
            }
        }
        for m in [&mut self.assigned, &mut self.teams, &mut self.emails] {
            if let Some(x) = m.get_mut(group) {
                if let Some(v) = x.remove(from) {
                    x.entry(to.to_string()).or_insert(v);
                }
            }
        }
        // прежнее ФИО (сменил фамилию) — в другие ФИО: старые файлы и журналы его найдут
        {
            let x = self.aliases.entry(group.to_string()).or_default();
            let mut list = split_aliases(&x.remove(from).unwrap_or_default());
            list.extend(split_aliases(&x.remove(to).unwrap_or_default()));
            list.push(from.to_string());
            list.retain(|a| a != to);
            let mut seen: Vec<String> = Vec::new();
            for a in list {
                if !seen.iter().any(|s| norm_person(s) == norm_person(&a)) {
                    seen.push(a);
                }
            }
            x.insert(to.to_string(), seen.join("; "));
        }
        if let Some(x) = self.attend.get_mut(group) {
            if let Some(v) = x.remove(from) {
                let to_m = x.entry(to.to_string()).or_default();
                for (d, m) in v {
                    to_m.entry(d).or_insert(m);
                }
            }
        }
        self.merge_student_grades(group, from, to);
    }

    /// Направление группы (если группа зарегистрирована).
    pub fn program_of(&self, group: &str) -> String {
        self.groups.iter().find(|g| g.name == group).map(|g| g.program.clone()).unwrap_or_default()
    }

    /// Переименование группы везде: реестр, список студентов, журнал.
    pub fn rename_group(&mut self, old: &str, new: &str) {
        if old == new || old.is_empty() {
            return;
        }
        if let Some(r) = self.unassigned_rules.remove(old) { self.unassigned_rules.insert(new.into(),r); }
        if let Some(subjects) = self.assigned_subjects.remove(old) {
            self.assigned_subjects.insert(new.to_string(), subjects);
        }
        if let Some(rows) = self.attestation_history.remove(old) {
            self.attestation_history.entry(new.to_string()).or_default().extend(rows);
        }
        for g in self.groups.iter_mut() {
            if g.name == old {
                g.name = new.to_string();
            }
        }
        // Даже ещё не переименованные студенты должны сохранить ID старой группы.
        let names = self.rosters.get(old).into_iter().flatten()
            .chain(self.entries.iter().filter(|e| e.group == old).map(|e| &e.student))
            .map(|name| self.author(old, name)).collect::<Vec<_>>();
        for author in names {
            self.profile_names.entry(old.into()).or_default().insert(author.id, author.name);
        }
        if let Some(r) = self.rosters.remove(old) {
            self.rosters.insert(new.to_string(), r);
        }
        if let Some(a) = self.assigned.remove(old) {
            self.assigned.insert(new.to_string(), a);
        }
        if let Some(a) = self.teams.remove(old) {
            self.teams.insert(new.to_string(), a);
        }
        if let Some(a) = self.emails.remove(old) {
            self.emails.insert(new.to_string(), a);
        }
        if let Some(a) = self.profile_names.remove(old) {
            self.profile_names.insert(new.to_string(), a);
        }
        if let Some(a) = self.aliases.remove(old) {
            self.aliases.insert(new.to_string(), a);
        }
        if let Some(a) = self.topics.remove(old) {
            self.topics.insert(new.to_string(), a);
        }
        if let Some(a) = self.averages.remove(old) {
            self.averages.insert(new.to_string(), a);
        }
        if let Some(a) = self.calcs.remove(old) {
            self.calcs.insert(new.to_string(), a);
        }
        for sp in self.sem_periods.iter_mut() {
            for g in sp.groups.iter_mut() {
                if g == old {
                    *g = new.to_string();
                }
            }
        }
        if let Some(a) = self.lessons.remove(old) {
            self.lessons.insert(new.to_string(), a);
        }
        if let Some(a) = self.attend.remove(old) {
            self.attend.insert(new.to_string(), a);
        }
        for e in self.entries.iter_mut() {
            if e.group == old {
                e.group = new.to_string();
            }
        }
    }

    /// Занятия группы по дате.
    pub fn lessons_of(&self, group: &str) -> Vec<Lesson> {
        self.lessons.get(group).cloned().unwrap_or_default()
    }

    /// Добавить или изменить занятие (`old` — прежняя дата, если её поменяли: отметки переезжают).
    pub fn set_lesson(&mut self, group: &str, old: &str, l: Lesson) {
        if l.date.len() != 10 {
            return;
        }
        let list = self.lessons.entry(group.to_string()).or_default();
        let from = if old.is_empty() { l.date.clone() } else { old.to_string() };
        list.retain(|x| x.date != from && x.date != l.date);
        list.push(l.clone());
        list.sort_by(|a, b| a.date.cmp(&b.date));
        if from != l.date {
            if let Some(m) = self.attend.get_mut(group) {
                for d in m.values_mut() {
                    if let Some(v) = d.remove(&from) {
                        d.insert(l.date.clone(), v);
                    }
                    // отработки, выбранные за это занятие, — на новую дату
                    for v in d.values_mut() {
                        if split_mark(v).1 == from {
                            *v = format!("{}>{}", split_mark(v).0, l.date);
                        }
                    }
                }
            }
            if let Some(v) = self.lessons.get_mut(group) {
                for x in v.iter_mut().filter(|x| x.for_date == from) {
                    x.for_date = l.date.clone();
                }
            }
        }
    }

    /// Добавить занятия, которых ещё нет (из графика, по дням недели, по датам выдачи).
    pub fn add_lessons(&mut self, group: &str, dates: &[(String, String)]) -> usize {
        let list = self.lessons.entry(group.to_string()).or_default();
        let mut n = 0;
        for (d, note) in dates {
            if d.len() == 10 && !list.iter().any(|x| &x.date == d) {
                list.push(Lesson { date: d.clone(), note: note.clone(), ..Default::default() });
                n += 1;
            }
        }
        list.sort_by(|a, b| a.date.cmp(&b.date));
        n
    }

        /// Удалить посещаемость группы: все отметки, а с `lessons` — и сами занятия.
    pub fn clear_attendance(&mut self, group: &str, lessons: bool) -> usize {
        let n = self.attend.remove(group).map(|m| m.values().map(|d| d.len()).sum()).unwrap_or(0);
        if lessons {
            self.lessons.remove(group);
        }
        n
    }

    pub fn delete_lesson(&mut self, group: &str, date: &str) {
        if let Some(l) = self.lessons.get_mut(group) {
            l.retain(|x| x.date != date);
            for x in l.iter_mut().filter(|x| x.for_date == date) {
                x.for_date.clear();
            }
        }
        if let Some(m) = self.attend.get_mut(group) {
            for d in m.values_mut() {
                d.remove(date);
                for v in d.values_mut() {
                    if split_mark(v).1 == date {
                        *v = split_mark(v).0.to_string();
                    }
                }
            }
            m.retain(|_, d| !d.is_empty());
        }
    }

    /// Отметка посещаемости («» — снять).
    pub fn set_mark(&mut self, group: &str, student: &str, date: &str, mark: &str) {
        let m = att_norm(mark);
        let g = self.attend.entry(group.to_string()).or_default();
        if m.is_empty() {
            if let Some(d) = g.get_mut(student) {
                d.remove(date);
                if d.is_empty() {
                    g.remove(student);
                }
            }
        } else {
            g.entry(student.to_string()).or_default().insert(date.to_string(), m);
        }
    }

    pub fn mark(&self, group: &str, student: &str, date: &str) -> String {
        self.attend.get(group).and_then(|m| m.get(student)).and_then(|d| d.get(date)).map(|v| split_mark(v).0.to_string()).unwrap_or_default()
    }

    /// Отработка студента (`date`) — за пропуск `target` («» — как у занятия, «none» — не засчитывать). Ставит «+», если отметки не было.
    pub fn set_makeup_target(&mut self, group: &str, student: &str, date: &str, target: &str) {
        let cur = self.mark(group, student, date);
        let base = if cur == "+" || cur == "+-" { cur } else { "+".to_string() };
        let v = if target.len() == 10 || target == "none" { format!("{}>{}", base, target) } else { base };
        self.attend.entry(group.to_string()).or_default().entry(student.to_string()).or_default().insert(date.to_string(), v);
    }

    pub fn upsert(&mut self, e: Entry) {
        if let Some(x) = self.entries.iter_mut().find(|x| x.group == e.group && x.student == e.student && x.code == e.code) {
            *x = e;
        } else {
            self.entries.push(e);
        }
    }

    /// Кто сдал эту работу: (имя, найдено ли в списке группы).
    pub fn student_for(&self, group: &str, file_name: &str, variant: Option<&str>) -> (String, bool) {
        let low = file_name.to_lowercase().replace('ё', "е");
        if let Some(list) = self.rosters.get(group) {
            // 1) фамилия из списка встречается в имени файла
            for name in list {
                let sur = name.split_whitespace().next().unwrap_or("").to_lowercase().replace('ё', "е");
                if sur.chars().count() >= 3 && low.contains(&sur) {
                    return (name.clone(), true);
                }
            }
            // 1а) прежняя фамилия (другие ФИО студента)
            for name in list {
                for a in self.aliases_of(group, name) {
                    let sur = a.split_whitespace().next().unwrap_or("").to_lowercase().replace('ё', "е");
                    if sur.chars().count() >= 3 && low.contains(&sur) {
                        return (name.clone(), true);
                    }
                }
            }
            // 1б) список вида «Имя Фамилия»: любое слово ФИО, которое есть только у одного
            // студента группы (в том числе латиницей: «veterkova»)
            let toks = super::roster::tokens(&Path::new(file_name).with_extension("").to_string_lossy());
            let hits: Vec<&String> = list.iter().filter(|n| super::roster::mentioned(n, list, &toks)).collect();
            if hits.len() == 1 {
                return (hits[0].clone(), true);
            }
            // 2) вариант назначен преподавателем: единственный студент с этим вариантом
            if let (Some(v), Some(map)) = (variant, self.assigned.get(group)) {
                let who: Vec<&String> = map.iter().filter(|(n, x)| x.as_str() == v && list.contains(n)).map(|(n, _)| n).collect();
                // один студент или одна пара с этим вариантом
                let team0 = who.first().and_then(|n| self.team_of(group, n));
                if who.len() == 1 || (who.len() > 1 && team0.is_some() && who.iter().all(|n| self.team_of(group, n) == team0)) {
                    return (who[0].clone(), true);
                }
            }
            // 3) номер варианта = номер в списке (если варианты не назначены вручную)
            if self.variant_is_number && self.assigned.get(group).map(|m| m.is_empty()).unwrap_or(true) {
                if let Some(n) = variant.and_then(|v| v.parse::<usize>().ok()) {
                    if n >= 1 && n <= list.len() {
                        return (list[n - 1].clone(), true);
                    }
                }
            }
        }
        // 3) фамилия из имени файла («ПР2_Лесовиков_В1.docx»)
        if let Some(s) = surname_from_file(file_name) {
            if let Some(list) = self.rosters.get(group) {
                if let Some(name) = list.iter().find(|n| n.to_lowercase().starts_with(&s.to_lowercase())) {
                    return (name.clone(), true);
                }
            }
            return (s, false);
        }
        // 4) имя файла без пометок в скобках: «Вариант 9В (позже сроков)» → «Вариант 9В»
        let stem = Path::new(file_name).with_extension("").to_string_lossy().to_string();
        let mut clean = String::new();
        let mut depth = 0;
        for c in stem.chars() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = (depth - 1).max(0),
                _ if depth == 0 => clean.push(c),
                _ => {}
            }
        }
        let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
        if !clean.is_empty() {
            return (clean, false);
        }
        match variant {
            Some(v) => (format!("Вариант {}", v), false),
            None => (stem, false),
        }
    }
}

/// Фамилия (и, возможно, имя) из имени файла: «ПР2_Лесовиков_Иван_В3.docx» → «Лесовиков Иван».
pub fn surname_from_file(file_name: &str) -> Option<String> {
    let stem = Path::new(file_name).with_extension("").to_string_lossy().to_string();
    let stop = [
        "вариант", "варинт", "вар", "практическая", "практическое", "работа", "задание", "задания", "отчет", "отчёт", "лабораторная", "лр", "пр", "ответы", "ответ", "итоговая", "ведомость", "работы", "позже", "сроков", "срока", "не", "было", "на", "паре", "написан", "максимум", "контрольная", "самостоятельная", "домашнее", "группа", "гр", "копия", "версия", "исправленная", "новая", "final", "doc",
    ];
    let mut out: Vec<String> = Vec::new();
    for tok in stem.split(|c: char| c == '_' || c == '-' || c == ' ' || c == '.' || c == ',' || c == '(' || c == ')' || c == '+') {
        let t = tok.trim();
        if t.is_empty() {
            if !out.is_empty() {
                break;
            }
            continue;
        }
        let low = t.to_lowercase();
        let chars: Vec<char> = t.chars().collect();
        let is_name = chars.len() >= 3
            && chars[0].is_uppercase()
            && chars.iter().all(|c| c.is_alphabetic() || *c == '-')
            && chars[1..].iter().any(|c| c.is_lowercase())
            && !stop.contains(&low.as_str())
            && chars.iter().all(|c| ('а'..='я').contains(&c.to_lowercase().next().unwrap_or(' ')) || *c == 'ё' || *c == 'Ё' || *c == '-');
        if is_name {
            out.push(t.to_string());
            if out.len() == 2 {
                break;
            }
        } else if !out.is_empty() {
            break;
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_journal_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("pv-bad-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("journal.json");
        for bad in ["{", "null", "[]", r#"{"entries":false}"#, r#"{"entries":[],"rosters":[]}"#] {
            std::fs::write(&path, bad).unwrap();
            let mut j = Journal::load(&dir);
            assert!(j.read_error.is_some());
            assert!(j.save().is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_write_preserves_previous_file_and_can_be_retried() {
        let dir = std::env::temp_dir().join(format!("pv-retry-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut j = Journal::try_load(&dir).unwrap();
        j.ensure_group("Т-1");
        j.save().unwrap();
        let tmp = dir.join("journal.json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        j.ensure_group("Т-2");
        assert!(j.save().is_err());
        assert!(j.save_error.is_some());
        assert_eq!(Journal::try_load(&dir).unwrap().groups.len(), 1);
        std::fs::remove_dir(tmp).unwrap();
        j.save().unwrap();
        assert!(j.save_error.is_none());
        assert_eq!(Journal::try_load(&dir).unwrap().groups.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn makeup_marks() {
        let mut j = Journal::default();
        j.add_lessons("Т-1", &[("2026-11-02".into(), String::new()), ("2026-11-09".into(), String::new())]);
        j.set_lesson("Т-1", "", Lesson { date: "2026-11-20".into(), makeup: true, ..Default::default() });
        j.set_makeup_target("Т-1", "Лесовиков Иван", "2026-11-20", "2026-11-09");
        assert_eq!(j.mark("Т-1", "Лесовиков Иван", "2026-11-20"), "+");
        assert_eq!(split_mark(&j.attend["Т-1"]["Лесовиков Иван"]["2026-11-20"]), ("+", "2026-11-09"));
        // пару перенесли — выбор переезжает; удалили — выбор снимается
        j.set_lesson("Т-1", "2026-11-09", Lesson { date: "2026-11-10".into(), ..Default::default() });
        assert_eq!(split_mark(&j.attend["Т-1"]["Лесовиков Иван"]["2026-11-20"]).1, "2026-11-10");
        j.delete_lesson("Т-1", "2026-11-10");
        assert_eq!(j.attend["Т-1"]["Лесовиков Иван"]["2026-11-20"], "+");
        j.set_makeup_target("Т-1", "Лесовиков Иван", "2026-11-20", "none");
        assert_eq!(split_mark(&j.attend["Т-1"]["Лесовиков Иван"]["2026-11-20"]).1, "none");
        let back = Lesson::from_json(&Lesson { date: "2026-11-20".into(), makeup: true, no_credit: true, for_date: "2026-11-02".into(), ..Default::default() }.to_json());
        assert!(back.makeup && back.no_credit && back.for_date == "2026-11-02");
    }
    #[test]
    fn names() {
        assert_eq!(surname_from_file("ПР2_Лесовиков_В1.docx").as_deref(), Some("Лесовиков"));
        assert_eq!(surname_from_file("ПР2_Громобоева Анна_В3.docx").as_deref(), Some("Громобоева Анна"));
        assert_eq!(surname_from_file("Вариант 20.docx"), None);
        assert_eq!(surname_from_file("Вариант 8 (Позже сроков).docx"), None);
        let mut j = Journal::default();
        j.variant_is_number = true;
        j.rosters.insert("1гр".into(), vec!["Арбузов Антон".into(), "Баранкина Вера".into()]);
        assert_eq!(j.student_for("1гр", "Вариант 2.docx", Some("2")).0, "Баранкина Вера");
        assert_eq!(j.student_for("1гр", "ПР3_Арбузов.docx", Some("7")).0, "Арбузов Антон");
        assert_eq!(j.student_for("2гр", "Вариант 5.docx", Some("5")).0, "Вариант 5");
        assert_eq!(j.student_for("2гр", "Вариант 9В (Позже сроков).docx", Some("9")).0, "Вариант 9В");
    }

    #[test]
    fn topics() {
        assert_eq!(auto_kind("Тестирование по разделу 2", ""), "test");
        assert_eq!(auto_kind("ПР3", "Практическая работа 3"), "work");
        assert!(mentions_ai("Работа выполнена с помощью ИИ."));
        assert!(mentions_ai("похоже на ChatGPT"));
        assert!(!mentions_ai("Хорошо, но мало примеров"));
        assert_eq!(semester_of_date("2026-10-05"), "1 семестр 2026/27");
        assert_eq!(semester_of_date("2027-01-20"), "1 семестр 2026/27");
        assert_eq!(semester_of_date("2027-03-01"), "2 семестр 2026/27");
        // свой календарь: общий и для группы
        let mut j = Journal::default();
        j.sem_periods = vec![
            SemPeriod { name: "Осень 2026".into(), start: "2026-09-01".into(), end: "2026-12-28".into(), groups: vec![] },
            SemPeriod { name: "Весна 2027".into(), start: "2027-01-12".into(), end: "2027-06-30".into(), groups: vec![] },
            SemPeriod { name: "Семестр 1 (СПО)".into(), start: "2026-09-01".into(), end: "2027-01-10".into(), groups: vec!["ИС-21".into()] },
        ];
        assert_eq!(j.semester_for("ИТ-22", "2026-12-20"), "Осень 2026");
        assert_eq!(j.semester_for("ИТ-22", "2027-01-05"), "1 семестр 2026/27", "между семестрами — по месяцу");
        assert_eq!(j.semester_for("ИС-21", "2027-01-05"), "Семестр 1 (СПО)");
        assert_eq!(j.semester_for("ИС-21", "2027-02-01"), "Весна 2027");
        assert!(j.semester_order("Осень 2026") < j.semester_order("Весна 2027"));
        assert!(j.semester_order("1 семестр 2026/27") < j.semester_order("2 семестр 2026/27"));
        assert!(j.semester_order("2 семестр 2025/26") < j.semester_order("1 семестр 2026/27"));
        assert_eq!(super::super::core::ymd(parse_local("2026-09-20T10:30").unwrap()), "2026-09-20");
        assert_eq!(parse_local("2026-09-20T10:30").unwrap() % 86400, 10 * 3600 + 30 * 60);
        let mut j = Journal::default();
        j.rosters.insert("1гр".into(), vec!["Арбузов Антон".into(), "Баранкина Вера".into()]);
        j.upsert(Entry { group: "1гр".into(), student: "Арбузов Антон".into(), code: "ПР1".into(), grade: Some(4.0), ..Default::default() });
        j.upsert(Entry { group: "1гр".into(), student: "Арбузов Антон".into(), code: "ПР2".into(), grade: Some(5.0), ..Default::default() });
        j.set_topic("1гр", "Пропуски", Topic { kind: "custom".into(), unit: "пар".into(), ..Default::default() });
        assert_eq!(j.fill_missing("1гр", &j.codes_of("1гр"), 2.0, 1), 2);
        assert_eq!(j.entries.iter().filter(|e| e.student == "Баранкина Вера").count(), 2);
        j.rename_topic("1гр", "ПР2", "ПР1");
        assert_eq!(j.entries.iter().filter(|e| e.student == "Арбузов Антон").count(), 1);
        assert_eq!(j.delete_topic("1гр", "ПР1"), 2);
        assert_eq!(j.codes_of("1гр"), vec!["Пропуски".to_string()]);
        j.ensure_group("1гр");
        j.delete_group("1гр", true);
        assert!(j.groups.is_empty() && j.topics.is_empty() && j.entries.is_empty());
        // копия и перенос темы в другую группу
        j.ensure_group("А");
        j.set_topic("А", "ПР5", Topic { kind: "work".into(), title: "Сети".into(), issued: "2026-10-01".into(), deadline: "2026-10-08T23:59".into(), ..Default::default() });
        j.upsert(Entry { group: "А".into(), student: "Грушин Олег".into(), code: "ПР5".into(), grade: Some(5.0), ..Default::default() });
        assert_eq!(j.copy_topic("А", "ПР5", "Б", false), 0);
        assert_eq!(j.topic("Б", "ПР5").deadline, "2026-10-08T23:59");
        assert_eq!(j.codes_of("А"), vec!["ПР5".to_string()]);
        assert_eq!(j.copy_topic("А", "ПР5", "В", true), 1);
        assert!(j.codes_of("А").is_empty());
        assert_eq!(j.entries[0].group, "В");
        assert_eq!(j.topic("В", "ПР5").title, "Сети");
    }
}

/// Сравнение ФИО по алфавиту (русский порядок: «ё» рядом с «е», без учёта регистра).
pub fn ru_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| s.to_lowercase().replace('ё', "е\u{1}");
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod copy_flag_tests {
    #[test]
    fn copy_words() {
        assert!(super::mentions_copy("Работа списана у соседа"));
        assert!(super::mentions_copy("Это чужая работа!"));
        assert!(super::mentions_copy("Скопировано из интернета"));
        assert!(!super::mentions_copy("Работа выполнена хорошо, вариант указан"));
        assert_eq!(super::comment_flags("Списал, и вариант?"), "copy_text,no_variant");
    }
}

#[cfg(test)]
mod comment_tests {
    #[test]
    fn negated_comments() {
        use super::{mentions_ai, mentions_copy};
        assert!(mentions_ai("Похоже, сгенерировано нейросетью"));
        assert!(mentions_ai("ИИ"));
        assert!(!mentions_ai("Проверено: ИИ не обнаружено"));
        assert!(!mentions_ai("признаков нейросети нет, молодец"));
        assert!(mentions_ai("сгенерировано, хотя пишет что без ИИ"));
        assert!(mentions_copy("Списано у соседа"));
        assert!(!mentions_copy("Плагиата нет, работа оригинальная"));
        assert!(!mentions_copy("антиплагиат: совпадений нет"));
        assert!(mentions_copy("списала, хотя совпадений нет в антиплагиате"));
        use super::auto_short;
        assert_eq!(auto_short("2.4. Задание 3. Построение диаграмм по данным опроса", ""), "2.4.3");
        assert_eq!(auto_short("3.1. Задание. Работа с файлами и папками", ""), "3.1");
        assert_eq!(auto_short("Практическая работа №7. Сетевые протоколы и адресация", ""), "ПР7");
        assert_eq!(auto_short("Тест по разделу \"Базы данных и запросы\"", ""), "Тест: Базы данных");
        assert_eq!(auto_short("Тестирование по Разделу 1. Системы", ""), "Тест Р1");
    }
}
