//! Жизненный цикл единственного WebView чата.
use super::*;

pub(super) fn current(shell: &Shell, id: u64) -> Result<(), String> {
    if id == 0
        || shell.generation.load(Ordering::Acquire) != id
        || shell.closing.load(Ordering::Acquire)
    {
        Err("Сеанс диалога закрыт".into())
    } else {
        Ok(())
    }
}
pub(super) fn visible(chat: &Webview, shell: &Shell) -> bool {
    let host = chat.window();
    shell.presented.load(Ordering::Acquire)
        && shell.showing.load(Ordering::Acquire)
        && host.is_visible().unwrap_or(false)
        && !host.is_minimized().unwrap_or(true)
}
pub(super) fn raw_generation(request: &tauri::ipc::Request<'_>) -> u64 {
    request
        .headers()
        .get("x-chat-generation")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}
// Права принадлежат WebView, не окну-хозяину. Переносится существующая страница:
// нет перезагрузки, передачи ключей, вложений или черновика между окнами.
pub(super) fn present(chat: &Webview, dock: bool, shell: &Shell) -> Result<(), String> {
    let app = chat.app_handle();
    let main = app.get_webview("main").ok_or("Нет главного интерфейса")?;
    let floating = app.get_window(FLOAT).ok_or("Нет окна диалога")?;
    let host = if dock {
        main.window()
    } else {
        floating.clone()
    };
    let old = chat.window();
    if old.label() == host.label() && visible(chat, shell) {
        host.set_focus().map_err(|e| e.to_string())?;
        return chat.set_focus().map_err(|e| e.to_string());
    }
    shell.capture_epoch.fetch_add(1, Ordering::AcqRel);
    shell.presented.store(false, Ordering::Release);
    shell.showing.store(false, Ordering::Release);
    shell.mic_gate.lock().unwrap().lock().unwrap().clear();
    let result = (|| -> tauri::Result<()> {
        if old.label() != host.label() {
            chat.reparent(&host)?;
        }
        chat.set_position(PhysicalPosition::new(0, 0))?;
        chat.set_size(host.inner_size()?)?;
        chat.set_auto_resize(true)?;
        if dock {
            floating.hide()?;
            main.hide()?;
        } else {
            main.show()?;
        }
        host.unminimize()?;
        host.show()?;
        chat.show()?;
        host.set_focus()?;
        chat.set_focus()?;
        Ok(())
    })();
    if let Err(e) = result {
        // Если платформе не удалось перенести представление, оставляем приложение доступным.
        // Wry после неудачного reparent может снять child из списка. Повторять перенос
        // такого объекта нельзя: полностью закрываем его и создаём новый лишь по кнопке.
        destroy_locked(app, shell);
        let _ = main.set_focus();
        let _ = app.emit_to("main", "assistant_shell_error", "{}");
        return Err(format!("Не удалось изменить расположение чата: {e}"));
    }
    shell.host_main.store(dock, Ordering::Release);
    shell.presented.store(true, Ordering::Release);
    shell.showing.store(true, Ordering::Release);
    Ok(())
}
pub(super) fn resume_main(chat: &Webview, shell: &Shell) -> Result<(), String> {
    let app = chat.app_handle();
    shell.capture_epoch.fetch_add(1, Ordering::AcqRel);
    shell.presented.store(false, Ordering::Release);
    shell.showing.store(false, Ordering::Release);
    shell.mic_gate.lock().unwrap().lock().unwrap().clear();
    chat.hide().map_err(|e| e.to_string())?;
    if let Some(main) = app.get_webview("main") {
        main.show().map_err(|e| e.to_string())?;
        let _ = main.window().set_focus();
        let _ = main.set_focus();
        let _ = app.emit_to("main", "assistant_returned", "{}");
    }
    Ok(())
}
// Callback GUI только меняет флаги: eval и reparent используют один внутренний
// mutex runtime-wry. Никогда не ждать этот mutex на GUI-потоке.
fn active_host(shell: &Shell, host: &str) -> bool {
    shell.presented.load(Ordering::Acquire)
        && (if shell.host_main.load(Ordering::Acquire) {
            "main"
        } else {
            FLOAT
        }) == host
}
fn schedule_hook(app: &AppHandle, shell: &Arc<Shell>, session: u64, closing: bool) {
    let app = app.clone();
    let shell = shell.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _p = shell.placement.lock().unwrap();
        if current(&shell, session).is_err() {
            return;
        }
        if let Some(chat) = app.get_webview(LABEL) {
            if closing {
                if chat.window().label() == FLOAT {
                    let _ = chat.eval("window.PvChatHost?.close()");
                }
            } else {
                let _ = chat.eval("window.PvChatHost?.hidden()");
            }
        }
    });
}
pub(crate) fn host_hidden(app: &AppHandle, host: &str) {
    if let Some(s) = app.try_state::<Arc<Shell>>() {
        if !active_host(&s, host) {
            return;
        }
        s.capture_epoch.fetch_add(1, Ordering::AcqRel);
        s.showing.store(false, Ordering::Release);
        s.mic_gate.lock().unwrap().lock().unwrap().clear();
        schedule_hook(app, s.inner(), s.generation.load(Ordering::Acquire), false);
    }
}
pub(crate) fn request_close(app: &AppHandle) {
    if let Some(s) = app.try_state::<Arc<Shell>>() {
        if !active_host(&s, FLOAT) {
            return;
        }
        let id = s.generation.load(Ordering::Acquire);
        s.close_requested.store(id, Ordering::Release);
        schedule_hook(app, s.inner(), id, true);
    }
}
pub(crate) fn host_shown(app: &AppHandle, host: &str) {
    if let Some(s) = app.try_state::<Arc<Shell>>() {
        if active_host(&s, host) {
            s.showing.store(true, Ordering::Release);
        }
    }
}
pub(crate) fn host_focus_lost(app: &AppHandle, host: &str) {
    if let Some(s) = app.try_state::<Arc<Shell>>() {
        if active_host(&s, host) {
            s.mic_gate.lock().unwrap().lock().unwrap().lost_focus();
        }
    }
}
pub(super) fn destroy_locked(app: &AppHandle, shell: &Shell) {
    shell.generation.fetch_add(1, Ordering::AcqRel);
    shell.close_requested.store(0, Ordering::Release);
    shell.capture_epoch.fetch_add(1, Ordering::AcqRel);
    shell.presented.store(false, Ordering::Release);
    shell.showing.store(false, Ordering::Release);
    shell.contexts.lock().unwrap().clear();
    shell.drop_paths.lock().unwrap().clear();
    *shell.import_path.lock().unwrap() = None;
    shell.mic_gate.lock().unwrap().lock().unwrap().clear();
    engine::chat::invalidate(&app.state::<Arc<Core>>());
    if let Some(chat) = app.get_webview(LABEL) {
        let _ = chat.close();
    }
    if let Some(float) = app.get_window(FLOAT) {
        let _ = float.destroy();
    }
    if let Some(main) = app.get_webview("main") {
        let _ = main.show();
    }
}

// Из callback главного потока только ставим запрет и планируем завершение. Не ждём
// placement на UI-потоке: reparent/create на рабочем потоке могут ждать этот же UI.
pub(crate) fn shutdown_main(app: AppHandle) {
    let shell = app.state::<Arc<Shell>>().inner().clone();
    if shell.closing.swap(true, Ordering::AcqRel) {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _p = shell.placement.lock().unwrap();
        destroy_locked(&app, &shell);
        if let Some(main) = app.get_window("main") {
            let _ = main.destroy();
        }
    });
}
