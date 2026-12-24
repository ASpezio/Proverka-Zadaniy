//! Портативный WinPython. Программа не ищет и не меняет системный Python.
//! В пакет попадает только текст протокола и список URL с контрольными суммами.
use super::{core::Core, json::Json};
#[cfg(any(windows, test))]
use super::{crypto, vault, zip};
use std::path::PathBuf;

pub const VERSION: &str = "WinPython-3.13.18-v1";
fn home(core: &Core) -> PathBuf {
    core.data_dir.join("subject-modules").join(VERSION)
}
// Только текущая версия или её временная папка. Не выходим через ссылки
// и junction, не берём загрузчики из Lib/venv и Scripts.
pub(crate) fn find_python(root: &std::path::Path) -> Result<PathBuf, String> {
    use std::fs;
    fn linked(meta: &fs::Metadata) -> bool {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
        }
        #[cfg(not(windows))]
        meta.is_symlink()
    }
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    let mut level = vec![root.clone()];
    while !level.is_empty() {
        let mut next = Vec::new();
        let mut found = None;
        for dir in level {
            let error = |e| format!("{}: {e}", dir.display());
            if linked(&fs::symlink_metadata(&dir).map_err(error)?) {
                continue;
            }
            for item in fs::read_dir(&dir).map_err(error)? {
                let item = item.map_err(error)?;
                let name = item.file_name();
                let kind = item.file_type().map_err(error)?;
                if kind.is_dir() {
                    if !name.eq_ignore_ascii_case("Lib") && !name.eq_ignore_ascii_case("Scripts") {
                        next.push(item.path());
                    }
                } else if kind.is_file()
                    && name.eq_ignore_ascii_case("python.exe")
                    && !linked(&fs::symlink_metadata(item.path()).map_err(error)?)
                {
                    if found.is_some() {
                        return Err(format!(
                            "В {} несколько интерпретаторов python.exe",
                            root.display()
                        ));
                    }
                    found = Some(item.path());
                }
            }
        }
        if let Some(exe) = found {
            return Ok(exe);
        }
        level = next;
    }
    Err(format!("В {} не найден python.exe", root.display()))
}

pub(super) fn installed_python(core: &Core) -> Result<PathBuf, String> {
    let dir = home(core);
    if !cfg!(all(windows, target_arch = "x86_64")) || !dir.join("ready").is_file() {
        return Err("Среда не установлена".into());
    }
    find_python(&dir)
}

pub fn ready(core: &Core) -> bool {
    installed_python(core).is_ok()
}
fn has_odbc(core: &Core) -> bool {
    installed_python(core).is_ok_and(|exe| {
        exe.parent().is_some_and(|p| {
            p.join("Lib/site-packages/pyodbc.cp313-win_amd64.pyd")
                .is_file()
        })
    })
}
// Do not store consent in subject presets, imported settings, or gradebook data.
pub(super) const EXECUTION_OPT_IN: &str = "student-execution-v1.enabled";
const CONSENT: &[u8] = b"appcontainer-only-v1";
fn native_student_host() -> bool {
    crate::NATIVE_DESKTOP_HOST && cfg!(all(windows, target_arch = "x86_64"))
}
fn consented(root: &std::path::Path) -> bool {
    use std::{fs, io::Read};
    let path = root.join(EXECUTION_OPT_IN);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() > 8192 {
        return false;
    }
    let mut blob = Vec::new();
    if fs::File::open(path)
        .and_then(|f| f.take(8193).read_to_end(&mut blob))
        .is_err()
        || blob.len() > 8192
    {
        return false;
    }
    super::crypto::unprotect_key(&blob).is_some_and(|plain| plain == CONSENT)
}
pub(super) fn student_enabled(core: &Core) -> bool {
    native_student_host() && consented(&core.data_dir)
}
#[cfg(not(feature = "journal-only"))]
pub(super) fn set_execution_policy(core: &Core, p: &Json) -> Result<Json, String> {
    let Json::Bool(enabled) = p.get("enabled") else {
        return Err("Для разрешения запуска требуется логическое значение.".into());
    };
    if *enabled && !native_student_host() {
        return Err(
            "Запуск студенческого Python разрешается только в настольном приложении Windows x64."
                .into(),
        );
    }
    write_consent(&core.data_dir, *enabled)?;
    Ok(status(core))
}
#[cfg(any(test, not(feature = "journal-only")))]
pub(super) fn write_consent(root: &std::path::Path, enabled: bool) -> Result<(), String> {
    let path = root.join(EXECUTION_OPT_IN);
    if enabled {
        let blob = super::crypto::protect_key(CONSENT)
            .ok_or("Не удалось сохранить разрешение для этой учётной записи Windows")?;
        super::vault::write_import_file(&path, &blob, false).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}
pub fn status(core: &Core) -> Json {
    Json::obj()
        .with("supported", cfg!(all(windows, target_arch = "x86_64")))
        .with("installed", ready(core))
        .with("student_supported", native_student_host())
        .with("student_enabled", student_enabled(core))
        .with("odbc", has_odbc(core))
        .with("path", home(core).to_string_lossy().to_string())
        .with("version", VERSION)
}
#[cfg(not(windows))]
pub fn install(_: &Core) -> Result<Json, String> {
    Err("Установка среды доступна в приложении Windows x64".into())
}
#[cfg(not(windows))]
pub fn execute(_: &Core, _: &Json, _: &[(&str, &[u8])]) -> Result<Json, String> {
    Err("Запуск кода доступен только с изоляцией Windows".into())
}

#[cfg(any(windows, test))]
const PACKAGES: &str = include_str!("../../../tools/subject/packages.txt");
#[cfg(any(windows, test))]
fn unpack(data: &[u8], expected: &str, python: bool, dest: &std::path::Path) -> Result<(), String> {
    if vault::hex(&crypto::sha256(data)) != expected {
        return Err("Контрольная сумма SHA-256 не совпала".into());
    }
    let z = zip::ZipArchive::open(data)?;
    let names = z.names();
    // Сохраняем структуру папок интерпретатора без сторонних программ WinPython.
    let prefix = if python {
        let mut candidates = names.iter().filter_map(|&name| {
            let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
            if !file.eq_ignore_ascii_case("python.exe")
                || dir
                    .split('/')
                    .any(|p| p.eq_ignore_ascii_case("Lib") || p.eq_ignore_ascii_case("Scripts"))
            {
                return None;
            }
            Some(&name[..name.len() - file.len()])
        });
        let path = candidates
            .next()
            .ok_or("В архиве WinPython нет python.exe")?;
        if candidates.next().is_some() {
            return Err("В архиве WinPython несколько интерпретаторов".into());
        }
        path
    } else {
        ""
    };
    for name in names {
        if name.ends_with('/') || !name.starts_with(prefix) {
            continue;
        }
        let path = dest.join(zip::relative_path(name).ok_or("Недопустимый путь в архиве среды")?);
        let b = z
            .read_exact(name)
            .ok_or_else(|| format!("Повреждён файл {name}"))?;
        std::fs::create_dir_all(path.parent().ok_or("Нет папки")?).map_err(|e| e.to_string())?;
        std::fs::write(path, b).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn install_package(
    stage: &std::path::Path,
    python: &mut Option<PathBuf>,
    data: &[u8],
    hash: &str,
) -> Result<(), String> {
    if let Some(exe) = python {
        let packages = exe
            .parent()
            .ok_or("Нет папки Python")?
            .join("Lib/site-packages");
        unpack(data, hash, false, &packages)
    } else {
        unpack(data, hash, true, stage)?;
        *python = Some(find_python(stage)?);
        Ok(())
    }
}

#[cfg(windows)]
mod windows {
    use super::super::{json, subject_windows as sandbox};
    use super::*;
    use std::{fs, io::Read, path::Path, sync::Mutex};
    static INSTALL: Mutex<()> = Mutex::new(());
    static CHECK: Mutex<()> = Mutex::new(());
    struct Temp(PathBuf);
    impl Temp {
        fn create(root: &Path) -> Result<Self, String> {
            let path = root.join(format!("pv-{}", vault::hex(&crypto::random(16)?)));
            fs::create_dir(&path).map_err(|e| e.to_string())?;
            Ok(Self(path))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(super) fn launch(exe: &Path, job: &Json, files: &[(&str, &[u8])]) -> Result<Json, String> {
        // Одна проверка одновременно. У проверяемой работы нет доступа к следующей.
        let _guard = CHECK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::create(&std::env::temp_dir())?;
        sandbox::grant(&temp.0, true)?;
        // pytest при сборе вызывает gethookproxy для родителя корня тестов.
        // Родитель тоже должен находиться в контейнере, общий TEMP закрыт.
        let root = &temp.0.join("checks");
        fs::create_dir(root).map_err(|e| e.to_string())?;
        let write =
            |name: &str, data: &[u8]| fs::write(root.join(name), data).map_err(|e| e.to_string());
        write(
            "runner.py",
            include_bytes!("../../../tools/subject/runner.py"),
        )?;
        write("job.json", job.to_string().as_bytes())?;
        let worker = if matches!(job.get("mode").as_str(), Some("pytest" | "script")) {
            let student = Temp::create(&std::env::temp_dir())?;
            sandbox::grant_worker(&student.0)?;
            fs::write(
                student.0.join("runner.py"),
                include_bytes!("../../../tools/subject/runner.py"),
            )
            .map_err(|e| e.to_string())?;
            let src = files
                .iter()
                .find(|(name, _)| *name == "solution.py")
                .ok_or("Нет solution.py")?;
            fs::write(student.0.join("solution.py"), src.1).map_err(|e| e.to_string())?;
            Some(student)
        } else {
            None
        };
        for &(name, data) in files {
            if name != "solution.py" {
                write(name, data)?;
            }
        }
        // Читаем по заранее открытому дескриптору, а не по пути из недоверенной папки.
        write("result.json", b"")?;
        let result = fs::File::open(root.join("result.json")).map_err(|e| e.to_string())?;
        sandbox::run(exe, root, worker.as_ref().map(|tmp| tmp.0.as_path()))?;
        #[cfg(test)]
        for dir in std::iter::once(root).chain(worker.as_ref().map(|tmp| &tmp.0)) {
            if let Ok(log) = fs::read_to_string(dir.join("startup.log")) {
                if !log.trim().is_empty() {
                    eprintln!(
                        "Диагностика запуска Python: {:?}",
                        log.chars()
                            .rev()
                            .take(2000)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect::<String>()
                    );
                }
            }
        }
        let mut text = String::new();
        result
            .take(8193)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() > 8192 || text.matches(['{', '[']).count() > 8 {
            return Err("Некорректный объём ответа среды".into());
        }
        json::parse(&text).map_err(|_| "Среда не вернула корректный JSON".into())
    }

    pub fn install(core: &Core) -> Result<Json, String> {
        let _lock = INSTALL
            .try_lock()
            .map_err(|_| "Установка уже выполняется")?;
        // Уже установленным копиям WinPython достаточно одного нового wheel.
        if ready(core) {
            if !has_odbc(core) {
                let (url, hash) = PACKAGES
                    .lines()
                    .find(|line| line.contains("/pyodbc-"))
                    .and_then(|line| line.split_once(' '))
                    .ok_or("Нет пакета pyodbc")?;
                let temp = Temp::create(&std::env::temp_dir())?;
                let file = temp.0.join("pyodbc.whl");
                core.http.download(url, &file, &|_, _| {})?;
                let mut python = Some(installed_python(core)?);
                install_package(&home(core), &mut python, &zip::read_file(&file)?, hash)?;
            }
            return Ok(status(core));
        }
        if !cfg!(target_arch = "x86_64") {
            return Err("Нужна Windows x64".into());
        }
        let dest = home(core);
        let root = dest.parent().ok_or("Нет папки приложения")?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let stage = Temp::create(root)?;
        sandbox::grant(&stage.0, false)?;
        let download = Temp::create(root)?;
        let mut python = None;
        for (i, line) in PACKAGES.lines().enumerate() {
            let (url, hash) = line.split_once(' ').ok_or("Ошибка списка пакетов")?;
            let name = url.rsplit('/').next().unwrap_or("");
            let path = download.0.join("package.zip");
            let progress = |got: u64, total: u64| {
                (core.emit)(
                    "subject_install",
                    Json::obj()
                        .with("package", name)
                        .with("index", i + 1)
                        .with("count", PACKAGES.lines().count())
                        .with("done", got)
                        .with("total", total)
                        .to_string(),
                );
            };
            progress(0, 0);
            core.http.download(url, &path, &progress)?;
            let data = zip::read_file(&path)?;
            install_package(&stage.0, &mut python, &data, hash)
                .map_err(|e| format!("{name}: {e}"))?;
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        let probe = launch(
            &python.ok_or("В списке пакетов нет WinPython")?,
            &Json::obj().with("mode", "probe"),
            &[],
        )?;
        if !probe.get("ready").bool_or(false) {
            return Err("Не удалось проверить импорт SymPy и pytest".into());
        }
        fs::write(stage.0.join("worker-access"), VERSION).map_err(|e| e.to_string())?;
        fs::write(stage.0.join("ready"), VERSION).map_err(|e| e.to_string())?;
        if dest.exists() {
            let old = root.join(format!("broken-{}", vault::hex(&crypto::random(8)?)));
            fs::rename(&dest, old).map_err(|e| e.to_string())?;
        }
        fs::rename(&stage.0, dest).map_err(|e| e.to_string())?;
        Ok(status(core))
    }
}
#[cfg(windows)]
#[cfg(not(feature = "journal-only"))]
pub use windows::install;
#[cfg(windows)]
pub fn execute(core: &Core, job: &Json, files: &[(&str, &[u8])]) -> Result<Json, String> {
    if matches!(job.get("mode").as_str(), Some("pytest" | "script")) && !student_enabled(core) {
        return Err("Запуск студенческого кода не разрешён в этом профиле.".into());
    }
    let exe = installed_python(core)?;
    // Установленные до 2.0.2 среды уже проверены. Добавляем только чтение для
    // второго профиля, без повторного скачивания.
    let marker = home(core).join("worker-access");
    if !marker.is_file() && matches!(job.get("mode").as_str(), Some("pytest" | "script")) {
        super::subject_windows::grant_worker(&home(core))?;
        std::fs::write(marker, VERSION).map_err(|e| e.to_string())?;
    }
    windows::launch(&exe, job, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unpack_nested_winpython_and_wheel_together() {
        let root = std::env::temp_dir().join(format!(
            "pv-stage-{}",
            vault::hex(&crypto::random(8).unwrap())
        ));
        let mut python = None;
        let mut dist = zip::ZipWriter::new();
        dist.add_str("WPy64-test/python-3.13/python.exe", "fixture");
        dist.add_str(
            "WPy64-test/python-3.13/Lib/venv/scripts/nt/python.exe",
            "ignored",
        );
        dist.add_str("WPy64-test/other.exe", "ignored");
        let mut wheel = zip::ZipWriter::new();
        wheel.add_str("sympy/__init__.py", "");
        for bytes in [dist.finish(), wheel.finish()] {
            install_package(
                &root,
                &mut python,
                &bytes,
                &vault::hex(&crypto::sha256(&bytes)),
            )
            .unwrap();
        }
        let dir = root.join("WPy64-test/python-3.13");
        assert_eq!(python.unwrap(), dir.join("python.exe"));
        assert!(dir.join("Lib/site-packages/sympy/__init__.py").is_file());
        assert!(!root.join("WPy64-test/other.exe").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn pinned_packages_and_rejected_download() {
        assert_eq!(PACKAGES.lines().count(), 11);
        for line in PACKAGES.lines() {
            let (url, hash) = line.split_once(' ').unwrap();
            assert!(
                url.starts_with("https://files.pythonhosted.org/")
                    || url.starts_with("https://github.com/winpython/winpython/releases/")
            );
            assert_eq!(hash.len(), 64);
            assert!(unpack(b"bad", hash, true, &std::env::temp_dir())
                .unwrap_err()
                .contains("SHA-256"));
        }
    }
    #[test]
    #[ignore = "нужна папка с локальными копиями зафиксированных дистрибутивов"]
    fn verify_local_packages() {
        let src = PathBuf::from(std::env::var_os("PV_SUBJECT_ARCHIVES").unwrap());
        let dest = std::env::temp_dir().join(format!(
            "pv-winpython-{}",
            vault::hex(&crypto::random(8).unwrap())
        ));
        std::fs::create_dir(&dest).unwrap();
        #[cfg(windows)]
        super::super::subject_windows::grant(&dest, false).unwrap();
        let mut python = None;
        for line in PACKAGES.lines() {
            let (url, hash) = line.split_once(' ').unwrap();
            let data = std::fs::read(src.join(url.rsplit('/').next().unwrap())).unwrap();
            install_package(&dest, &mut python, &data, hash).unwrap();
        }
        let python = python.unwrap();
        assert_eq!(find_python(&dest).unwrap(), python);
        for f in [
            "python.exe",
            "Lib/site-packages/sympy/__init__.py",
            "Lib/site-packages/pytest/__init__.py",
            "Lib/site-packages/pyodbc.cp313-win_amd64.pyd",
        ] {
            assert!(python.parent().unwrap().join(f).is_file());
        }
        #[cfg(windows)]
        {
            let probe = windows::launch(&python, &Json::obj().with("mode", "probe"), &[]).unwrap();
            assert!(probe.get("ready").bool_or(false), "{probe:?}");
            test_workers(&python);
        }
        // После проверки тайм-аута Windows может ещё освобождать файлы Python.
        // Повторяем только удаление тестовой копии, не сам тест и не запуск кода.
        let mut retries = 0;
        loop {
            match std::fs::remove_dir_all(&dest) {
                Ok(()) => break,
                Err(e)
                    if cfg!(windows)
                        && retries < 50
                        && matches!(e.raw_os_error(), Some(5 | 32 | 33 | 145)) =>
                {
                    if retries == 0 {
                        eprintln!("Ожидание освобождения тестовой среды Python: {e}");
                    }
                    retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => panic!(
                    "Не удалось удалить тестовую среду {} (попыток: {}): {e}",
                    dest.display(),
                    retries + 1
                ),
            }
        }
    }

    #[cfg(windows)]
    fn test_workers(exe: &std::path::Path) {
        let job = Json::obj()
            .with("mode", "pytest")
            .with("count", 1)
            .with("diagnostics", true);
        let result = windows::launch(
            exe,
            &job,
            &[
                (
                    "solution.py",
                    br#"import os
def double(x):
    return 2*x
def can_read(path):
    try:
        open(path).close()
        return True
    except PermissionError:
        return False
def pid():
    return os.getpid()
"#,
                ),
                (
                    "test_0.py",
                    br#"import os
from solution import double, can_read, pid
def test_isolated():
    assert double(3)==6
    assert pid()!=os.getpid()
    assert not can_read(__file__)
    assert not any('proxy' in name.lower() for name in os.environ)
"#,
                ),
            ],
        )
        .unwrap();
        assert_eq!(result.get("passed").as_f64(), Some(1.0), "{result:?}");
        let blocked = windows::launch(exe, &job, &[("solution.py", b"import inspect")]).unwrap();
        assert_eq!(blocked.get("error").as_str(), Some("introspection"));
        let error =
            windows::launch(exe, &job, &[("solution.py", b"while True: pass")]).unwrap_err();
        assert!(error.contains("3 с") && error.contains("python.exe"));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "нужна установленная среда Windows и PV_SUBJECT_PYTHON"]
    fn appcontainer_checks_solution_and_stops_timeout() {
        test_workers(&PathBuf::from(
            std::env::var_os("PV_SUBJECT_PYTHON").unwrap(),
        ));
    }
}

#[cfg(test)]
mod execution_policy_tests {
    use super::*;
    use std::fs;
    #[cfg(not(feature = "journal-only"))]
    use std::sync::Arc;

    #[test]
    fn execution_policy_is_local_explicit_strict_and_revocable() {
        let root = std::env::temp_dir().join(format!(
            "pv-consent-{}",
            vault::hex(&crypto::random(8).unwrap())
        ));
        fs::create_dir(&root).unwrap();
        assert!(!consented(&root));
        fs::write(root.join(EXECUTION_OPT_IN), b"").unwrap();
        assert!(!consented(&root));
        fs::write(root.join(EXECUTION_OPT_IN), [CONSENT, b"extra"].concat()).unwrap();
        assert!(!consented(&root));
        write_consent(&root, true).unwrap();
        assert!(consented(&root));
        write_consent(&root, false).unwrap();
        write_consent(&root, false).unwrap();
        assert!(!consented(&root));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(feature = "journal-only"))]
    #[test]
    fn execution_policy_through_settings_api_no_devserver_execution() {
        use super::super::{api, http::StdHttp};
        let root = std::env::temp_dir().join(format!(
            "pv-allow-api-{}",
            vault::hex(&crypto::random(8).unwrap())
        ));
        let core = Core::new(root.clone(), Arc::new(StdHttp), Arc::new(|_, _| {}));
        let status = |r: String| {
            super::super::json::parse(&r)
                .unwrap()
                .get("student_enabled")
                .as_bool()
                .unwrap()
        };
        assert!(!status(
            api::dispatch(&core, "subject_status", "{}").unwrap()
        ));
        assert!(api::dispatch(&core, "subject_execution_policy", r#"{"enabled":"yes"}"#).is_err());
        let enabled = api::dispatch(&core, "subject_execution_policy", r#"{"enabled":true}"#);
        if native_student_host() {
            assert!(status(enabled.unwrap()));
        } else {
            assert!(enabled.is_err());
            // Copying a profile must not turn a devserver into a Python host.
            write_consent(&root, true).unwrap();
            assert!(!student_enabled(&core));
            for mode in ["script", "pytest"] {
                assert!(execute(&core, &Json::obj().with("mode", mode), &[]).is_err());
            }
        }
        assert!(!status(
            api::dispatch(&core, "subject_execution_policy", r#"{"enabled":false}"#).unwrap()
        ));
        assert!(!consented(&root));
        fs::remove_dir_all(root).unwrap();
    }
}
