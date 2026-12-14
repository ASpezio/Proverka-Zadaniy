//! Только чтение копии базы. SQL из самой БД никогда не запускается.
use super::{
    core::Core,
    hub,
    json::{self, Json},
    subject_runtime,
};
use std::{fs, io::Read, path::PathBuf, process::Command};

mod jet;
mod layout;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Поддерживается одно выражение SELECT по локальным таблицам. Не допускаем
// INTO, IN 'file', пользовательские функции, комментарии и цепочки запросов.
fn sql_check(sql: &str, local: Option<&[String]>) -> Result<(), String> {
    let error =
        "Нужен один SELECT по локальным таблицам (без INTO, IN, макросов и сторонних функций)";
    let mut tokens = Vec::new();
    let mut chars = sql.trim().trim_end_matches(';').chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut word = c.to_string();
        if c == '\'' || c == '[' {
            let end = if c == '[' { ']' } else { c };
            loop {
                let ch = chars.next().ok_or(error)?;
                word.push(ch);
                if ch == end {
                    break;
                }
                if c == '[' && ":;!\\/".contains(ch) {
                    return Err(error.into());
                }
            }
        } else if c.is_alphanumeric() || c == '_' {
            while chars
                .peek()
                .is_some_and(|x| x.is_alphanumeric() || *x == '_')
            {
                word.push(chars.next().unwrap());
            }
        } else if !"(),.+-*/=<>%".contains(c)
            || matches!((c, chars.peek()), ('-', Some('-')) | ('/', Some('*')))
        {
            return Err(error.into());
        }
        tokens.push(word.to_lowercase());
    }
    if tokens.first().map(String::as_str) != Some("select") {
        return Err(error.into());
    }
    let mut from = false;
    for (i, t) in tokens.iter().enumerate() {
        let next = tokens.get(i + 1).map(String::as_str).unwrap_or("");
        match t.as_str() {
            "insert" | "update" | "delete" | "alter" | "create" | "drop" | "into" | "in"
            | "exec" | "execute" | "union" | "transform" | "parameters" => return Err(error.into()),
            "select" if i > 0 => return Err(error.into()),
            "from" | "join" => {
                from = true;
                let table = next.trim_matches(['[', ']']);
                if table.is_empty()
                    || table.starts_with("msys")
                    || tokens.get(i + 2).is_some_and(|v| v == ".")
                    || local.is_some_and(|a| !a.iter().any(|n| n.to_lowercase() == table))
                {
                    return Err(format!("Недоступна локальная таблица «{table}»"));
                }
            }
            "where" | "group" | "order" | "having" => from = false,
            "," if from => return Err("Укажите явный JOIN вместо списка таблиц".into()),
            _ => {}
        }
        if next == "("
            && !matches!(
                t.as_str(),
                "select"
                    | "count"
                    | "sum"
                    | "avg"
                    | "min"
                    | "max"
                    | "round"
                    | "abs"
                    | "len"
                    | "year"
                    | "month"
                    | "day"
                    | "where"
                    | "and"
                    | "or"
                    | "on"
                    | "("
                    | ","
                    | "+"
                    | "-"
                    | "*"
                    | "/"
                    | "="
                    | ">"
                    | "<"
            )
        {
            return Err(error.into());
        }
    }
    Ok(())
}
pub fn validate(cfg: &Json) -> Result<(), String> {
    if cfg.is_null() {
        return Ok(());
    }
    if !matches!(cfg, Json::Obj(_))
        || !matches!(cfg.get("tables"), Json::Null | Json::Obj(_))
        || !matches!(cfg.get("queries"), Json::Null | Json::Arr(_))
        || !matches!(cfg.get("relations"), Json::Null | Json::Arr(_))
        || cfg
            .as_obj()
            .iter()
            .any(|(k, _)| !matches!(k.as_str(), "tables" | "queries" | "relations"))
        || cfg.to_string().len() > 65536
        || cfg.get("queries").as_arr().len() > 16
    {
        return Err("Проверьте эталон Access (до 16 запросов, 64 КБ)".into());
    }
    for (name, fields) in cfg.get("tables").as_obj() {
        if name.trim().is_empty()
            || !matches!(fields, Json::Obj(_))
            || fields
                .as_obj()
                .iter()
                .any(|(f, t)| f.is_empty() || t.as_str().is_none())
        {
            return Err("Таблицы задаются объектом «поле → тип»".into());
        }
    }
    for r in cfg.get("relations").as_arr() {
        if r.get("from").as_str().is_none() || r.get("to").as_str().is_none() {
            return Err("Укажите from и to для связи".into());
        }
    }
    for q in cfg.get("queries").as_arr() {
        sql_check(&q.get("sql").str_or(""), None)?;
        if let Json::Arr(rows) = q.get("expected") {
            if rows.len() > 1000 || rows.iter().any(|r| !matches!(r, Json::Arr(_))) {
                return Err(
                    "Результат SELECT — до 1000 строк, каждая строка задаётся массивом".into(),
                );
            }
        }
        if !matches!(
            q.get("expected"),
            Json::Num(_) | Json::Str(_) | Json::Arr(_)
        ) {
            return Err("Укажите expected — число, строку или массив строк таблицы".into());
        }
    }
    Ok(())
}
// Если таблица не создана студентом, не отправляем запрос в драйвер.
// Сохраняем позиции остальных результатов и продолжаем проверку структуры.
fn query_plan(cfg: &Json, local: &[String]) -> Vec<Result<String, String>> {
    cfg.get("queries")
        .as_arr()
        .iter()
        .map(|q| {
            let sql = q.get("sql").str_or("");
            sql_check(&sql, Some(local)).map(|_| sql)
        })
        .collect()
}
fn merge_answers(plan: &[Result<String, String>], data: &Json) -> Vec<Json> {
    let mut rows = data.as_arr().iter();
    plan.iter()
        .map(|q| match q {
            Ok(_) => rows.next().cloned().unwrap_or_default(),
            Err(e) => Json::obj().with("error", e.as_str()),
        })
        .collect()
}
fn powershell(dir: &Scratch, job: &Json) -> Result<Json, String> {
    fs::write(dir.0.join("job.json"), job.to_string()).map_err(|e| e.to_string())?;
    let ps = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Для Access нужна Windows")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut cmd = Command::new(ps);
    cmd.current_dir(&dir.0).args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("../../../tools/subject/access.ps1"),
    ]);
    hub::process(&mut cmd, 25, |_, out| {
        let mut data = String::new();
        out.take(32 << 20)
            .read_to_string(&mut data)
            .map_err(|e| e.to_string())?;
        let reply = json::parse(data.trim_start_matches('\u{feff}').trim())
            .map_err(|_| "Нет ответа ACE или база слишком велика для просмотра")?;
        if let Some(msg) = reply.get("error").as_str() {
            return Err(format!("Access (проверьте наличие 64-битного ACE): {msg}"));
        }
        Ok(reply)
    })
}
pub fn read(core: &Core, ext: &str, bytes: &[u8], cfg: &Json) -> Result<Json, String> {
    read_db(core, ext, bytes, cfg, false)
}

// Список объектов нужен только преподавателю. Не передаём его проверяющей
// модели или MCP. Для макета не нужен драйвер ACE.
pub fn preview(core: &Core, ext: &str, bytes: &[u8]) -> Json {
    let mut db = read_db(core, ext, bytes, &Json::Null, true).unwrap_or_else(|error| {
        Json::obj()
            .with("kind", "access")
            .with("read_error", error)
            .with("tables", Json::arr())
            .with("queries", Json::arr())
            .with("relations", Json::arr())
    });
    // Каталог самодостаточен и при отсутствии ACE. Данные нужны только
    // просмотрщику: не отправляем их на проверку, модели или MCP.
    match jet::catalog(bytes) {
        Ok(catalog) => {
            for (key, names) in [("forms", catalog.forms), ("reports", catalog.reports)] {
                if !names.is_empty() || db.get(key).is_null() {
                    db.set(key, names);
                }
            }
        }
        Err(err) => db.set("layout_error", err),
    }
    db
}

// Только по явному выбору объекта в карточке. Работаем с исходными
// байтами, не запускаем Access или повторное чтение через DAO.
pub fn object_layout(bytes: &[u8], object: &Json) -> Result<Json, String> {
    let report = match object.get("kind").as_str() {
        Some("forms") => false,
        Some("reports") => true,
        _ => return Err("Выберите форму или отчёт Access".into()),
    };
    let name = object
        .get("name")
        .as_str()
        .ok_or("Не указано имя объекта")?;
    let blob = jet::blob(bytes, report, name)?;
    layout::parse(&blob, report).map_err(String::from)
}

fn read_db(
    core: &Core,
    ext: &str,
    bytes: &[u8],
    cfg: &Json,
    preview: bool,
) -> Result<Json, String> {
    validate(cfg)?;
    if !cfg!(windows) || !matches!(ext, "accdb" | "mdb") {
        return Err("Для чтения таблиц, связей и запросов нужны Windows и Microsoft Access Database Engine x64".into());
    }
    let dir = std::env::temp_dir().join(format!(
        "proverka-db-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let dir = Scratch(dir);
    let name = format!("work.{ext}");
    fs::write(dir.0.join(&name), bytes).map_err(|e| e.to_string())?;
    let mut job = Json::obj()
        .with("file", name)
        .with("phase", "meta")
        .with("preview", preview)
        .with("mode", "access");
    let meta = powershell(&dir, &job)?;
    let names = meta.get("local").str_list();
    let plan = query_plan(cfg, &names);
    let sql = plan
        .iter()
        .filter_map(|s| s.as_ref().ok().cloned())
        .collect::<Vec<_>>();
    job.set("local", names);
    job.set("queries", meta.get("queries").clone());
    job.set("links", meta.get("links").clone());
    job.set("phase", "data");
    job.set("sql", sql);
    let python = || -> Result<Json, String> {
        let mut cmd = Command::new(subject_runtime::installed_python(core)?);
        fs::write(dir.0.join("job.json"), job.to_string()).map_err(|e| e.to_string())?;
        fs::write(
            dir.0.join("runner.py"),
            include_bytes!("../../../tools/subject/runner.py"),
        )
        .map_err(|e| e.to_string())?;
        cmd.current_dir(&dir.0).args(["-I", "-B", "runner.py"]);
        let file = dir.0.join("result.json");
        hub::process(&mut cmd, 20, move |_, mut out| {
            std::io::copy(&mut out, &mut std::io::sink()).map_err(|e| e.to_string())?;
            if fs::metadata(&file).map_err(|e| e.to_string())?.len() > 32 << 20 {
                return Err("Слишком большой ответ Access".into());
            }
            let r = json::parse(&fs::read_to_string(file).map_err(|e| e.to_string())?)?;
            if r.get("tables").is_null() {
                return Err("Нет данных ODBC".into());
            }
            Ok(r)
        })
    };
    let mut db = match python() {
        Ok(r) if r.get("tables").as_arr().len() == meta.get("local").as_arr().len() => r,
        _ => powershell(&dir, &job)?,
    };
    let results = merge_answers(&plan, db.get("results"));
    db.set("results", results);
    db.set("queries", meta.get("queries").clone());
    if preview {
        db.set("forms", meta.get("forms").clone());
        db.set("reports", meta.get("reports").clone());
    }
    db.set("relations", relations(db.get("links")));
    db.remove("links");
    db.set("kind", "access");
    Ok(db)
}
fn relations(links: &Json) -> Vec<Json> {
    links
        .as_arr()
        .iter()
        .filter_map(|row| {
            let [a, b, c, d, flags] = row.as_arr() else {
                return None;
            };
            if [a, c]
                .iter()
                .any(|s| s.str_or("").to_lowercase().starts_with("msys"))
            {
                return None;
            }
            let bits = flags.i64_or(0);
            Some(
                Json::obj()
                    .with("from", format!("{}.{}", a.str_or(""), b.str_or("")))
                    .with("to", format!("{}.{}", c.str_or(""), d.str_or("")))
                    .with("type", if bits & 1 != 0 { "1:1" } else { "1:N" })
                    .with("integrity", bits & 2 == 0),
            )
        })
        .collect()
}
fn datatype(t: &str) -> String {
    let t = t.to_uppercase();
    match t.split('(').next().unwrap_or("").trim() {
        "VARCHAR" | "WVARCHAR" | "CHAR" | "SHORT TEXT" | "ТЕКСТОВЫЙ" => "TEXT",
        "AUTOINCREMENT" | "COUNTER" | "INTEGER" | "INT" | "LONG INTEGER" | "СЧЕТЧИК"
        | "СЧЁТЧИК" => "LONG",
        "YESNO" | "BOOLEAN" => "BIT",
        "SMALLINT" => "SHORT",
        "REAL" => "SINGLE",
        "TIMESTAMP" | "DATE" => "DATETIME",
        "LONGCHAR" | "LONGVARCHAR" => "MEMO",
        s => s,
    }
    .into()
}
fn same(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Num(x), Json::Num(y)) => (x - y).abs() < 1e-8,
        (Json::Arr(x), Json::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(m, n)| same(m, n))
        }
        _ => a == b,
    }
}
pub fn check(db: &Json, cfg: &Json) -> Json {
    let mut rows = Json::arr();
    let mut add = |msg: String, ok: Option<bool>| {
        rows.push(Json::obj().with("message", msg).with(
            "status",
            match ok {
                Some(true) => "pass",
                Some(false) => "fail",
                None => "review",
            },
        ))
    };
    let named =
        |obj: &Json, name: &str| obj.get("name").str_or("").to_lowercase() == name.to_lowercase();
    for (name, fields) in cfg.get("tables").as_obj() {
        let t = db.get("tables").as_arr().iter().find(|t| named(t, name));
        add(format!("Таблица {name}"), Some(t.is_some()));
        if let Some(t) = t {
            for (field, ty) in fields.as_obj() {
                let typ = ty.str_or("");
                let ok = t.get("fields").as_arr().iter().any(|f| {
                    named(f, field)
                        && (typ.is_empty() || datatype(&typ) == datatype(&f.get("type").str_or("")))
                });
                add(format!("{name}.{field} · {typ}"), Some(ok));
            }
        }
    }
    for r in cfg.get("relations").as_arr() {
        let ok = db.get("relations").as_arr().iter().any(|l| {
            r.as_obj()
                .iter()
                .all(|(k, v)| v.str_or("").to_lowercase() == l.get(k).str_or("").to_lowercase())
        });
        add(
            format!(
                "Связь {} → {}",
                r.get("from").str_or(""),
                r.get("to").str_or("")
            ),
            Some(ok),
        )
    }
    for (i, q) in cfg.get("queries").as_arr().iter().enumerate() {
        let expected = q.get("expected");
        let answer = db.get("results").as_arr().get(i).unwrap_or(&Json::Null);
        let ok = if let Json::Arr(a) = answer {
            if a.len() > 1000 {
                None
            } else if matches!(expected, Json::Arr(_)) {
                Some(same(answer, expected))
            } else {
                Some(a.len() == 1 && a[0].as_arr().len() == 1 && same(&a[0].as_arr()[0], expected))
            }
        } else {
            None
        };
        add(
            format!(
                "Контрольный SELECT №{} {}",
                i + 1,
                answer.get("error").str_or("")
            ),
            ok,
        )
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_select_only() {
        let tables = vec!["Заказы".to_owned()];
        assert!(sql_check("SELECT Count(*) FROM [Заказы];", Some(&tables)).is_ok());
        for s in [
            "SELECT * INTO y FROM x",
            "SELECT Shell('x') FROM Заказы",
            "select * from [linked]",
            "SELECT * FROM Заказы; DELETE FROM Заказы",
            "SELECT * FROM Заказы IN 'file'",
        ] {
            assert!(sql_check(s, Some(&tables)).is_err())
        }
    }
    #[test]
    fn missing_table_does_not_shift_results() {
        let cfg =
            json::parse(r#"{"queries":[{"sql":"SELECT * FROM A"},{"sql":"SELECT * FROM B"}]}"#)
                .unwrap();
        let plan = query_plan(&cfg, &["B".into()]);
        let rows = merge_answers(&plan, &json::parse("[[[42]]]").unwrap());
        assert!(rows[0].get("error").str_or("").contains("таблица"));
        assert_eq!(rows[1].to_string(), "[[42]]");
    }
    #[test]
    fn schema_and_results() {
        let mut db=json::parse(r#"{"tables":[{"name":"A","fields":[{"name":"id","type":"COUNTER"}]}],"results":[[[3]],[["да"]],[[1],[2]]] }"#).unwrap();
        db.set(
            "relations",
            relations(&json::parse(r#"[["A","id","B","a",0]]"#).unwrap()),
        );
        let cfg=json::parse(r#"{"tables":{"A":{"id":"LONG"}},"relations":[{"from":"A.id","to":"B.a","integrity":true,"type":"1:N"}],"queries":[{"expected":3},{"expected":"да"},{"expected":[[1],[2]]},{"expected":1}]}"#).unwrap();
        let r = check(&db, &cfg);
        assert_eq!(r.as_arr().len(), 7);
        assert!(r.as_arr()[..6]
            .iter()
            .all(|x| x.get("status").str_or("") == "pass"));
        assert_eq!(r.as_arr()[6].get("status").str_or(""), "review");
    }
}

#[cfg(all(test, not(windows)))]
#[test]
fn preview_without_ace_does_not_change_grading() {
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pv-access-view-{}", std::process::id()));
    let core = Core::new(
        dir.clone(),
        Arc::new(super::http::StdHttp),
        Arc::new(|_, _| {}),
    );
    let path = dir.join("База.accdb");
    fs::write(&path, b"fixture").unwrap();
    let data = super::api::dispatch(
        &core,
        "doc_view",
        &Json::obj()
            .with("path", path.to_string_lossy().to_string())
            .to_string(),
    )
    .unwrap();
    let model = json::parse(&data).unwrap();
    assert_eq!(model.get("kind").str_or(""), "access");
    assert!(!model.get("editable").bool_or(true));
    assert!(model.get("read_error").as_str().is_some());
    assert!(read(&core, "accdb", b"fixture", &Json::Null).is_err());
    fs::remove_dir_all(dir).unwrap();
}
