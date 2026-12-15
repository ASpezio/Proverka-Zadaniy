//! Обновление приложения из релизов GitHub (ASpezio/Proverka-Zadaniy):
//! проверить последнюю версию, скачать exe своей сборки и заменить им
//! установленный — после выхода из приложения его подменяет маленький скрипт PowerShell
//! и снова запускает приложение.

use super::core::{now_s, Core};
use super::json::{self, Json};

pub const REPO: &str = "ASpezio/Proverka-Zadaniy";
// Рабочее место в полной версии не меняет канал обновления. У автономной
// версии собственные файлы даже при установке под общим именем.
pub const EXE_ASSET: &str = if cfg!(feature = "journal-only") {
    "Proverka-Journal.exe"
} else if cfg!(feature = "checking-only") {
    "Proverka-Checking.exe"
} else {
    "ProverkaZadaniy.exe"
};
const SETUP_ASSET: &str = if cfg!(feature = "journal-only") {
    "Proverka-Journal-Setup.exe"
} else if cfg!(feature = "checking-only") {
    "Proverka-Checking-Setup.exe"
} else {
    "Proverka-Setup.exe"
};

fn compatible(bytes: &[u8]) -> bool {
    let marker = super::edition::MARKER.as_bytes();
    bytes.windows(marker.len()).any(|window| window == marker)
}

/// «1.10.2» > «1.9.9»; «v» в начале и хвосты вроде «-beta» не мешают.
pub fn newer(remote: &str, local: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim().trim_start_matches(['v', 'V']).split(|c: char| c == '.' || c == '-' || c == '+').take(3).map(|x| x.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)).collect()
    };
    let (mut a, mut b) = (parse(remote), parse(local));
    a.resize(3, 0);
    b.resize(3, 0);
    a > b
}

/// Нужно ли проверять при запуске: режим start — всегда, weekly — раз в 7 дней.
pub fn due(settings: &Json) -> bool {
    let u = settings.get("updates");
    match u.get("mode").str_or("start").as_str() {
        "start" => true,
        "weekly" => now_s().saturating_sub(u.get("last_check").f64_or(0.0) as u64) >= 7 * 86400,
        _ => false,
    }
}

/// Последний релиз на GitHub.
pub fn check(core: &Core) -> Result<Json, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", REPO);
    let h = vec![("User-Agent".to_string(), "proverka-zadaniy".to_string()), ("Accept".to_string(), "application/vnd.github+json".to_string())];
    let r = core.http.request("GET", &url, &h, None, 20).map_err(|e| format!("Не удалось связаться с GitHub: {}", e))?;
    if r.status == 404 {
        // 404 бывает в двух случаях: релизов ещё нет — или репозиторий закрыт (для приложения
        // закрытый репозиторий выглядит как несуществующий). Различаем по самому репозиторию.
        let repo = core.http.request("GET", &format!("https://api.github.com/repos/{}", REPO), &h, None, 20).map(|x| x.status).unwrap_or(0);
        let msg = if repo == 404 {
            "Не удалось открыть страницу релизов: репозиторий на GitHub закрыт (приватный) или удалён. Обновления работают только у открытого репозитория — или скачайте новую версию со страницы Releases вручную."
        } else {
            "В репозитории ещё нет опубликованных версий"
        };
        return Ok(Json::obj().with("available", false).with("current", env!("CARGO_PKG_VERSION")).with("message", msg).with("closed", repo == 404));
    }
    if !(200..300).contains(&r.status) {
        return Err(format!("GitHub ответил ошибкой {}", r.status));
    }
    let j = json::parse(&r.body).map_err(|_| "Непонятный ответ GitHub".to_string())?;
    let result = release_info(&j, env!("CARGO_PKG_VERSION"))?;
    // Публикация метаданных и загрузка EXE не атомарны. В этот момент
    // не сообщаем «уже последняя» и не откладываем следующую проверку на неделю.
    if result.get("pending").bool_or(false) {
        return Ok(result);
    }
    let checked = now_s();
    {
        let mut st = core.settings.lock().unwrap_or_else(|e| e.into_inner());
        let mut u = st.get("updates").clone();
        if u.is_null() {
            u = Json::obj();
        }
        u.set("last_check", checked);
        st.set("updates", u);
    }
    core.save_settings();
    Ok(result.with("last_check", checked))
}

fn release_info(j: &Json, cur: &str) -> Result<Json, String> {
    let tag = j.get("tag_name").str_or("");
    let version = tag.trim().trim_start_matches(['v', 'V']);
    if !version.starts_with(|c: char| c.is_ascii_digit()) {
        return Err("GitHub не вернул номер версии. Повторите проверку позже.".into());
    }
    let assets = j.get("assets").as_arr();
    let exe = assets.iter().find(|a| {
        a.get("name").str_or("") == EXE_ASSET && a.get("state").str_or("uploaded") == "uploaded"
            && a.get("size").i64_or(0) >= 500_000 && !a.get("browser_download_url").str_or("").is_empty()
    });
    if newer(&tag, cur) && exe.is_none() {
        return Ok(Json::obj().with("available", false).with("pending", true)
            .with("current", cur).with("version", version).with("page", j.get("html_url").str_or(""))
            .with("message", format!("Вышла версия {version}, но файл обновления пока недоступен. Повторите проверку позже.")));
    }
    // Для ручной установки также предлагаем только свою сборку.
    let setup = assets.iter().find(|a| {
        a.get("name").str_or("") == SETUP_ASSET && a.get("state").str_or("uploaded") == "uploaded"
            && !a.get("browser_download_url").str_or("").is_empty()
    });
    Ok(Json::obj()
        .with("available", newer(&tag, cur) && exe.is_some())
        .with("current", cur)
        .with("version", version)
        .with("name", j.get("name").str_or(&tag))
        .with("notes", j.get("body").str_or(""))
        .with("published", j.get("published_at").str_or(""))
        .with("page", j.get("html_url").str_or(""))
        .with("url", exe.map(|a| a.get("browser_download_url").str_or("")).unwrap_or_default())
        .with("size", exe.map(|a| a.get("size").f64_or(0.0)).unwrap_or(0.0))
        .with("digest", exe.map(|a| a.get("digest").str_or("")).unwrap_or_default())
        .with("setup_url", setup.map(|a| a.get("browser_download_url").str_or("")).unwrap_or_default()))
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Скачать новую версию и подготовить замену. Возвращает путь скрипта, который
/// нужно запустить сразу перед выходом из приложения.
pub fn download(core: &Core, url: &str, version: &str, expected_size: u64, digest: &str) -> Result<String, String> {
    if !url.starts_with("https://github.com/") && !url.starts_with("https://objects.githubusercontent.com/") {
        return Err("Обновление скачивается только с GitHub".into());
    }
    if !super::edition::FULL && (!url.starts_with(&format!("https://github.com/{REPO}/releases/download/"))
        || !url.ends_with(&format!("/{EXE_ASSET}"))) {
        return Err("Для этой сборки нужен другой файл обновления.".into());
    }
    let dir = core.data_dir.join("updates");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let new_exe = dir.join(EXE_ASSET);
    let last = std::sync::Mutex::new(std::time::Instant::now());
    core.http.download(url, &new_exe, &|got, total| {
        let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
        if l.elapsed().as_millis() > 250 || got == total {
            *l = std::time::Instant::now();
            (core.emit)("update_progress", Json::obj().with("got", got).with("total", total).to_string());
        }
    })?;
    let size = std::fs::metadata(&new_exe).map(|m| m.len()).unwrap_or(0);
    if size < 500_000 || size != expected_size {
        return Err("Размер файла не совпадает с данными релиза. Повторите проверку обновлений.".into());
    }
    let bytes = std::fs::read(&new_exe).map_err(|e| format!("Не удалось прочитать файл обновления: {e}"))?;
    if !compatible(&bytes) {
        return Err("Файл обновления не соответствует установленной сборке. Приложение не изменено.".into());
    }
    if !digest.is_empty() {
        let actual = format!("sha256:{}", super::vault::hex(&super::crypto::sha256(&bytes)));
        if !actual.eq_ignore_ascii_case(digest) {
            return Err("Контрольная сумма файла не совпадает с данными релиза. Обновление не установлено.".into());
        }
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let pid = std::process::id();
    // скрипт: дождаться выхода, заменить exe (старый — в .old на случай отката), обновить версию в «Приложениях», запустить
    let script = format!(
        "$ErrorActionPreference = 'SilentlyContinue'\r\n\
         $exe = {exe}\r\n$new = {new}\r\n\
         for ($i = 0; $i -lt 120 -and (Get-Process -Id {pid} -ErrorAction SilentlyContinue); $i++) {{ Start-Sleep -Milliseconds 500 }}\r\n\
         Start-Sleep -Milliseconds 400\r\n\
         Copy-Item -LiteralPath $exe -Destination ($exe + '.old') -Force\r\n\
         $ok = $false\r\n\
         for ($i = 0; $i -lt 20 -and -not $ok; $i++) {{ try {{ Copy-Item -LiteralPath $new -Destination $exe -Force -ErrorAction Stop; $ok = $true }} catch {{ Start-Sleep -Milliseconds 500 }} }}\r\n\
         if ($ok) {{\r\n  foreach ($k in @('HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ProverkaZadaniy', 'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ProverkaZadaniy')) {{ if (Test-Path $k) {{ Set-ItemProperty -Path $k -Name DisplayVersion -Value {ver} }} }}\r\n}}\r\n\
         # запуск через проводник — без прав администратора, даже если скрипт их получил\r\n\
         Start-Process -FilePath 'explorer.exe' -ArgumentList ('\"' + $exe + '\"')\r\n",
        exe = ps_quote(&exe.to_string_lossy()),
        new = ps_quote(&new_exe.to_string_lossy()),
        pid = pid,
        ver = ps_quote(version)
    );
    let sp = dir.join("apply.ps1");
    // UTF-8 с BOM — иначе PowerShell 5 исказит русские пути
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    std::fs::write(&sp, bytes).map_err(|e| e.to_string())?;
    Ok(sp.to_string_lossy().to_string())
}

/// Запустить скрипт замены и выйти из приложения.
pub fn apply_and_exit(core: &Core, script: &str) -> Result<(), String> {
    if std::path::Path::new(script) != core.data_dir.join("updates/apply.ps1")
        || !std::path::Path::new(script).is_file()
        || !std::fs::read(core.data_dir.join("updates").join(EXE_ASSET)).is_ok_and(|bytes| compatible(&bytes)) {
        return Err("Сначала скачайте обновление".into());
    }
    core.save_session();
    core.journal.lock().unwrap_or_else(|e| e.into_inner()).save()?;
    core.save_settings();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // программа стоит в Program Files (установка для всех): заменить файл можно только с правами администратора
        let writable = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("proverka-update-test.tmp")))
            .map(|t| {
                let ok = std::fs::write(&t, b"x").is_ok();
                let _ = std::fs::remove_file(&t);
                ok
            })
            .unwrap_or(true);
        if writable {
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File", script])
                .creation_flags(0x08000000)
                .spawn()
                .map_err(|e| format!("не удалось запустить обновление: {}", e))?;
        } else {
            let inner = format!("Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','\"{}\"'", script.replace('\'', "''"));
            let st = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-Command", &inner])
                .creation_flags(0x08000000)
                .status()
                .map_err(|e| format!("не удалось запустить обновление: {}", e))?;
            if !st.success() {
                return Err("Для обновления нужны права администратора: приложение установлено для всех пользователей. Подтвердите запрос Windows или скачайте установщик со страницы проекта.".into());
            }
        }
    }
    #[cfg(not(windows))]
    {
        return Err("Обновление поддерживается только в Windows".into());
    }
    #[cfg(windows)]
    {
        #[cfg(not(feature = "journal-only"))]
        super::llamacpp::stop_all();
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::process::exit(0);
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_uses_only_the_current_binary_and_setup() {
        let asset = |name: &str| Json::obj().with("name", name).with("state", "uploaded")
            .with("browser_download_url", format!("https://github.com/{name}")).with("size", 600_000);
        let info = |assets| release_info(&Json::obj().with("tag_name", "v2.2.5")
            .with("assets", Json::Arr(assets)), "2.2.4").unwrap();
        let mut files: Vec<_> = [
            "Proverka-Setup.exe", "Proverka-Checking-Setup.exe", "Proverka-Journal-Setup.exe",
            "ProverkaZadaniy.exe", "Proverka-Checking.exe", "Proverka-Journal.exe",
        ].into_iter().filter(|n| ![SETUP_ASSET, EXE_ASSET].contains(n)).map(asset).collect();
        assert!(info(files.clone()).get("pending").bool_or(false));
        files.push(asset(EXE_ASSET));
        assert_eq!(info(files.clone()).get("setup_url").as_str(), Some(""));
        files.push(asset(SETUP_ASSET).with("state", "starter"));
        assert_eq!(info(files.clone()).get("setup_url").as_str(), Some(""));
        files.push(asset(SETUP_ASSET));
        for _ in 0..files.len() {
            let result = info(files.clone());
            assert!(result.get("available").bool_or(false));
            assert_eq!(result.get("url").as_str(), Some(format!("https://github.com/{EXE_ASSET}").as_str()));
            assert_eq!(result.get("setup_url").as_str(), Some(format!("https://github.com/{SETUP_ASSET}").as_str()));
            files.rotate_left(1);
        }
    }

    #[test]
    fn incomplete_update_is_not_reported_as_current_or_ready() {
        let j = Json::obj().with("tag_name", "v2.2.2");
        assert!(release_info(&Json::obj(), "2.2.1").is_err());
        assert!(release_info(&j, "2.2.1").unwrap().get("pending").bool_or(false));
        let asset = Json::obj().with("name", EXE_ASSET).with("state", "starter")
            .with("browser_download_url", "https://github.com/test.exe").with("size", 600_000);
        let info = |a| release_info(&j.clone().with("assets", Json::Arr(vec![a])), "2.2.1").unwrap();
        assert!(info(asset.clone()).get("pending").bool_or(false));
        assert!(info(asset.with("state", "uploaded")).get("available").bool_or(false));
        assert!(!release_info(&j, "2.2.2").unwrap().get("pending").bool_or(false));
    }

    #[test]
    fn checks_download_before_preparing_replacement() {
        use super::super::{api, crypto, http::{HttpClient, HttpResponse}, vault};
        use std::{fs, sync::Arc};
        fn fixture() -> Vec<u8> {
            let mut data = super::super::edition::MARKER.as_bytes().to_vec();
            data.resize(600_000, 0);
            data
        }
        assert!(!compatible(&vec![0; 600_000]));
        struct Download;
        impl HttpClient for Download {
            fn request(&self, _: &str, _: &str, _: &[(String, String)], _: Option<&str>, _: u64) -> Result<HttpResponse, String> {
                unreachable!()
            }
            fn download(&self, _: &str, dest: &std::path::Path, _: &dyn Fn(u64, u64)) -> Result<u64, String> {
                fs::write(dest, fixture()).unwrap();
                Ok(600_000)
            }
        }
        let dir = std::env::temp_dir().join(format!("pv-update-{}-{}", std::process::id(), now_s()));
        let core = Core::new(dir.clone(), Arc::new(Download), Arc::new(|_, _| {}));
        let script = dir.join("updates/apply.ps1");
        let probe = |size: i64, hash: &str| api::dispatch(&core, "update_download", &Json::obj()
            .with("url", format!("https://github.com/{REPO}/releases/download/v2.2.2/{EXE_ASSET}")).with("version", "2.2.2").with("size", size).with("digest", hash).to_string());
        assert!(probe(610_000, "").is_err());
        assert!(!script.exists());
        assert!(probe(600_000, "sha256:bad").is_err());
        assert!(!script.exists());
        let hash = format!("sha256:{}", vault::hex(&crypto::sha256(&fixture())));
        probe(600_000, &hash).unwrap();
        assert!(script.exists());
        drop(core);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn versions() {
        assert!(newer("v1.1.0", "1.0.0"));
        assert!(newer("1.10.0", "1.9.9"));
        assert!(!newer("v1.0.0", "1.0.0"));
        assert!(!newer("0.9", "1.0.0"));
        assert!(newer("2", "1.9.9"));
        assert!(!newer("garbage", "1.0.0"));
        let s = super::super::json::parse(r#"{"updates":{"mode":"weekly","last_check":0}}"#).unwrap();
        assert!(due(&s));
        let off = super::super::json::parse(r#"{"updates":{"mode":"manual"}}"#).unwrap();
        assert!(!due(&off));
    }
}
