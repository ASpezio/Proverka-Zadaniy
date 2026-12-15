//! Прямое подключение к Moodle через веб-службы (REST, ключ доступа — token).
//!
//! Что нужно на стороне Moodle: включённые веб-службы и протокол REST. У большинства
//! сайтов уже включена служба мобильного приложения (moodle_mobile_app) — тогда ключ
//! можно получить логином и паролем (`login/token.php`), пароль приложение не хранит.
//! Иначе ключ создаётся в профиле: «Настройки → Ключи безопасности».
//!
//! Функции Moodle, которыми пользуется приложение:
//! * core_webservice_get_site_info — проверка ключа, имя сайта и пользователя;
//! * core_enrol_get_users_courses — курсы преподавателя;
//! * core_enrol_get_enrolled_users, core_group_get_course_groups — студенты и группы курса;
//! * mod_assign_get_assignments, mod_assign_get_submissions — задания и ответы (файлы скачиваются
//!   через webservice/pluginfile.php с тем же ключом);
//! * gradereport_user_get_grade_items — оценки и отзывы всего курса (задания и тесты);
//! * mod_assign_save_grade — оценка и отзыв в задание.

use super::http::HttpClient;
use super::json::{self, Json};

pub struct Ws {
    pub base: String,
    pub token: String,
}

/// Кодирование для application/x-www-form-urlencoded и строки запроса.
pub fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{:02X}", b)),
        }
    }
    o
}

/// «moodle.college.ru/», «https://moodle.college.ru/course/view.php?id=5» → «https://moodle.college.ru».
pub fn normalize_base(url: &str) -> String {
    let raw = url.trim().split(['?', '#']).next().unwrap_or("");
    if raw.is_empty() { return String::new(); }
    let (scheme, address) = raw.split_once("://").unwrap_or(("https", raw));
    let mut base = format!("{}://", scheme.to_ascii_lowercase());
    let mut parts = address.split('/');
    base.push_str(parts.next().unwrap_or(""));
    // «/my», «/my/» и «/my/?…» — одна и та же страница. Каталог
    // установки перед ней (например /moodle) оставляем на месте.
    for part in parts {
        if matches!(part, "login" | "course" | "mod" | "my" | "user" | "admin" | "grade" | "webservice" | "index.php") {
            break;
        }
        if !part.is_empty() {
            base.push('/');
            base.push_str(part);
        }
    }
    base
}

fn moodle_error(j: &Json) -> Option<String> {
    if j.get("exception").is_null() && j.get("errorcode").is_null() && j.get("error").is_null() {
        return None;
    }
    let code = j.get("errorcode").str_or("");
    let msg = j.get("message").str_or(&j.get("error").str_or(""));
    let hint = match code.as_str() {
        "invalidtoken" => " — ключ неверный или устарел: получите новый",
        "accessexception" | "nopermissions" | "webservicesnotenabled" => " — у ключа нет доступа к этой функции: попросите администратора Moodle включить её для службы или используйте службу мобильного приложения",
        "servicenotavailable" | "enablewsdescription" => " — веб-службы на сайте выключены: их включает администратор Moodle",
        _ => "",
    };
    Some(format!("Moodle: {}{}{}", msg, if code.is_empty() { String::new() } else { format!(" ({})", code) }, hint))
}

/// Прокси может вернуть HTTP 503 с обычным JSON вместо ошибки Moodle.
/// Не считаем такой ответ подтверждением входа или сохранения оценки.
fn rest_response(r: super::http::HttpResponse) -> Result<Json, String> {
    let result = json::parse(&r.body);
    if let Ok(j) = &result {
        if let Some(e) = moodle_error(j) {
            return Err(e);
        }
    }
    if !(200..300).contains(&r.status) {
        return Err(format!("Moodle: ошибка HTTP {}. Проверьте адрес и доступность сайта.", r.status));
    }
    result.map_err(|_| format!("Moodle ответил не JSON (код {}). Проверьте адрес сайта и доступность веб-служб REST.", r.status))
}

/// Ключ по логину и паролю (служба мобильного приложения). Пароль никуда не сохраняется.
pub fn get_token(http: &dyn HttpClient, base: &str, user: &str, pass: &str, service: &str) -> Result<String, String> {
    let url = format!("{}/login/token.php", normalize_base(base));
    super::llm::check_credential_transport(&url)?;
    let body = format!("username={}&password={}&service={}", urlenc(user), urlenc(pass), urlenc(if service.is_empty() { "moodle_mobile_app" } else { service }));
    let h = vec![("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string()), ("User-Agent".to_string(), "proverka-zadaniy".to_string())];
    let r = http.request("POST", &url, &h, Some(&body), 30).map_err(|e| format!("Не удалось связаться с Moodle: {}", e))?;
    let j = rest_response(r)?;
    let t = j.get("token").str_or("");
    if t.is_empty() {
        return Err("Moodle не выдал ключ: возможно, служба мобильного приложения выключена — создайте ключ в профиле («Настройки → Ключи безопасности»)".into());
    }
    Ok(t)
}

impl Ws {
    pub fn new(base: &str, token: &str) -> Ws {
        Ws { base: normalize_base(base), token: token.trim().to_string() }
    }

    /// Вызов функции веб-службы: параметры — пары «ключ[0][поле]» → значение.
    pub fn call(&self, http: &dyn HttpClient, func: &str, params: &[(String, String)]) -> Result<Json, String> {
        if self.base.is_empty() || self.token.is_empty() {
            return Err("Подключение к Moodle не настроено: укажите адрес сайта и ключ".into());
        }
        let url = format!("{}/webservice/rest/server.php?moodlewsrestformat=json", self.base);
        super::llm::check_credential_transport(&url)?;
        let mut body = format!("wstoken={}&wsfunction={}", urlenc(&self.token), urlenc(func));
        for (k, v) in params {
            body.push('&');
            body.push_str(&urlenc(k));
            body.push('=');
            body.push_str(&urlenc(v));
        }
        let h = vec![("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string()), ("User-Agent".to_string(), "proverka-zadaniy".to_string())];
        let r = http.request("POST", &url, &h, Some(&body), 90).map_err(|e| format!("Не удалось связаться с Moodle: {}", e))?;
        if r.status == 404 {
            return Err("Moodle: адрес веб-служб не найден — проверьте адрес сайта".into());
        }
        rest_response(r)
    }

    pub fn site_info(&self, http: &dyn HttpClient) -> Result<Json, String> {
        let info = self.call(http, "core_webservice_get_site_info", &[])?;
        if info.get("userid").i64_or(0) <= 0 {
            return Err("Moodle не подтвердил пользователя. Проверьте адрес сайта и ключ доступа.".into());
        }
        Ok(info)
    }

    /// Курсы пользователя: [{id, fullname, shortname}]
    pub fn courses(&self, http: &dyn HttpClient, userid: i64) -> Result<Vec<Json>, String> {
        let j = self.call(http, "core_enrol_get_users_courses", &[("userid".into(), userid.to_string())])?;
        match j {
            Json::Arr(courses) => Ok(courses),
            _ => Err("Moodle не вернул список курсов. Проверьте доступ к веб-службам.".into()),
        }
    }

    /// Задания курса: [{id, cmid, name, duedate, grade, intro}]
    pub fn assignments(&self, http: &dyn HttpClient, courseid: i64) -> Result<Vec<Json>, String> {
        let j = self.call(http, "mod_assign_get_assignments", &[("courseids[0]".into(), courseid.to_string())])?;
        Ok(j.get("courses").as_arr().iter().flat_map(|c| c.get("assignments").as_arr().to_vec()).collect())
    }

    /// Студенты курса: [{id, fullname, firstname, lastname, email, groups:[{id,name}]}]
    /// Тесты курса: [{id, name, timeopen, timeclose}] (без прав на тесты — пусто).
    pub fn quizzes(&self, http: &dyn HttpClient, courseid: i64) -> Result<Vec<Json>, String> {
        let j = self.call(http, "mod_quiz_get_quizzes_by_courses", &[("courseids[0]".into(), courseid.to_string())])?;
        Ok(j.get("quizzes").as_arr().to_vec())
    }

    pub fn users(&self, http: &dyn HttpClient, courseid: i64) -> Result<Vec<Json>, String> {
        let j = self.call(http, "core_enrol_get_enrolled_users", &[("courseid".into(), courseid.to_string())])?;
        Ok(j.as_arr().to_vec())
    }

    /// Группы курса: [{id, name}]
    pub fn groups(&self, http: &dyn HttpClient, courseid: i64) -> Result<Vec<Json>, String> {
        let j = self.call(http, "core_group_get_course_groups", &[("courseid".into(), courseid.to_string())])?;
        Ok(j.as_arr().to_vec())
    }

    /// Ответы задания (последняя попытка каждого студента).
    pub fn submissions(&self, http: &dyn HttpClient, assignid: i64) -> Result<Vec<Submission>, String> {
        let j = self.call(http, "mod_assign_get_submissions", &[("assignmentids[0]".into(), assignid.to_string())])?;
        let mut out = Vec::new();
        for a in j.get("assignments").as_arr() {
            for s in a.get("submissions").as_arr() {
                let mut files = Vec::new();
                let mut text = String::new();
                for pl in s.get("plugins").as_arr() {
                    for fa in pl.get("fileareas").as_arr() {
                        for f in fa.get("files").as_arr() {
                            let url = f.get("fileurl").str_or("");
                            let name = f.get("filename").str_or("");
                            if !url.is_empty() && !name.is_empty() && name != "." {
                                files.push(MFile { name, url, mtime: f.get("timemodified").f64_or(0.0) as u64 });
                            }
                        }
                    }
                    for ef in pl.get("editorfields").as_arr() {
                        let t = ef.get("text").str_or("");
                        if !t.trim().is_empty() {
                            text.push_str(&t);
                        }
                    }
                }
                out.push(Submission {
                    userid: s.get("userid").f64_or(0.0) as i64,
                    status: s.get("status").str_or(""),
                    modified: s.get("timemodified").f64_or(0.0) as u64,
                    files,
                    text,
                });
            }
        }
        Ok(out)
    }

    /// Скачать файл ответа (ссылка webservice/pluginfile.php + ключ).
    pub fn download(&self, http: &dyn HttpClient, url: &str) -> Result<Vec<u8>, String> {
        super::llm::check_credential_transport(url)?;
        if super::llm::http_origin(url) != super::llm::http_origin(&self.base) {
            return Err("Moodle указал файл на другом сервере — ключ доступа не передан".into());
        }
        let u = if url.contains('?') { format!("{}&token={}", url, urlenc(&self.token)) } else { format!("{}?token={}", url, urlenc(&self.token)) };
        let u = u.replace("/pluginfile.php", if url.contains("/webservice/pluginfile.php") { "/pluginfile.php" } else { "/webservice/pluginfile.php" });
        let r = http.get_raw(&u, &[], 200 * 1024 * 1024, 120)
            .map_err(|e| if self.token.is_empty() { e } else { e.replace(&urlenc(&self.token), "[ключ Moodle]") })?;
        if r.status >= 300 {
            return Err(format!("Moodle не отдал файл (код {})", r.status));
        }
        // вместо файла пришла ошибка веб-службы
        if r.body.first() == Some(&b'{') {
            if let Ok(j) = json::parse(&String::from_utf8_lossy(&r.body)) {
                if let Some(e) = moodle_error(&j) {
                    return Err(e);
                }
            }
        }
        Ok(r.body)
    }

    /// Оценки и отзывы курса по всем элементам: строки как у экспорта журнала оценок
    /// («Задание:… (Значение)», «… (Отзыв)»), чтобы их разобрал тот же импорт.
    pub fn grade_rows(&self, http: &dyn HttpClient, courseid: i64, only_users: Option<&[i64]>) -> Result<(Vec<Vec<String>>, Vec<(String, f64)>), String> {
        let j = self.call(http, "gradereport_user_get_grade_items", &[("courseid".into(), courseid.to_string())])?;
        let mut heads: Vec<String> = vec!["Имя".into(), "Фамилия".into(), "Адрес электронной почты".into()];
        let mut cols: Vec<(i64, String)> = Vec::new(); // (id элемента, заголовок без вида)
        let mut rows: Vec<Vec<String>> = Vec::new();
        let users = j.get("usergrades").as_arr();
        // столбцы — по элементам первого студента (у всех одинаковые)
        let prefix = |m: &str, t: &str| -> &'static str {
            match (m, t) {
                ("quiz", _) => "Тест:",
                ("assign", _) => "Задание:",
                ("lesson", _) => "Лекция:",
                ("workshop", _) => "Семинар:",
                ("forum", _) => "Форум:",
                (_, "course") => "",
                (_, "manual") => "Ручная оценка:",
                _ => "Элемент курса:",
            }
        };
        for u in users {
            for it in u.get("gradeitems").as_arr() {
                let id = it.get("id").f64_or(0.0) as i64;
                let typ = it.get("itemtype").str_or("");
                if typ == "category" || cols.iter().any(|c| c.0 == id) {
                    continue;
                }
                let name = if typ == "course" { "Итоговая оценка за курс".to_string() } else { format!("{}{}", prefix(&it.get("itemmodule").str_or(""), &typ), it.get("itemname").str_or("")) };
                cols.push((id, name));
            }
        }
        // шкала каждого элемента (максимум в Moodle) — для выгрузки оценок обратно
        let mut scales: Vec<(String, f64)> = Vec::new();
        for (id, n) in &cols {
            let max = users.iter().flat_map(|u| u.get("gradeitems").as_arr().to_vec()).find(|x| x.get("id").f64_or(0.0) as i64 == *id).map(|x| x.get("grademax").f64_or(0.0)).unwrap_or(0.0);
            scales.push((n.clone(), max));
        }
        for (_, n) in &cols {
            heads.push(format!("{} (Значение)", n));
            heads.push(format!("{} (Отзыв)", n));
        }
        rows.push(heads);
        for u in users {
            let uid = u.get("userid").f64_or(0.0) as i64;
            if let Some(only) = only_users {
                if !only.contains(&uid) {
                    continue;
                }
            }
            let full = u.get("userfullname").str_or("");
            let mut r = vec![String::new(), full, String::new()];
            for (id, _) in &cols {
                let it = u.get("gradeitems").as_arr().iter().find(|x| x.get("id").f64_or(0.0) as i64 == *id).cloned().unwrap_or(Json::Null);
                // оценка в шкале 5: из «graderaw» и максимума элемента
                let raw = it.get("graderaw").as_f64();
                let max = it.get("grademax").f64_or(0.0);
                let val = match raw {
                    Some(v) if max > 0.0 => {
                        let five = if (max - 5.0).abs() < 1e-9 { v } else { v / max * 5.0 };
                        super::core::fmt_grade((five * 100.0).round() / 100.0).replace(',', ".")
                    }
                    _ => "-".into(),
                };
                r.push(val);
                r.push(it.get("feedback").str_or(""));
            }
            rows.push(r);
        }
        Ok((rows, scales))
    }

    /// Оценка и отзыв в задание. `grade` — уже в шкале задания.
    /// `workflow` — состояние при «последовательности оценивания» («released» — студенты видят оценку), иначе пусто.
    pub fn save_grade(&self, http: &dyn HttpClient, assignid: i64, userid: i64, grade: f64, feedback: Option<&str>, workflow: &str) -> Result<(), String> {
        let mut p: Vec<(String, String)> = vec![
            ("assignmentid".into(), assignid.to_string()),
            ("userid".into(), userid.to_string()),
            ("grade".into(), format!("{}", (grade * 100.0).round() / 100.0)),
            ("attemptnumber".into(), "-1".into()),
            ("addattempt".into(), "0".into()),
            ("workflowstate".into(), workflow.to_string()),
            ("applytoall".into(), "0".into()),
        ];
        if let Some(f) = feedback {
            // отзыв — HTML: строки абзацами
            let html: String = f.lines().map(|l| format!("<p>{}</p>", l.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"))).collect();
            p.push(("plugindata[assignfeedbackcomments_editor][text]".into(), html));
            p.push(("plugindata[assignfeedbackcomments_editor][format]".into(), "1".into()));
        }
        self.call(http, "mod_assign_save_grade", &p).map(|_| ())
    }
}

pub struct MFile {
    pub name: String,
    pub url: String,
    pub mtime: u64,
}

pub struct Submission {
    pub userid: i64,
    pub status: String,
    pub modified: u64,
    pub files: Vec<MFile>,
    pub text: String,
}

/// Безопасное имя файла/папки (как в архиве Moodle, без запрещённых в Windows знаков).
pub fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() { "файл".into() } else { t.chars().take(120).collect() }
}

#[cfg(test)]
mod tests {

    #[test]
    fn download_sends_token_only_to_the_configured_origin() {
        use super::*;
        struct FileClient;
        impl HttpClient for FileClient {
            fn get_raw(&self, url: &str, _: &[(String, String)], _: usize, _: u64) -> Result<super::super::http::RawResponse, String> {
                assert!(url.starts_with("https://moodle.example.test/"));
                assert!(url.ends_with("?token=fixture-only"));
                Ok(super::super::http::RawResponse { status: 200, headers: vec![], body: b"work".to_vec() })
            }
            fn request(&self, _: &str, _: &str, _: &[(String, String)], _: Option<&str>, _: u64) -> Result<super::super::http::HttpResponse, String> {
                panic!("unexpected request")
            }
        }
        let ws = Ws::new("https://moodle.example.test", "fixture-only");
        assert_eq!(ws.download(&FileClient, "https://moodle.example.test/pluginfile.php/1").unwrap(), b"work");
        assert!(ws.download(&FileClient, "https://files.example.test/pluginfile.php/1").is_err());
    }

    use super::*;

    #[test]
    fn requires_a_successful_http_response_and_a_real_user() {
        use super::super::http::HttpResponse;
        struct Reply(u16, &'static str);
        impl HttpClient for Reply {
            fn request(&self, _: &str, _: &str, _: &[(String, String)], _: Option<&str>, _: u64) -> Result<HttpResponse, String> {
                Ok(HttpResponse { status: self.0, body: self.1.into() })
            }
        }
        let ws = Ws::new("https://moodle.example.test/my/", "fixture");
        let unavailable = Reply(503, r#"{"message":"maintenance"}"#);
        assert!(ws.site_info(&unavailable).unwrap_err().contains("503"));
        assert!(ws.save_grade(&unavailable, 1, 2, 4.0, None, "").is_err());
        assert!(ws.save_grade(&Reply(200, "null"), 1, 2, 4.0, None, "").is_ok());
        assert!(ws.site_info(&Reply(200, "{}")).is_err());
        assert!(ws.site_info(&Reply(200, r#"{"userid":1}"#)).is_ok());
        assert!(ws.courses(&Reply(200, "{}"), 1).is_err());
        assert!(ws.courses(&Reply(200, "[]"), 1).unwrap().is_empty());
        assert!(ws.site_info(&Reply(403, r#"{"errorcode":"invalidtoken"}"#)).unwrap_err().contains("invalidtoken"));
    }

    #[test]
    fn base_and_encoding() {
        for suffix in ["/my", "/my/", "/my/?x=1", "/my/#course", "/login/index.php", "?from=desktop", "/#content"] {
            assert_eq!(normalize_base(&format!("HTTPS://edu.example.ru/moodle{suffix}")), "https://edu.example.ru/moodle");
        }
        assert_eq!(normalize_base("moodle.example.ru/course/view.php?id=5"), "https://moodle.example.ru");
        assert_eq!(normalize_base("http://127.0.0.1:8799/"), "http://127.0.0.1:8799");
        assert_eq!(urlenc("a b&ж"), "a+b%26%D0%B6");
        assert_eq!(safe_name("Работа: 1/2?.docx"), "Работа_ 1_2_.docx");
    }
}
