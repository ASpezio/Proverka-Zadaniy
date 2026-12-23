use crate::engine::{
    self,
    core::Core,
    json::{self, Json},
};
use std::{
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

#[cfg_attr(not(windows), allow(dead_code))]
#[path = "chat_mic_permission.rs"]
mod mic_permission;
#[cfg(windows)]
use mic_permission::{trusted_origin, Decision};
use mic_permission::{mic_action, Gate, Preference};

// Store only a DPAPI-protected fixed marker in the *local application* profile,
// outside the journal/transfer/backup database. Neither audio nor device IDs go here.
fn mic_preference_path(window: &WebviewWindow) -> Result<std::path::PathBuf, String> {
    window
        .path()
        .app_local_data_dir()
        .map(|p| p.join("chat-microphone-v1.dpapi"))
        .map_err(|_| "Недоступны локальные настройки микрофона".into())
}
fn mic_preference(window: &WebviewWindow) -> Preference {
    use std::io::Read;
    if !cfg!(windows) {
        return Preference::Ask;
    }
    let Ok(path) = mic_preference_path(window) else {
        return Preference::Ask;
    };
    let Ok(file) = std::fs::File::open(path) else {
        return Preference::Ask;
    };
    let mut blob = Vec::new();
    if file.take(8193).read_to_end(&mut blob).is_err() || blob.len() > 8192 {
        return Preference::Ask;
    }
    match engine::crypto::unprotect_key(&blob).as_deref() {
        Some(b"pv.chat.microphone:pending:v1") => Preference::Pending,
        Some(b"pv.chat.microphone:granted:v1") => Preference::Remembered,
        _ => Preference::Ask,
    }
}
fn save_mic_preference(window: &WebviewWindow, pref: Preference) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Сохранение разрешения доступно в приложении Windows".into());
    }
    let path = mic_preference_path(window)?;
    if pref == Preference::Ask {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Не удалось удалить сохранённое разрешение".into()),
        };
    }
    let marker: &[u8] = if pref == Preference::Pending {
        b"pv.chat.microphone:pending:v1"
    } else {
        b"pv.chat.microphone:granted:v1"
    };
    let protected =
        engine::crypto::protect_key(marker).ok_or("Windows не удалось защитить настройку")?;
    std::fs::create_dir_all(path.parent().ok_or("Нет папки настроек")?)
        .and_then(|_| std::fs::write(path, protected))
        .map_err(|_| "Не удалось сохранить разрешение микрофона".into())
}

const LABEL: &str = "assistant-chat";
const METHODS: &[&str] = &[
    "chat_history_new",
    "chat_history_get",
    "chat_history_list",
    "chat_history_rename",
    "chat_history_fork",
    "chat_history_delete",
    "chat_history_clear",
    "chat_prefs_get",
    "chat_send_trust_reset",
    "chat_prefs_set",
    "chat_stt_get",
    "chat_stt_set",
    "chat_entities_search",
    "chat_attach_remove",
    "chat_attachment_preview",
    "chat_attachment_pdf_text",
    "chat_prepare_send",
    "chat_send",
    "chat_cancel",
    "chat_run_get",
    "chat_action_confirm",
    "chat_action_edit",
    "chat_action_from_message",
    "chat_plan_cancel",
    "chat_action_reject",
];
#[derive(Default)]
pub struct Shell {
    opening: Mutex<bool>,
    contexts: Mutex<Vec<Json>>,
    theme: Mutex<Json>,
    drop_paths: Mutex<Vec<String>>,
    mic_gate: Mutex<Arc<Mutex<Gate>>>,
    // One readiness token per WebView. A delayed callback from an old window cannot arm a new one.
    mic_ready: Mutex<Arc<AtomicU8>>,
    stt_busy: Mutex<bool>,
    import_path: Mutex<Option<String>>,
}
fn access(core: &Core) -> Result<(), String> {
    if !core.checking_enabled() {
        return Err("Чат недоступен в режиме журнала".into());
    }
    if engine::vault::is_locked() {
        return Err("Данные заблокированы".into());
    }
    Ok(())
}
fn from(window: &WebviewWindow, label: &str) -> Result<(), String> {
    if window.label() != label {
        return Err("Команда недоступна в этом окне".into());
    }
    let url = window.url().map_err(|e| e.to_string())?;
    let trusted = local_origin(&url);
    if !trusted || (label == LABEL && url.path() != "/chat.html") {
        return Err("Недоверенная страница".into());
    }
    Ok(())
}
fn local_origin(url: &tauri::Url) -> bool {
    url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && ((matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost"))
            || (url.scheme() == "tauri" && url.host_str() == Some("localhost")))
}
fn local_page(url: &tauri::Url) -> bool {
    local_origin(url) && url.path() == "/chat.html"
}

#[tauri::command]
pub async fn chat_open(
    window: WebviewWindow,
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    shell: State<'_, Arc<Shell>>,
    context: String,
) -> Result<(), String> {
    from(&window, "main")?;
    access(&core)?;
    let c = json::parse(&context)?;
    let mode = c.get("mode").str_or("global");
    let section = c.get("section").str_or("");
    if !matches!(mode.as_str(), "global" | "prepare" | "review")
        || !matches!(section.as_str(), "" | "history" | "stt")
        || context.len() > 16_384
    {
        return Err("Недопустимый контекст".into());
    }
    {
        let mut q = shell.contexts.lock().unwrap();
        if q.len() >= 8 {
            q.remove(0);
        }
        q.push(c);
    }
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    {
        let mut flag = shell.opening.lock().unwrap();
        if *flag {
            return Ok(());
        }
        *flag = true;
    }
    let builder = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("chat.html".into()))
        .title("Проверка заданий — Диалог с ИИ")
        .inner_size(900., 720.)
        .min_inner_size(420., 440.)
        .center()
        .visible(false)
        .on_navigation(local_page)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
    // The same opt-in surface as the primary Windows window. Normal skins paint
    // an opaque background; Liquid Glass can now expose the desktop underneath.
    #[cfg(windows)]
    let builder = builder.transparent(true);
    let built = builder.build();
    *shell.opening.lock().unwrap() = false;
    let w = built.map_err(|e| e.to_string())?;
    if let Err(e) = access(&core) {
        let _ = w.destroy();
        return Err(e);
    }
    let ready = Arc::new(AtomicU8::new(0));
    // Bind the permit to this particular WebView, not just its reusable label.
    let gate = Arc::new(Mutex::new(Gate::default()));
    *shell.mic_gate.lock().unwrap() = gate.clone();
    let on_focus = gate.clone();
    w.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Focused(false) | tauri::WindowEvent::Destroyed) {
            if let Ok(mut g) = on_focus.lock() { g.lost_focus(); }
        }
    });
    *shell.mic_ready.lock().unwrap() = ready.clone();
    #[cfg(windows)]
    {
        mic_handler(&w, gate, ready.clone(), core.inner().clone());
        // A callback that never executes is also a registration failure.
        let watchdog = ready.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(8));
            let _ = watchdog.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire);
        });
    }
    #[cfg(not(windows))]
    ready.store(2, Ordering::Release);
    let owner = app.clone();
    w.on_webview_event(move |event| {
        if let tauri::WebviewEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
            let state = owner.state::<Arc<Shell>>();
            let mut list = state.drop_paths.lock().unwrap();
            list.clear();
            list.extend(
                paths
                    .iter()
                    .take(24)
                    .filter(|p| p.is_file())
                    .map(|p| p.to_string_lossy().to_string()),
            );
        }
    });
    let _ = w.show();
    let _ = w.set_focus();
    Ok(())
}

#[cfg(windows)]
fn mic_handler(
    window: &WebviewWindow,
    permit: Arc<Mutex<Gate>>,
    ready: Arc<AtomicU8>,
    core: Arc<Core>,
) {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, PermissionRequestedEventHandler};
    use windows::core::Interface;
    let callback_ready = ready.clone();
    // with_webview schedules work on the UI thread; it does not prove that the COM handler was installed.
    // The UI can keep using text while waiting; only the callback is allowed to mark the microphone ready.
    let queued = window.with_webview(move |platform| unsafe {
        let installed = if let Ok(view) = platform.controller().CoreWebView2() {
            let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    // Default-deny even if retrieving type or origin fails below.
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    // Older WebViews that cannot promise no profile persistence stay denied.
                    args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?
                        .SetSavesInProfile(false)?;
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND(0);
                    args.PermissionKind(&mut kind)?;
                    let mut uri = windows::core::PWSTR::null();
                    args.Uri(&mut uri)?;
                    let origin = webview2_com::take_pwstr(uri);
                    if access(&core).is_ok() {
                        // Wry IPC and choosing a speech mode can consume Chromium's
                        // transient user gesture. The verified control arms before
                        // getUserMedia; native focus loss cancels that one-shot.
                        let decision = permit
                            .lock()
                            .map(|mut g| {
                                g.request(
                                    Instant::now(),
                                    kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
                                    trusted_origin(&origin),
                                )
                            })
                            .unwrap_or(Decision::Deny);
                        match decision {
                            Decision::Deny => (),
                            Decision::Prompt => {
                                args.SetState(COREWEBVIEW2_PERMISSION_STATE_DEFAULT)?
                            }
                            // Only THIS permission event. Windows/user policy and device availability still apply.
                            Decision::AllowOnce => {
                                args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?
                            }
                        }
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            view.add_PermissionRequested(&handler, &mut token).is_ok()
        } else {
            false
        };
        let _ = callback_ready.compare_exchange(
            0,
            if installed { 1 } else { 2 },
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    });
    if queued.is_err() {
        ready.store(2, Ordering::Release);
    }
}

#[tauri::command]
pub fn chat_theme(
    window: WebviewWindow,
    shell: State<'_, Arc<Shell>>,
    theme: String,
) -> Result<(), String> {
    from(&window, "main")?;
    if theme.len() > 12000 {
        return Err("Слишком большая тема".into());
    }
    *shell.theme.lock().unwrap() = json::parse(&theme)?;
    Ok(())
}

// A whitelist rather than the profile: provider keys and unrelated student
// settings must never enter the chat's secondary webview.
fn chat_sound_settings(core: &Core) -> Json {
    let st = core.settings();
    let mut result = Json::obj();
    for key in ["sound", "sound_volume", "sound_pack", "sound_scheme", "sound_events", "sound_bindings", "sound_library"] {
        let v = st.get(key);
        if !matches!(v, Json::Null) { result.set(key, v.clone()); }
    }
    result
}

#[tauri::command]
pub async fn chat_bridge(
    window: WebviewWindow,
    core: State<'_, Arc<Core>>,
    shell: State<'_, Arc<Shell>>,
    method: String,
    payload: String,
) -> Result<String, String> {
    from(&window, LABEL)?;
    if method == "close" {
        engine::chat::invalidate(&core);
        shell.contexts.lock().unwrap().clear();
        shell.drop_paths.lock().unwrap().clear();
        *shell.import_path.lock().unwrap() = None;
        shell.mic_gate.lock().unwrap().lock().unwrap().clear();
        window.destroy().map_err(|e| e.to_string())?;
        return Ok("{}".into());
    }
    access(&core)?;
    if payload.len() > 1024 * 1024 {
        return Err("Слишком большой запрос чата".into());
    }
    let p = json::parse(&payload)?;
    if method == "shell" {
        return Ok(Json::obj()
            .with(
                "contexts",
                Json::Arr(std::mem::take(&mut *shell.contexts.lock().unwrap())),
            )
            .with("theme", shell.theme.lock().unwrap().clone())
            .with("sound", chat_sound_settings(&core))
            .with("has_drop", !shell.drop_paths.lock().unwrap().is_empty())
            .with(
                "mic_state",
                shell.mic_ready.lock().unwrap().load(Ordering::Acquire) as i64,
            )
            .to_string());
    }
    if method == "chat_sound_settings" {
        return Ok(chat_sound_settings(&core).to_string());
    }
    if method == "sound_read" {
        // Only current sound bindings used by the chat. No generic settings,
        // filesystem paths, uploaded data or sound generation are exposed.
        let event = p.get("event").str_or("");
        let ext = p.get("ext").str_or("");
        let st = core.settings();
        if !matches!(event.as_str(), "batch" | "error")
            || !matches!(ext.as_str(), "wav" | "mp3" | "ogg")
            || st.get("sound_bindings").get(&event).str_or("") != format!("file:{ext}")
        {
            return Err("Звук не назначен текущему событию".into());
        }
        let sound = Json::obj().with("event", event).with("ext", ext);
        return engine::api::dispatch(core.inner(), "sound_read", &sound.to_string());
    }
    if method == "theme_font" {
        // This read-only endpoint accepts a role, never a caller-selected file.
        // Return only an imported font currently selected in the main window.
        use std::{fs, io::Read, path::Path};
        let settings = core.settings();
        let field = match p.get("role").str_or("").as_str() {
            "ui" => "font_ui",
            "head" => "font_head",
            _ => return Err("Неизвестное назначение шрифта".into()),
        };
        let name = settings.get(field).str_or("");
        let file = settings
            .get("custom_fonts")
            .as_arr()
            .iter()
            .find(|f| !name.is_empty() && f.get("id").str_or("") == name)
            .map(|f| f.get("file").str_or(""))
            .unwrap_or_default();
        let ext = Path::new(&file)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if file.is_empty()
            || file.contains(['/', '\\', ':'])
            || file.contains("..")
            || !matches!(ext.as_str(), "woff" | "woff2" | "ttf" | "otf")
        {
            return Err("Шрифт не выбран".into());
        }
        let dir = fs::canonicalize(core.data_dir.join("fonts")).map_err(|e| e.to_string())?;
        let path = dir.join(file);
        if !fs::symlink_metadata(&path)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_file()
            || fs::canonicalize(&path).map_err(|e| e.to_string())?.parent() != Some(dir.as_path())
        {
            return Err("Недоступный шрифт".into());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(25_000_001)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() || bytes.len() > 25_000_000 {
            return Err("Неверный размер шрифта".into());
        }
        return Ok(Json::obj()
            .with("name", name)
            .with("b64", engine::api::b64(&bytes))
            .to_string());
    }
    if method == "mic_permission_get" {
        let pref = mic_preference(&window);
        return Ok(Json::obj()
            .with("remember", pref != Preference::Ask)
            .with("granted", pref == Preference::Remembered)
            .to_string());
    }
    if method == "mic_permission_set" {
        let remember = p
            .get("remember")
            .as_bool()
            .ok_or("Не указан режим разрешения микрофона")?;
        let owner = shell.mic_gate.lock().unwrap();
        let mut gate = owner.lock().unwrap();
        gate.clear();
        // A checkbox alone is not consent from Windows. Only mic_acquired can promote Pending.
        if !remember {
            save_mic_preference(&window, Preference::Ask)?;
        } else if mic_preference(&window) == Preference::Ask {
            save_mic_preference(&window, Preference::Pending)?;
        }
        return Ok("{}".into());
    }
    if method == "mic_acquired" {
        let id =
            u32::try_from(p.get("ticket").i64_or(-1)).map_err(|_| "Нет запроса к микрофону")?;
        let owner = shell.mic_gate.lock().unwrap();
        let mut gate = owner.lock().unwrap();
        if gate.acquired(id, Instant::now()) && mic_preference(&window) == Preference::Pending {
            save_mic_preference(&window, Preference::Remembered)?;
        }
        return Ok("{}".into());
    }
    if method == "mic_arm" {
        if shell.mic_ready.lock().unwrap().load(Ordering::Acquire) != 1 {
            return Err("Микрофон недоступен: не удалось установить защиту WebView2".into());
        }
        let owner = shell.mic_gate.lock().unwrap().clone();
        let epoch = owner.lock().unwrap().focus_epoch();
        if !mic_action(&p.get("action").str_or(""))
            || !window.is_visible().unwrap_or(false)
            || !window.is_focused().unwrap_or(false)
        {
            return Err("Нажмите микрофон в активном окне диалога".into());
        }
        let mut gate = owner.lock().unwrap();
        if gate.focus_epoch() != epoch {
            return Err("Окно потеряло фокус: нажмите микрофон ещё раз".into());
        }
        let id = gate.arm(mic_preference(&window), Instant::now());
        return Ok(Json::obj().with("ticket", i64::from(id)).to_string());
    }
    let core = core.inner().clone();
    if method == "confirm_import" {
        let path = shell
            .import_path
            .lock()
            .unwrap()
            .take()
            .ok_or("Сначала выберите файл истории")?;
        let p = Json::obj()
            .with("path", path)
            .with("confirmed", p.get("confirmed").clone())
            .with("mode", p.get("mode").clone())
            .with("preview_token", p.get("preview_token").clone());
        return tauri::async_runtime::spawn_blocking(move || {
            engine::chat::dispatch(&core, "chat_import_apply", &p.to_string())
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    if method == "pick_files"
        || method == "take_drop"
        || method == "pick_export"
        || method == "pick_import"
    {
        let paths = if method == "take_drop" {
            std::mem::take(&mut *shell.drop_paths.lock().unwrap())
        } else if method == "pick_export" {
            let ext = p.get("format").str_or("md");
            if !matches!(ext.as_str(), "json" | "md" | "docx") {
                return Err("Неизвестный формат".into());
            }
            let picker = window
                .dialog()
                .file()
                .set_title("Сохранить диалог")
                .set_file_name(format!("Диалог.{ext}"))
                .add_filter(&ext, &[ext.as_str()]);
            tauri::async_runtime::spawn_blocking(move || picker.blocking_save_file())
                .await
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter_map(|x| x.into_path().ok())
                .map(|x| x.to_string_lossy().to_string())
                .collect()
        } else {
            let picker = window
                .dialog()
                .file()
                .set_title(if method == "pick_import" {
                    "Выберите архив истории"
                } else {
                    "Прикрепить файлы к диалогу"
                });
            let single = method == "pick_import";
            tauri::async_runtime::spawn_blocking(move || {
                if single {
                    picker.blocking_pick_file().into_iter().collect()
                } else {
                    picker.blocking_pick_files().unwrap_or_default()
                }
            })
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter_map(|x| x.into_path().ok())
            .map(|x| x.to_string_lossy().to_string())
            .collect()
        };
        if paths.is_empty() {
            return Ok("{}".into());
        }
        access(&core)?;
        let (m, p) = if method == "pick_export" {
            (
                "chat_export",
                Json::obj()
                    .with("thread_id", p.get("thread_id").clone())
                    .with("format", p.get("format").clone())
                    .with("include_files", p.get("include_files").clone())
                    .with("path", paths[0].as_str()),
            )
        } else if method == "pick_import" {
            // Path held on the native side until a distinct confirmation.
            let query = Json::obj().with("path", paths[0].as_str()).to_string();
            let r = tauri::async_runtime::spawn_blocking(move || {
                engine::chat::dispatch(&core, "chat_import_preview", &query)
            })
            .await
            .map_err(|e| e.to_string())??;
            *shell.import_path.lock().unwrap() = Some(paths[0].clone());
            return Ok(r);
        } else {
            (
                "chat_attach",
                Json::obj()
                    .with("thread_id", p.get("thread_id").clone())
                    .with("paths", paths),
            )
        };
        return tauri::async_runtime::spawn_blocking(move || {
            engine::chat::dispatch(&core, m, &p.to_string())
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    if !METHODS.contains(&method.as_str()) {
        return Err("Команда не входит в API чата".into());
    }
    tauri::async_runtime::spawn_blocking(move || engine::chat::dispatch(&core, &method, &payload))
        .await
        .map_err(|e| e.to_string())?
}

// Raw binary IPC: no multi-megabyte JSON/base64 in the transport.
// Credentials are supplied per recording rather than being persisted in WebView storage.
#[tauri::command]
pub async fn chat_transcribe(
    window: WebviewWindow,
    core: State<'_, Arc<Core>>,
    shell: State<'_, Arc<Shell>>,
    request: tauri::ipc::Request<'_>,
) -> Result<String, String> {
    from(&window, LABEL)?;
    access(&core)?;
    if shell.mic_ready.lock().unwrap().load(Ordering::Acquire) != 1 {
        return Err("Микрофон недоступен".into());
    }
    let body = match request.body() {
        tauri::ipc::InvokeBody::Raw(b) if b.len() <= 10 * 1024 * 1024 => b.clone(),
        _ => return Err("Ожидается аудиофайл до 10 МиБ".into()),
    };
    let get = |key: &str| {
        request
            .headers()
            .get(key)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let settings = core.settings();
    let stt = settings.get("chat_stt");
    let endpoint = stt.get("url").str_or("");
    let model = stt.get("model").str_or("");
    let key = stt.get("api_key").str_or("");
    if stt.get("mode").str_or("api") != "api"
        || endpoint != get("x-stt-url")
        || model != get("x-stt-model")
    {
        return Err("Настройки диктовки изменились: повторите запись".into());
    }
    let mime = get("x-stt-mime");
    let consent = get("x-stt-consent") == "yes";
    if body.is_empty() || body.len() > 10 * 1024 * 1024 {
        return Err("Аудиозапись пуста или превышает 10 МиБ".into());
    }
    let Some((scheme, host, _)) = engine::llm::http_origin(&endpoint) else {
        return Err("Некорректный адрес распознавания".into());
    };
    let loopback = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !loopback && (!consent || scheme != "https") {
        return Err("Внешнее распознавание требует HTTPS и отдельного согласия".into());
    }
    if model.is_empty()
        || model.len() > 256
        || model.contains(['\r', '\n'])
        || key.len() > 8192
        || endpoint.len() > 2048
        || !endpoint.ends_with("/audio/transcriptions")
    {
        return Err("Проверьте адрес и модель STT".into());
    }
    let ext = match mime.split(';').next().unwrap_or("") {
        "audio/webm" => "webm",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/ogg" => "ogg",
        "audio/mp4" => "m4a",
        _ => return Err("Неподдерживаемый тип аудио".into()),
    };
    {
        let mut b = shell.stt_busy.lock().unwrap();
        if *b {
            return Err("Распознавание уже выполняется".into());
        }
        *b = true;
    }
    let result=tauri::async_runtime::spawn_blocking(move || -> Result<String,String> {
        use std::{io::Read,time::{SystemTime,UNIX_EPOCH}};
        let boundary=format!("proverka-{:x}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
        let mut multipart=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.{ext}\"\r\nContent-Type: {}\r\n\r\n",mime.split(';').next().unwrap_or("")).into_bytes();
        multipart.extend_from_slice(&body); multipart.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let agent=ureq::AgentBuilder::new().redirects(0).timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(120)).try_proxy_from_env(!loopback).build();
        let mut url=endpoint;
        if url.starts_with("http://localhost:") {url=url.replacen("http://localhost:","http://127.0.0.1:",1);}
        let mut req=agent.post(&url).set("Content-Type",&format!("multipart/form-data; boundary={boundary}"));
        if !key.is_empty() { req=req.set("Authorization",&format!("Bearer {key}")); }
        let response=req.send_bytes(&multipart).map_err(|_|"Сервис распознавания недоступен или отверг аудиозапись")?;
        if !(200..300).contains(&response.status()) {return Err("Распознавание не удалось".into());}
        let mut text=String::new(); response.into_reader().take(1024*1024+1).read_to_string(&mut text).map_err(|_|"Некорректный ответ STT")?;
        if text.len()>1024*1024 {return Err("Ответ STT слишком велик".into());}
        let transcript=json::parse(&text)?.get("text").str_or("");
        Ok(Json::obj().with("text",transcript).to_string())
    }).await;
    *shell.stt_busy.lock().unwrap() = false;
    access(&core)?;
    result.map_err(|e| e.to_string())?
}

pub fn invalidate(app: &AppHandle, core: &Core) {
    if access(core).is_ok() {
        return;
    }
    if let Some(shell) = app.try_state::<Arc<Shell>>() {
        shell.contexts.lock().unwrap().clear();
        shell.drop_paths.lock().unwrap().clear();
        *shell.import_path.lock().unwrap() = None;
        shell.mic_gate.lock().unwrap().lock().unwrap().clear();
    }
    engine::chat::invalidate(core);
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.destroy();
    }
}

#[tauri::command]
pub async fn chat_paste_image(
    window: WebviewWindow,
    core: State<'_, Arc<Core>>,
    request: tauri::ipc::Request<'_>,
) -> Result<String, String> {
    from(&window, LABEL)?;
    access(&core)?;
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(b) if b.len() <= 8 * 1024 * 1024 => b.clone(),
        _ => return Err("Ожидается изображение до 8 МиБ".into()),
    };
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err("Изображение превышает 8 МиБ".into());
    }
    let id = request
        .headers()
        .get("x-thread-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Из буфера поддерживается PNG; другие файлы прикрепите скрепкой".into());
    }
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        access(&core)?;
        engine::chat::store::stage_image(&core, &id, &bytes).map(|j| j.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
