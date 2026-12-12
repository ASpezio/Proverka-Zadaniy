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
pub fn ready(core: &Core) -> bool {
    cfg!(all(windows, target_arch = "x86_64"))
        && home(core).join("python.exe").is_file()
        && home(core).join("ready").is_file()
}
pub fn status(core: &Core) -> Json {
    Json::obj()
        .with("supported", cfg!(all(windows, target_arch = "x86_64")))
        .with("installed", ready(core))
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
    for name in z.names() {
        if name.ends_with('/') {
            continue;
        }
        let relative = if python {
            let Some(path) = name.strip_prefix("WPy64-313180/python/") else {
                continue;
            };
            path
        } else {
            name
        };
        let path =
            dest.join(zip::relative_path(relative).ok_or("Недопустимый путь в архиве среды")?);
        let b = z
            .read_exact(name)
            .ok_or_else(|| format!("Повреждён файл {name}"))?;
        std::fs::create_dir_all(path.parent().ok_or("Нет папки")?).map_err(|e| e.to_string())?;
        std::fs::write(path, b).map_err(|e| e.to_string())?;
    }
    Ok(())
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
        // Один контейнер одновременно. У проверяемой работы нет доступа к следующей.
        let _guard = CHECK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Temp::create(&std::env::temp_dir())?;
        let root = &temp.0;
        sandbox::grant(root, true)?;
        let write =
            |name: &str, data: &[u8]| fs::write(root.join(name), data).map_err(|e| e.to_string());
        write(
            "runner.py",
            include_bytes!("../../../tools/subject/runner.py"),
        )?;
        write("job.json", job.to_string().as_bytes())?;
        for (name, data) in files {
            write(name, data)?;
        }
        // Читаем по заранее открытому дескриптору, а не по пути из недоверенной папки.
        write("result.json", b"")?;
        let result = fs::File::open(root.join("result.json")).map_err(|e| e.to_string())?;
        let ms = if matches!(job.get("mode").as_str(), Some("math" | "probe")) {
            15000
        } else {
            3000
        };
        sandbox::run(exe, root, ms)?;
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
        if ready(core) {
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
            let target = if i == 0 {
                stage.0.clone()
            } else {
                stage.0.join("Lib/site-packages")
            };
            unpack(&data, hash, i == 0, &target).map_err(|e| format!("{name}: {e}"))?;
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        let probe = launch(
            &stage.0.join("python.exe"),
            &Json::obj().with("mode", "probe"),
            &[],
        )?;
        if !probe.get("ready").bool_or(false) {
            return Err("Не удалось проверить импорт SymPy и pytest".into());
        }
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
pub use windows::install;
#[cfg(windows)]
pub fn execute(core: &Core, job: &Json, files: &[(&str, &[u8])]) -> Result<Json, String> {
    if !ready(core) {
        return Err("Среда не установлена".into());
    }
    windows::launch(&home(core).join("python.exe"), job, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_packages_and_rejected_download() {
        assert_eq!(PACKAGES.lines().count(), 10);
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
        let dest = src.join("unpacked");
        for (i, line) in PACKAGES.lines().enumerate() {
            let (url, hash) = line.split_once(' ').unwrap();
            let data = std::fs::read(src.join(url.rsplit('/').next().unwrap())).unwrap();
            let target = if i == 0 {
                dest.clone()
            } else {
                dest.join("Lib/site-packages")
            };
            unpack(&data, hash, i == 0, &target).unwrap();
        }
        for f in [
            "python.exe",
            "Lib/site-packages/sympy/__init__.py",
            "Lib/site-packages/pytest/__init__.py",
        ] {
            assert!(dest.join(f).is_file());
        }
    }
    // Запускать вручную с уже установленной средой на тестовой Windows.
    #[cfg(windows)]
    #[test]
    #[ignore = "нужна установленная среда Windows и PV_SUBJECT_PYTHON"]
    fn appcontainer_checks_solution_and_stops_timeout() {
        let exe = PathBuf::from(std::env::var_os("PV_SUBJECT_PYTHON").unwrap());
        let job = Json::obj().with("mode", "pytest").with("count", 1);
        let result=windows::launch(&exe,&job,&[
            ("solution.py",b"def double(x):\n    return 2*x\n"),
            ("test_0.py",b"import os\nfrom solution import double\ndef test_isolated():\n    assert double(3)==6\n    assert not any('proxy' in name.lower() for name in os.environ)\n"),
        ]).unwrap();
        assert_eq!(result.get("passed").as_f64(), Some(1.0));
        let error = windows::launch(
            &exe,
            &job,
            &[(
                "test_0.py",
                b"import time\ndef test_wait():\n    time.sleep(20)\n",
            )],
        )
        .unwrap_err();
        assert!(error.contains("3 с"));
    }
}
