//! Тестовый стенд ядра «Проверка заданий» (только std).
//!   devserver check <папка_заданий> <папка_работ>   — разбор и автоматические проверки
//!   devserver serve [порт] [папка_ui]                — интерфейс в браузере (http://127.0.0.1:порт)
//!   devserver mcp                                    — MCP-сервер по stdio

#[path = "../../../src-tauri/src/engine/mod.rs"]
mod engine;
/// Only the native desktop host may opt into running student programs.
#[cfg(feature="journal-crash-test")]
fn journal_storage_full_fixture(d:&std::path::Path)->bool{d.join(".qa-full").is_file()}
#[cfg(not(feature="journal-crash-test"))]
fn journal_storage_full_fixture(_: &std::path::Path) -> bool { false }
const NATIVE_DESKTOP_HOST: bool = false;
#[cfg(feature="journal-crash-test")]
fn journal_storage_fault(dir:&std::path::Path, at:&str) {
    if std::fs::read_to_string(dir.join(".crash-armed")).ok().as_deref().map(str::trim)==Some(at) {
        std::fs::write(dir.join(".crash-ready"),at).expect("fixture barrier");
        loop { std::thread::park(); }
    }
}
#[cfg(not(feature="journal-crash-test"))]
fn journal_storage_fault(_: &std::path::Path, _: &str) {}
#[cfg(all(test, not(feature = "journal-only")))]
#[path = "../../../src-tauri/src/chat_mic_permission.rs"]
mod chat_mic_permission;

use engine::core::Core;
use engine::json::Json;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};

type Queue = Arc<(Mutex<Vec<Json>>, Condvar)>;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("serve");
    let queue: Queue = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
    let q2 = queue.clone();
    let quiet = mode == "mcp";
    let emitter: engine::core::Emitter = Arc::new(move |ev: &str, payload: String| {
        if quiet {
            return;
        }
        let (m, cv) = &*q2;
        let mut v = m.lock().unwrap_or_else(|e| e.into_inner());
        v.push(Json::obj().with("event", ev).with("payload", payload));
        if v.len() > 5000 {
            v.drain(0..1000);
        }
        cv.notify_all();
    });
    let data_dir = std::env::var("PROVERKA_DATA").map(std::path::PathBuf::from).unwrap_or_else(|_| engine::core::default_data_dir());
    engine::diagnostics::install(&data_dir);
    let core = Core::new(data_dir, Arc::new(engine::http::StdHttp), emitter);
    match mode {
        #[cfg(not(feature = "journal-only"))]
        "check" => check(&core, &args[2], &args[3]),
        #[cfg(feature = "journal-only")]
        "check" | "mcp" => std::process::exit(2),
        #[cfg(not(feature = "journal-only"))]
        "mcp" => engine::mcp::run_stdio(core),
        _ => {
            let port = args.get(2).cloned().unwrap_or_else(|| "8765".into());
            let ui = args.get(3).cloned().unwrap_or_else(|| "ui".into());
            serve(core, &port, &ui, queue);
        }
    }
}

#[cfg(not(feature = "journal-only"))]
fn check(core: &Arc<Core>, tasks: &str, works: &str) {
    core.add_tasks(&[tasks.to_string()], None, "");
    core.add_works(&[works.to_string()], None, "");
    core.compute_plagiarism();
    let st = core.state_json();
    println!("{}", st.get("sets").pretty());
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    for w in &ws.works {
        let sc = core.scan(&ws, w);
        println!("\n=== {}/{} | вариант: имя={:?} текст={:?} → {:?}, по содержанию {:?} ({:.2}), слов {}, заданий {}, скрытых {}",
            w.group, w.name, sc.variant_in_name, sc.variant_in_text, sc.variant_used, sc.best_match_variant, sc.best_match_score, sc.word_count, sc.task_headings, w.hidden.len());
        for e in &sc.evidence {
            println!("   [{}] {} :: {}", e.weight, e.what, e.snippet.chars().take(140).collect::<String>());
        }
        for (n, s) in core.plag_for(&ws, &w.id) {
            println!("   [plag] {} {:.0}%", n, s * 100.0);
        }
    }
}

const MAX_HEADERS: u64 = 16 * 1024;
const MAX_BODY: usize = 32 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 32;

struct Server {
    core: Arc<Core>,
    ui: PathBuf,
    authority: String,
    token: String,
    queue: Queue,
}

fn serve(core: Arc<Core>, port: &str, ui: &str, queue: Queue) {
    let l = TcpListener::bind(format!("127.0.0.1:{}", port)).expect("bind");
    let authority = l.local_addr().expect("local_addr").to_string();
    let ui = Path::new(ui).canonicalize().expect("папка интерфейса");
    let server = Arc::new(Server { core, ui, authority, token: engine::crypto::to_code(&engine::crypto::random(32).expect("системный генератор случайных чисел")), queue });
    eprintln!("devserver: http://{}  (ui: {})", server.authority, server.ui.display());
    for mut stream in l.incoming().flatten() {
        if stream.set_read_timeout(Some(Duration::from_secs(10))).is_err()
            || stream.set_write_timeout(Some(Duration::from_secs(5))).is_err()
        {
            continue;
        }
        if Arc::strong_count(&server) > MAX_CONNECTIONS {
            let _ = error(&mut stream, "503 Service Unavailable", "Слишком много соединений");
            continue;
        }
        let server = Arc::clone(&server);
        std::thread::spawn(move || {
            let _ = handle(stream, &server);
        });
    }
}

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
}

fn read_request(reader: &mut impl BufRead) -> Result<Request, &'static str> {
    let mut head = reader.take(MAX_HEADERS);
    let mut line = String::new();
    head.read_line(&mut line).map_err(|_| "Не удалось прочитать запрос")?;
    let fields: Vec<&str> = line.split_ascii_whitespace().collect();
    let [method, target, "HTTP/1.1"] = fields.as_slice() else {
        return Err("Неверная строка запроса");
    };
    if !target.starts_with('/') || target.starts_with("//") {
        return Err("Недопустимый адрес запроса");
    }
    let path = target.split('?').next().unwrap_or_default().to_string();
    let method = method.to_string();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        let n = head.read_line(&mut line).map_err(|_| "Не удалось прочитать заголовки")?;
        if n == 0 || !line.ends_with("\r\n") {
            return Err("Обрезанные или слишком большие заголовки");
        }
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.split_once(':').ok_or("Недопустимый заголовок")?;
        if key.is_empty() || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || headers.insert(key.to_ascii_lowercase(), value.trim().to_string()).is_some()
        {
            return Err("Недопустимый или повторный заголовок");
        }
    }
    Ok(Request { method, path, headers })
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn from_origin(&self, authority: &str) -> bool {
        self.header("host") == Some(authority)
            && self.header("origin").is_none_or(|origin| origin == format!("http://{}", authority))
    }

    fn authorized(&self, token: &str) -> bool {
        self.header("x-proverka-session") == Some(token)
    }

    fn body_length(&self) -> Result<usize, (&'static str, &'static str)> {
        if self.header("transfer-encoding").is_some() {
            return Err(("400 Bad Request", "Неподдерживаемый способ передачи"));
        }
        let len = self.header("content-length").unwrap_or("0").parse::<usize>()
            .map_err(|_| ("400 Bad Request", "Неверный размер запроса"))?;
        if len > MAX_BODY {
            return Err(("413 Content Too Large", "Слишком большой запрос"));
        }
        Ok(len)
    }
}

fn handle(mut stream: TcpStream, server: &Server) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let request = match read_request(&mut reader) {
        Ok(request) => request,
        Err(message) => return error(&mut stream, "400 Bad Request", message),
    };
    if !request.from_origin(&server.authority) {
        return error(&mut stream, "403 Forbidden", "Запрос пришёл с другого адреса");
    }
    let len = match request.body_length() {
        Ok(len) => len,
        Err((status, message)) => return error(&mut stream, status, message),
    };
    if request.method == "GET" && len != 0 {
        return error(&mut stream, "400 Bad Request", "GET не принимает тело запроса");
    }
    if request.method == "GET" && request.path == "/dev-session" {
        if request.header("x-proverka-client") != Some("devserver") {
            return error(&mut stream, "403 Forbidden", "Сеанс запрашивается из интерфейса стенда");
        }
        let json = Json::obj().with("token", server.token.as_str()).to_string();
        return respond(&mut stream, "200 OK", "application/json", json.as_bytes());
    }
    if request.path.starts_with("/api/") || request.path == "/events" {
        if !request.authorized(&server.token) {
            return error(&mut stream, "403 Forbidden", "Нет ключа сеанса стенда");
        }
        if request.path == "/events" && request.method == "GET" {
            let (m, cv) = &*server.queue;
            let mut queue = m.lock().unwrap_or_else(|e| e.into_inner());
            if queue.is_empty() {
                queue = cv.wait_timeout(queue, Duration::from_secs(20)).unwrap_or_else(|e| e.into_inner()).0;
            }
            let items = std::mem::take(&mut *queue);
            drop(queue);
            return respond(&mut stream, "200 OK", "application/json", Json::Arr(items).to_string().as_bytes());
        }
        if let Some(method) = request.path.strip_prefix("/api/").filter(|_| request.method == "POST") {
            if request.header("content-type").and_then(|v| v.split(';').next()).map(str::trim) != Some("application/json") {
                return error(&mut stream, "415 Unsupported Media Type", "Ожидается application/json");
            }
            let mut body = Vec::new();
            if reader.take(len as u64).read_to_end(&mut body)? != len {
                return error(&mut stream, "400 Bad Request", "Тело запроса обрезано");
            }
            let Ok(body) = std::str::from_utf8(&body) else {
                return error(&mut stream, "400 Bad Request", "Ожидается UTF-8");
            };
            return match engine::api::dispatch(&server.core, method, body) {
                Ok(json) => respond(&mut stream, "200 OK", "application/json", json.as_bytes()),
                Err(message) => error(&mut stream, "400 Bad Request", &message),
            };
        }
        return error(&mut stream, "405 Method Not Allowed", "Метод запроса не поддерживается");
    }
    if request.method != "GET" {
        return error(&mut stream, "405 Method Not Allowed", "Метод запроса не поддерживается");
    }
    let Some(path) = static_path(&server.ui, &request.path) else {
        return error(&mut stream, "404 Not Found", "Файл не найден");
    };
    let ctype = match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    match std::fs::read(path) {
        Ok(bytes) => respond(&mut stream, "200 OK", ctype, &bytes),
        Err(_) => error(&mut stream, "404 Not Found", "Файл не найден"),
    }
}

fn error(stream: &mut impl Write, status: &str, message: &str) -> io::Result<()> {
    let json = Json::obj().with("error", message).to_string();
    respond(stream, status, "application/json", json.as_bytes())
}

fn respond(stream: &mut impl Write, status: &str, ctype: &str, bytes: &[u8]) -> io::Result<()> {
    write!(stream, "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n", status, ctype, bytes.len())?;
    stream.write_all(bytes)
}

fn static_path(root: &Path, path: &str) -> Option<PathBuf> {
    let rel = path.strip_prefix('/')?;
    let decoded = percent_decode(if rel.is_empty() { "index.html" } else { rel })?;
    let relative = engine::zip::relative_path(&decoded)?;
    let file = root.join(relative).canonicalize().ok()?;
    (file.starts_with(root) && file.is_file()).then_some(file)
}

fn percent_decode(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = s.as_bytes().iter();
    while let Some(&b) = bytes.next() {
        if b == b'%' {
            let hi = char::from(*bytes.next()?).to_digit(16)?;
            let lo = char::from(*bytes.next()?).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_bmp(color: u8) -> Vec<u8> {
        // Настоящий BMP 64×64, по три байта на пиксель без выравнивающего хвоста.
        let mut bytes = vec![0; 54];
        bytes[..2].copy_from_slice(b"BM");
        for (offset, value) in [(2, 54 + 64 * 64 * 3u32), (10, 54), (14, 40), (18, 64), (22, 64)] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[26] = 1;
        bytes[28] = 24;
        bytes.resize(54 + 64 * 64 * 3, color);
        bytes
    }

    #[test]
    fn embedded_image_preview_respects_vault_format_and_original() {
        use engine::{api, http::StdHttp, json, vault, zip::ZipWriter};
        use std::fs;
        let dir = std::env::temp_dir().join(format!("pv-preview-{}", std::process::id()));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        vault::enable_in(&dir).unwrap();
        let original = fixture_bmp(42);
        let mut archive = ZipWriter::new();
        archive.add_str("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Задание</w:t></w:r></w:p></w:body></w:document>");
        archive.add("word/media/image10.bmp", &fixture_bmp(193));
        // Расширение в документе ошибочное, формат определяется по байтам.
        archive.add("word/media/image2.png", &original);
        let path = dir.join("Лесовиков — рисунки.docx");
        fs::write(&path, archive.finish()).unwrap();
        core.add_works(&[path.to_string_lossy().into_owned()], None, "");
        let (id, page) = {
            let ws = core.ws.lock().unwrap();
            let work = &ws.works[0];
            assert_eq!(work.pages.len(), 2);
            (work.id.clone(), work.pages[0].clone())
        };
        let request = |index: i32, preview: bool| {
            let args = Json::obj().with("id", &id).with("page", index).with("preview", preview);
            api::dispatch(&core, "work_image", &args.to_string()).and_then(|s| json::parse(&s))
        };
        let decode = |r: &Json| api::b64_decode(r.get("src").as_str().unwrap().strip_prefix("data:image/bmp;base64,").unwrap());
        assert!(vault::is_sealed(&fs::read(&page.file).unwrap()));
        assert_eq!(decode(&request(0, true).unwrap()), original);
        assert_eq!(decode(&request(1, true).unwrap()), fixture_bmp(193));
        assert!(request(-1, true).is_err() && request(2, false).is_err());
        fs::remove_file(&page.file).unwrap();
        assert_eq!(decode(&request(0, true).unwrap()), original);
        vault::write(&core.transcript_cache(page.hash), "Рисунок первый").unwrap();
        let small = fixture_bmp(87);
        core.set_page_image(&mut core.ws.lock().unwrap().works[0], 0, Some(&small));
        let preview = request(0, true).unwrap();
        assert_eq!(decode(&preview), small);
        assert!(preview.get("transcript").is_null());
        let full = request(0, false).unwrap();
        assert_eq!(decode(&full), original);
        assert_eq!(full.get("transcript").as_str(), Some("Рисунок первый"));
        assert_eq!(full.get("path").as_str(), Some(page.file.as_str()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn photos_and_pdf_scans_use_the_same_data_urls() {
        use engine::{api, docview, http::StdHttp};
        use std::fs;
        let dir = std::env::temp_dir().join(format!("pv-scans-{}", std::process::id()));
        let core = Core::new(dir.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let path = dir.join("Страница 1.jpg");
        let photo = api::b64_decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=");
        fs::write(&path, &photo).unwrap();
        core.add_works(&[path.to_string_lossy().into_owned()], None, "");
        let id = core.ws.lock().unwrap().works[0].id.clone();
        let expected = format!("data:image/png;base64,{}", api::b64(&photo));
        assert_eq!(core.work_image(&id, 0, true).unwrap().get("src").str_or(""), expected);
        assert_eq!(docview::model("Страница.jpg", &photo).unwrap().get("src").str_or(""), expected);
        assert!(docview::model("повреждено.jpg", b"no image").is_err());
        assert!(core.work_image("missing", 0, false).is_err());
        let pdf = dir.join("Скан.pdf");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        core.add_works(&[pdf.to_string_lossy().into_owned()], None, "");
        let scan_id = {
            let mut ws = core.ws.lock().unwrap();
            let scan = ws.works.iter_mut().find(|w| w.path == pdf.to_string_lossy()).unwrap();
            core.set_pdf_pages(scan, &[photo]);
            scan.id.clone()
        };
        let page = core.work_image(&scan_id, 0, false).unwrap();
        assert_eq!(page.get("src").str_or(""), expected);
        assert_ne!(page.get("path").str_or(""), pdf.to_string_lossy());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn winpython_paths_after_unpacking() {
        use engine::subject_runtime::find_python;
        use std::fs;
        let root = std::env::temp_dir().join(format!("pv-python-{}", std::process::id()));
        let stage = root.join("subject-modules/тестовая версия");
        fs::create_dir_all(stage.join("Lib/venv/scripts/nt")).unwrap();
        fs::write(stage.join("Lib/venv/scripts/nt/python.exe"), []).unwrap();
        fs::write(root.join("python.exe"), []).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, stage.join("redirect")).unwrap();
        assert!(find_python(&stage).unwrap_err().contains("python.exe"));
        for path in ["WPy64-313180/python/python.exe", "python-3.13/Python.EXE", "python.exe"] {
            let exe = stage.join(path);
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::write(&exe, []).unwrap();
            assert_eq!(find_python(&stage).unwrap(), exe);
            fs::remove_file(exe).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn proverka_roundtrip_with_and_without_package_code() {
        use engine::{api, http::StdHttp, json, vault};
        use std::fs;
        let root = std::env::temp_dir().join(format!("pv-roundtrip-{}", std::process::id()));
        let core = |name: &str| Core::new(root.join(name), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let source = core("from");
        source.settings.lock().unwrap().set("theme", "fixture");
        let call = |core: &Arc<Core>, method: &str, data: &Json| {
            api::dispatch(core, method, &data.to_string()).and_then(|text| json::parse(&text))
        };
        let path = root.join("пакет.proverka");
        let file = Json::obj().with("path", path.to_string_lossy().to_string());
        for (i, (vault_on, choice, keys, encrypted)) in [
            (false, None, false, false),
            (false, Some(true), false, true),
            (false, Some(false), true, true),
            (true, None, false, true),
            (true, Some(false), false, false),
        ].into_iter().enumerate() {
            if vault_on && !source.data_dir.join("vault.json").exists() {
                vault::enable_in(&source.data_dir).unwrap();
            }
            let target = core(&format!("to-{i}"));
            let mut parts = Json::obj().with("keys", keys);
            if let Some(choice) = choice { parts.set("encrypt", choice); }
            let mut request = file.clone().with("parts", parts);
            let result = call(&source, "export_all", &request).unwrap();
            assert_eq!(result.get("encrypted").as_bool(), Some(encrypted));
            let bytes = fs::read(&path).unwrap();
            let code = result.get("package_code").str_or("");
            if encrypted {
                assert!(bytes.starts_with(b"PVP2"));
                assert!(!code.is_empty());
                assert_eq!(call(&target, "import_inspect", &request).unwrap_err(), "PACK_CODE");
                request.set("code", "wrong");
                assert!(call(&target, "import_all", &request).unwrap_err().starts_with("PACK_CODE:"));
                request.set("code", code);
            } else {
                assert!(bytes.starts_with(b"PK\x03\x04"));
                assert!(code.is_empty());
                request.set("key_file", "missing.pvkey");
            }
            call(&target, "import_inspect", &request).unwrap();
            call(&target, "import_all", &request).unwrap();
            assert_eq!(target.settings().get("theme").as_str(), Some("fixture"));
        }
        for broken in [b"PVP1".as_slice(), b"PACK_CODE"] {
            fs::write(&path, broken).unwrap();
            assert!(!call(&source, "import_inspect", &file).unwrap_err().starts_with("PACK_CODE"));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn remove_one_scoped_set_and_restore_checks() {
        use engine::{api, http::StdHttp};
        let root = std::env::temp_dir().join(format!("pv-set-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        for (file, scope) in [("ПР2.txt", "А"), ("ПР2 Ответы.txt", "А"),
                              ("ПР2 Пример.txt", "А"), ("ПР2 Доп.txt", "Б")] {
            let path = root.join(file);
            std::fs::write(&path, format!("Вариант 1\nЗадание по теме {file}")).unwrap();
            core.add_tasks(&[path.to_string_lossy().to_string()], None, scope);
        }
        let work = root.join("Лесовиков.txt");
        std::fs::write(&work, "Ответ").unwrap();
        core.add_works(&[work.to_string_lossy().to_string()], None, "А");
        let maps = ["learning_links", "set_subjects", "rubrics", "subject_checks"];
        {
            let mut s = core.settings.lock().unwrap();
            for key in maps {
                s.set(key, Json::obj().with("ПР2@А", "первый").with("ПР2@Б", "второй"));
            }
            s.set("learning_catalogs", Json::obj().with("Предмет", Json::arr()));
        }
        core.try_save_settings().unwrap();
        let remove = r#"{"kind":"set","id":"ПР2@А"}"#;
        api::dispatch(&core, "remove", remove).unwrap();
        {
            let ws = core.ws.lock().unwrap();
            assert_eq!(ws.tasks.len(), 1);
            assert_eq!(ws.sets[0].id, "ПР2@Б");
            assert_eq!(ws.works.len(), 1);
        }
        for key in maps {
            assert!(core.settings().get(key).get("ПР2@А").is_null());
            assert_eq!(core.settings().get(key).get("ПР2@Б").str_or(""), "второй");
        }
        assert!(!core.settings().get("learning_catalogs").get("Предмет").is_null());
        assert!(api::dispatch(&core, "remove", remove).is_err());
        api::dispatch(&core, "undo", "{}").unwrap();
        assert_eq!(core.ws.lock().unwrap().tasks.len(), 4);
        for key in maps {
            assert_eq!(core.settings().get(key).get("ПР2@А").str_or(""), "первый");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn curriculum_cloud_masks_contacts_and_limits_section() {
        use engine::{api, http::{HttpClient, HttpResponse}};
        struct Cloud;
        impl HttpClient for Cloud {
            fn request(&self, _: &str, _: &str, _: &[(String,String)], body: Option<&str>, _: u64) -> Result<HttpResponse,String> {
                let body = body.unwrap();
                assert!(body.contains("ОПК-6") && body.contains("study-test"));
                assert!(!body.contains("test@example.org") && !body.contains("Объем дисциплины"));
                Ok(HttpResponse { status: 200, body: r#"{"choices":[{"message":{"content":"{\"items\":[{\"code\":\"ОПК-6\"}]}"}}]}"#.into() })
            }
        }
        let root = std::env::temp_dir().join(format!("pv-rpd-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(Cloud), Arc::new(|_, _| {}));
        {
            let mut st = core.settings.lock().unwrap();
            st.set("active_provider", "example");
            st.set("providers", vec![Json::obj().with("kind","openai").with("id","example").with("model","study-test")]);
        }
        let payload = Json::obj().with("text", "1. Перечень планируемых результатов обучения по дисциплине\nОПК-6. Знает основы теории баз данных и проектирования таблиц. test@example.org\n2. Объем дисциплины");
        let result = api::dispatch(&core, "learning_parse", &payload.to_string()).unwrap();
        assert!(result.contains("ОПК-6") && result.contains("test@example.org"));
        assert!(api::dispatch(&core, "learning_parse", &payload.with("model","other").to_string()).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn learning_without_points_and_bulk_undo() {
        use engine::{api, http::StdHttp, json, mcp::McpClient};
        let root = std::env::temp_dir().join(format!("pv-learning-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let assignment = root.join("ПР1.txt");
        std::fs::write(&assignment, "Вариант 1\nЗадание 1. Рассчитайте сумму чисел.").unwrap();
        core.add_tasks(&[assignment.to_string_lossy().into_owned()], None, "");
        for (name, group) in [("Громобоева", "Т-1"), ("Лесовиков", "Т-2")] {
            let path = root.join(format!("{name} Вариант 1.txt"));
            std::fs::write(&path, format!("Вариант 1\nОтвет {name}")).unwrap();
            core.add_works(&[path.to_string_lossy().into_owned()], None, group);
        }
        let call = |method: &str, p: Json| api::dispatch(&core, method, &p.to_string()).and_then(|v| json::parse(&v));
        let (set, id) = {
            let ws = core.ws.lock().unwrap();
            (ws.sets[0].id.clone(), ws.works[0].id.clone())
        };
        let request = Json::obj().with("set", &set).with("subject", "Математика");
        call("set_subject", request.clone()).unwrap();
        call(
            "learning_save",
            request
                .clone()
                .with(
                    "items",
                    vec![Json::obj().with("code", "ОК 01").with("description", "Счёт")],
                )
                .with("selected", vec!["ОК 01".to_string()]),
        )
        .unwrap();
        let items = vec![Json::obj().with("name", "Расчёт").with("max", 5)];
        call(
            "rubric_set",
            request.with("rubric", Json::obj().with("enabled", false).with("items", items)),
        )
        .unwrap();
        let client = McpClient::for_work(core.clone(), "тест", &id);
        let crit = client.call("get_grading_criteria", Json::obj()).unwrap().str_or("");
        assert!(crit.contains("Счёт") && !crit.contains("Поставь баллы по каждому критерию"));
        let args = Json::obj()
            .with("work_id", &id)
            .with("grade", 4)
            .with("rubric", vec![Json::obj().with("name", "Расчёт").with("points", 0)]);
        client.call("submit_grade", args).unwrap();
        {
            let ws = core.ws.lock().unwrap();
            let o = &ws.outcomes[&id];
            assert_eq!(o.final_grade(), Some(4.0));
            assert!(o.llm.get("rubric").is_null());
        }
        let filter = Json::obj()
            .with("group", "Т-1")
            .with("task", set)
            .with("selected", vec![id.clone()]);
        let removed = Json::obj().with("filter", filter);
        let ids = call("filter_works", removed.clone()).unwrap().get("ids").str_list();
        assert_eq!(ids, vec![id.clone()]);
        assert!(call("filter_works", Json::obj().with("filter", Json::obj())).is_err());
        assert!(call("remove", removed.clone().with("ids", Json::arr())).is_err());
        call("remove", removed.with("ids", ids)).unwrap();
        assert_eq!(core.ws.lock().unwrap().works.len(), 1);
        call("undo", Json::obj()).unwrap();
        assert_eq!(core.ws.lock().unwrap().works.len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn local_mcp_plugin_protocol_and_grade() {
        use engine::{api, http::StdHttp, json, mcp::McpClient};
        let root = std::env::temp_dir().join(format!("pv-plugin-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let script = root.join("mock.sh");
        std::fs::write(&script,r#"set -eu
read -r init
case "$init" in *initialize*) ;; *) exit 1 ;; esac
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}'
read -r ack
case "$ack" in *notifications/initialized*) ;; *) exit 1 ;; esac
read -r req
test "$TEST_VAR" = "sql"
case "$req" in
 *tools/list*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"sql"}]}}';;
 *tools/call*sql*SELECT*reference*42*) echo '{"jsonrpc":"2.0","id":2,"result":{"structuredContent":{"status":"fail","diagnostics":"wrong result"}}}';;
 *) exit 1;;
esac"#).unwrap();
        let call = |method: &str, p: Json| api::dispatch(&core, method, &p.to_string()).and_then(|v| json::parse(&v));
        let server = Json::obj()
            .with("name", "local")
            .with("command", "/bin/sh")
            .with("args", vec![script.to_string_lossy().to_string()])
            .with("env", Json::obj().with("TEST_VAR", "sql"))
            .with("active", true);
        let draft = server.clone().with("active", false);
        let hello = call("mcp_probe", Json::obj().with("server", draft)).unwrap();
        assert_eq!(hello.get("protocol").str_or(""), "2025-06-18");
        assert!(call("mcp_local", Json::obj()).unwrap().as_arr().is_empty());
        call("mcp_local_save", Json::obj().with("servers", vec![server.clone()])).unwrap();
        assert_eq!(
            call("mcp_tools", Json::obj().with("name", "local")).unwrap().str_list(),
            vec!["sql"]
        );
        let task = root.join("ПР4.txt");
        std::fs::write(&task, "Задание. Выберите значение").unwrap();
        core.add_tasks(&[task.to_string_lossy().into_owned()], None, "");
        let work = root.join("Пряничков.txt");
        std::fs::write(&work, "SELECT 41").unwrap();
        core.add_works(&[work.to_string_lossy().into_owned()], None, "Т-1");
        let (id, set) = {
            let ws = core.ws.lock().unwrap();
            (ws.works[0].id.clone(), ws.sets[0].id.clone())
        };
        let conf = Json::obj().with(
            "mcp",
            Json::obj()
                .with("server", "local")
                .with("tool", "sql")
                .with("reference", 42),
        );
        call("subject_save", Json::obj().with("set", set).with("config", conf)).unwrap();
        let client = McpClient::for_work(core.clone(), "тест", &id);
        assert!(client
            .call("scan_work", Json::obj())
            .unwrap()
            .get("subject_checks")
            .str_or("")
            .contains("wrong result"));
        let r = client
            .call("submit_grade", Json::obj().with("work_id", &id).with("grade", 5))
            .unwrap();
        assert!(r.get("final_grade").f64_or(5.) < 5.);
        call(
            "mcp_local_save",
            Json::obj().with("servers", vec![server.with("active", false)]),
        )
        .unwrap();
        assert!(call("mcp_tools", Json::obj().with("name", "local")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn subject_checks_apply_on_submit_recalculation_and_recheck() {
        use engine::{api, http::StdHttp, mcp::McpClient, zip::ZipWriter};
        let root = std::env::temp_dir().join(format!("pv-subject-{}", std::process::id()));
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let assignment = root.join("ПР1.txt");
        std::fs::write(&assignment, "Вариант 1\nЗадание 1. Рассчитайте сумму чисел.").unwrap();
        core.add_tasks(&[assignment.to_string_lossy().into_owned()], None, "");
        let mut book = ZipWriter::new();
        book.add_str("xl/workbook.xml", r#"<workbook><sheets><sheet name="Расчёт" r:id="r1"/></sheets></workbook>"#);
        book.add_str("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="r1" Target="worksheets/sheet1.xml"/></Relationships>"#);
        book.add_str("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1">
            <c r="A1"><v>1</v></c><c r="B1"><v>2</v></c>
            <c r="C1"><f>A1+B1</f><v>999</v></c></row></sheetData></worksheet>"#);
        let path = root.join("Лесовиков Вариант 1.xlsx");
        let bytes = book.finish();
        std::fs::write(&path, &bytes).unwrap();
        core.add_works(&[path.to_string_lossy().into_owned()], None, "Т-1");
        let (set, id) = {
            let ws = core.ws.lock().unwrap();
            (ws.sets[0].id.clone(), ws.works[0].id.clone())
        };
        let save = |line: &str| {
            let p = Json::obj().with("set", set.clone()).with("variant", "1")
                .with("config", Json::obj().with("excel", line));
            api::dispatch(&core, "subject_save", &p.to_string()).unwrap();
        };
        let submit = |client: &McpClient| {
            // Самоотчёт модели не может подменить результат локального теста.
            let fake = Json::obj().with("code", Json::obj().with("passed", 0).with("failed", 1));
            let args = Json::obj().with("work_id", id.clone()).with("grade", 5).with("subject_check", fake);
            client.call("submit_grade", args).unwrap().get("final_grade").as_f64().unwrap()
        };
        save("A1=4; B1=5 -> C1=9");
        let client = McpClient::for_work(core.clone(), "тест", &id);
        assert!(client.call("scan_work", Json::obj()).unwrap().get("subject_checks").str_or("").contains("получено 9"));
        assert_eq!(submit(&client), 5.0);
        let fingerprint = || {
            let ws = core.ws.lock().unwrap();
            core.fingerprint(&ws, &ws.works[0])
        };
        let old = fingerprint();
        save("A1=4; B1=5 -> C1=999");
        assert_ne!(old, fingerprint());
        assert_eq!(submit(&McpClient::for_work(core.clone(), "тест", &id)), 4.0);
        assert_eq!(std::fs::read(path).unwrap(), bytes);

        // Заглушка раннера вместо запуска интерпретатора при тестировании ядра.
        let checks = engine::json::parse(r#"{"code":{"passed":1,"failed":3,"signals":[]}}"#).unwrap();
        let client = McpClient::with_checks(core.clone(), "тест", &id, checks);
        assert_eq!(submit(&client), 3.5);
        core.refinalize(&id).unwrap();
        assert_eq!(core.ws.lock().unwrap().outcomes[&id].grade, Some(3.5));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn request_checks_origin_session_and_resource_limits() {
        let authority = "127.0.0.1:8765";
        let input = b"POST /api/state HTTP/1.1\r\nHost: 127.0.0.1:8765\r\nOrigin: http://127.0.0.1:8765\r\nX-Proverka-Session: test\r\nContent-Length: 2\r\n\r\n{}";
        let mut reader = &input[..];
        let mut request = read_request(&mut reader).unwrap();
        assert_eq!(reader, b"{}");
        assert!(request.from_origin(authority));
        assert!(request.authorized("test"));
        assert!(!request.authorized("different-session"));
        assert_eq!(request.body_length().unwrap(), 2);

        request.headers.insert("origin".into(), "http://example.test".into());
        assert!(!request.from_origin(authority));
        request.headers.remove("origin");
        assert!(!request.from_origin("127.0.0.1:8790"));
        request.headers.insert("content-length".into(), (MAX_BODY + 1).to_string());
        assert_eq!(request.body_length().unwrap_err().0, "413 Content Too Large");
        let oversized = format!("GET / HTTP/1.1\r\nHost: {}\r\nX-Long: {}\r\n\r\n", authority, "a".repeat(MAX_HEADERS as usize));
        assert!(read_request(&mut oversized.as_bytes()).is_err());
    }

    #[test]
    fn static_files_are_served_from_the_ui_directory() {
        let base = std::env::temp_dir().join(format!("pv-dev-paths-{}", std::process::id()));
        let root = base.join("ui");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("index.html"), "fixture").unwrap();
        std::fs::write(base.join("outside.txt"), "fixture").unwrap();
        let root = root.canonicalize().unwrap();
        assert!(static_path(&root, "/").unwrap().ends_with("index.html"));
        assert!(static_path(&root, "/missing.txt").is_none());
        assert!(engine::zip::relative_path("../outside.txt").is_none());
        assert_eq!(percent_decode("Office%20preview.js").unwrap(), "Office preview.js");
        assert!(percent_decode("broken%").is_none());
        std::fs::remove_dir_all(base).unwrap();
    }
}
