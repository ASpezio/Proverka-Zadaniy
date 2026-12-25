//! Optional static view of one saved, already-open presentation. Neither the passive
//! document parser nor any model transport calls this module.
use super::{core::Core, json::Json};

pub(super) const SOURCE_LIMIT: usize = 64 << 20;
const UNAVAILABLE: &str = "Для этого режима нужны приложение для Windows и уже открытая презентация в настольном Microsoft PowerPoint. Можно выбрать PNG, экспортированный вручную.";
#[cfg(any(windows, test))]
const MAX_PNG: usize = 16 << 20;
#[cfg(any(windows, test))]
const SCRIPT: &str = include_str!("ppt_native.ps1");

struct Request<'a> {
    path: &'a str,
    revision: &'a str,
    slide: u32,
    count: u32,
}

fn request(p: &Json) -> Result<Request<'_>, String> {
    if p.get("confirmed") != &Json::Bool(true) {
        return Err("Для получения слайда нажмите «Из открытого PowerPoint».".into());
    }
    let path = p.get("path").as_str().unwrap_or("");
    if path.len() > 4096
        || path.chars().any(char::is_control)
        || super::core::ext_of(path) != "pptx"
    {
        return Err("Выберите локальный файл .pptx.".into());
    }
    let number = |name| match p.get(name) {
        Json::Num(n) if (1.0..=512.0).contains(n) && n.fract() == 0.0 => Ok(*n as u32),
        _ => Err("Неверный номер или количество слайдов (предел: 512).".to_owned()),
    };
    let slide = number("slide")?;
    let count = number("expected_slide_count")?;
    let revision = p.get("source_revision").as_str().unwrap_or("");
    if slide > count || revision.len() != 64 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(
            "Нет актуальной версии этого слайда. Заново откройте файл в приложении.".into(),
        );
    }
    Ok(Request {
        path,
        revision,
        slide,
        count,
    })
}

pub(super) fn dispatch(core: &Core, p: &Json) -> Result<Json, String> {
    let r = request(p)?;
    let allowed = || {
        if !core.checking_enabled() || super::vault::is_locked_in(&core.data_dir) {
            return false;
        }
        let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
        ws.works
            .iter()
            .any(|w| w.path == r.path || w.sources.iter().any(|s| s == r.path))
            || ws.tasks.iter().any(|t| t.path == r.path)
    };
    if !allowed() {
        return Err("Файл должен быть открыт из работы или задания в доступном профиле.".into());
    }
    if !crate::NATIVE_DESKTOP_HOST {
        return Err(UNAVAILABLE.into());
    }
    #[cfg(windows)]
    {
        let png = windows::render(&r)?;
        if !allowed() {
            return Err("Источник закрыт или удалён во время просмотра.".into());
        }
        response(&r, &png)
    }
    #[cfg(not(windows))]
    {
        let _ = (r.slide, r.count, r.revision);
        Err(UNAVAILABLE.into())
    }
}

#[cfg(any(windows, test))]
fn response(r: &Request<'_>, png: &[u8]) -> Result<Json, String> {
    let bad = "PowerPoint не вернул целый PNG допустимого размера.";
    if png.len() > MAX_PNG || png.len() < 57 || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Err(bad.into());
    }
    let (w, h) = super::imgfit::dims(png).ok_or(bad)?;
    if w == 0 || h == 0 || w.max(h) > 1920 {
        return Err(bad.into());
    }
    let mut at = 8;
    let mut image = false;
    let mut ended = false;
    while let Some(header) = png.get(at..at + 8) {
        let size = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        if size > png.len() - at - 8 || png.len() - at - 8 - size < 4 {
            return Err(bad.into());
        }
        let end = at + 8 + size;
        let crc = u32::from_be_bytes(png[end..end + 4].try_into().unwrap());
        if super::zip::crc32(&png[at + 4..end]) != crc {
            return Err(bad.into());
        }
        let tag = &header[4..8];
        if tag == b"IHDR" && at != 8 {
            return Err(bad.into());
        }
        if tag == b"IDAT" && size > 0 {
            image = true;
        }
        at += 12 + size;
        if tag == b"IEND" {
            ended = size == 0 && at == png.len();
            break;
        }
    }
    if !image || !ended {
        return Err(bad.into());
    }
    Ok(Json::obj()
        .with("b64", super::api::b64(png))
        .with("width", w)
        .with("height", h)
        .with("slide", r.slide)
        .with("count", r.count))
}

#[cfg(any(windows, test))]
fn error(code: Option<i32>) -> &'static str {
    match code {
        Some(21)=>"Открытый PowerPoint не найден. Приложение не запускает Office. Можно выбрать PNG слайда.",
        Some(22)=>"PowerPoint находится в защищённом просмотре или доступ ограничен. Защита не изменена.",
        Some(23)=>"В активном окне PowerPoint открыт другой файл. Выберите уже открытую презентацию с тем же полным путём.",
        Some(24)=>"В PowerPoint есть несохранённые изменения. Ничего не сохранено приложением.",
        Some(25)=>"Версия файла или число слайдов изменились. Заново откройте сохранённый файл в приложении.",
        Some(26)=>"Разрешён только полностью локальный файл PPTX до 64 МиБ, без перенаправлений и облачных подстановок.",
        Some(27)=>"Автоэкспорт недоступен: в файле есть внешние связи, активные объекты либо неподдерживаемые части. Можно выбрать PNG, экспортированный вручную.",
        _=>"PowerPoint не смог экспортировать слайд. Презентация не изменена; можно выбрать PNG.",
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        ffi::OsString,
        fs,
        io::Read,
        os::windows::{ffi::OsStringExt, fs::MetadataExt, process::CommandExt},
        path::{Component, Path, PathBuf, Prefix},
        process::{Command, Stdio},
        sync::Mutex,
        time::{Duration, Instant},
    };
    static RENDER: Mutex<()> = Mutex::new(());
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(p: *mut u16, n: u32) -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }

    // Reject UNC/mapped shares, mount points, symlinks, offline & cloud recall files.
    // Check ancestors from the drive down, before touching anything beyond a junction.
    fn local(p: &Path) -> bool {
        let mut parts = p.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return false;
        };
        let Prefix::Disk(letter) = prefix.kind() else {
            return false;
        };
        if parts.next() != Some(Component::RootDir) {
            return false;
        }
        let root = [u16::from(letter), 58, 92, 0];
        if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
            return false;
        }
        let mut path = PathBuf::from(format!("{}:\\", char::from(letter)));
        for component in parts {
            let Component::Normal(name) = component else {
                return false;
            };
            if name.to_string_lossy().contains(':') {
                return false;
            }
            path.push(name);
            let Ok(m) = fs::symlink_metadata(&path) else {
                return false;
            };
            if m.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
                return false;
            }
        }
        true
    }
    fn powershell() -> Result<PathBuf, String> {
        let mut buf = [0u16; 520];
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() {
            return Err(UNAVAILABLE.into());
        }
        Ok(PathBuf::from(OsString::from_wide(&buf[..n]))
            .join(r"WindowsPowerShell\v1.0\powershell.exe"))
    }
    pub(super) fn render(r: &Request<'_>) -> Result<Vec<u8>, String> {
        let _guard = RENDER
            .try_lock()
            .map_err(|_| "Уже запрошен слайд PowerPoint. Дождитесь окончания.")?;
        let src = Path::new(r.path);
        let tmp_base = std::env::temp_dir();
        if !local(src) || !local(&tmp_base) {
            return Err(error(Some(26)).into());
        }
        let temp = tempfile::Builder::new()
            .prefix("pv-slide-")
            .tempdir_in(&tmp_base)
            .map_err(|_| "Не удалось создать временную папку для слайда.")?;
        let out = temp.path().join("slide.png");
        let encoded = super::super::api::b64(
            &SCRIPT
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        // All user data is passed exclusively as literal environment values, not script or command arguments.
        let mut child = Command::new(powershell()?)
            .current_dir(temp.path())
            .creation_flags(0x08000000)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-STA",
                "-EncodedCommand",
                &encoded,
            ])
            .env("PV_PPT_SOURCE", r.path)
            .env("PV_PPT_HASH", r.revision)
            .env("PV_PPT_SLIDE", r.slide.to_string())
            .env("PV_PPT_COUNT", r.count.to_string())
            .env("PV_PPT_OUT", &out)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| UNAVAILABLE.to_owned())?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(40))
                }
                _ => {
                    // Only the helper we launched, never PowerPoint or another process.
                    let _ = child.kill();
                    let grace = Instant::now() + Duration::from_millis(500);
                    while matches!(child.try_wait(), Ok(None)) && Instant::now() < grace {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    return Err(
                        "PowerPoint не успел ответить. Программа PowerPoint не закрыта.".into(),
                    );
                }
            }
        };
        if !status.success() {
            return Err(error(status.code()).into());
        }
        if !local(&out) {
            return Err(error(None).into());
        }
        let file = fs::File::open(&out).map_err(|_| error(None))?;
        let m = file.metadata().map_err(|_| error(None))?;
        if !m.is_file() || m.len() > MAX_PNG as u64 {
            return Err(error(None).into());
        }
        let mut png = Vec::new();
        file.take(MAX_PNG as u64 + 1)
            .read_to_end(&mut png)
            .map_err(|_| error(None))?;
        Ok(png)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn payload(path: &str) -> Json {
        Json::obj()
            .with("path", path)
            .with("confirmed", true)
            .with("source_revision", "8".repeat(64))
            .with("slide", 2)
            .with("expected_slide_count", 4)
    }
    #[test]
    fn native_slide_contract_never_infers_permission_or_page() {
        let p = payload("C:\\work\\my [slide].pptx");
        assert_eq!(request(&p).unwrap().slide, 2);
        for (k, v) in [
            ("confirmed", Json::from("true")),
            ("slide", Json::from(0)),
            ("slide", Json::from(1.5)),
            ("slide", Json::from(5)),
            ("expected_slide_count", Json::from(513)),
            ("source_revision", Json::from("yesterday")),
            ("path", Json::from("C:\\work\\deck.pptm")),
        ] {
            assert!(request(&p.clone().with(k, v)).is_err(), "{k}");
        }
    }
    #[test]
    fn native_slide_response_rejects_truncation_and_oversize() {
        let p = payload("x.pptx");
        let r = request(&p).unwrap();
        let data=super::super::api::b64_decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4v5sBAAR3AbseOCvIAAAAAElFTkSuQmCC");
        let j = response(&r, &data).unwrap();
        assert_eq!(j.get("width"), &Json::from(1));
        assert_eq!(j.get("slide"), &Json::from(2));
        for n in [0, 20, data.len() - 1] {
            assert!(response(&r, &data[..n]).is_err());
        }
        let mut corrupt = data.clone();
        corrupt[35] ^= 1;
        assert!(response(&r, &corrupt).is_err());
        let mut bad = data;
        bad[16..20].copy_from_slice(&1921u32.to_be_bytes());
        assert!(response(&r, &bad).is_err());
    }
    #[test]
    fn native_slide_only_reuses_running_object() {
        let text = SCRIPT.to_ascii_lowercase();
        assert_eq!(text.matches("::getactiveobject(").count(), 1);
        assert_eq!(text.matches("$slide.export(").count(), 1);
        for banned in [
            "new-object -com",
            "createobject(",
            "presentations.open",
            "protectedviewwindows.open",
            ".save(",
            ".saveas(",
            ".edit(",
            ".activate(",
            ".quit(",
            ".updatelinks",
            "stop-process",
            "start-process",
            "invoke-expression",
            "invoke-webrequest",
            "automationsecurity",
            "displayalerts",
        ] {
            assert!(!text.contains(banned), "{banned}");
        }
        assert!(text.contains("activeprotectedviewwindow") && text.contains("xmlresolver = $null"));
        assert_ne!(error(Some(22)), error(Some(24)));
    }
    #[test]
    fn native_slide_registered_doc_view_supplies_exact_revision_and_fails_closed_in_devserver() {
        use super::super::{api, http::StdHttp, operations::digest, zip::ZipWriter};
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let c = Core::new(
            dir.path().to_owned(),
            Arc::new(StdHttp),
            Arc::new(|_, _| {}),
        );
        let path = dir
            .path()
            .join("ПР1 — макет.pptx")
            .to_string_lossy()
            .to_string();
        let mut zip = ZipWriter::new();
        zip.add_str("ppt/presentation.xml",r#"<p:presentation xmlns:p="p" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#);
        zip.add_str("ppt/_rels/presentation.xml.rels",r#"<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/></Relationships>"#);
        zip.add_str("ppt/slides/slide1.xml",r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Синтетическое задание для проверки вида слайда</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#);
        let b = zip.finish();
        std::fs::write(&path, &b).unwrap();
        let added = api::dispatch(
            &c,
            "add_paths",
            &Json::obj()
                .with("kind", "tasks")
                .with("paths", vec![path.clone()])
                .to_string(),
        )
        .unwrap();
        let model = super::super::json::parse(
            &api::dispatch(
                &c,
                "doc_view",
                &Json::obj().with("path", path.as_str()).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(model.get("task"), &Json::Bool(true), "{added}");
        assert_eq!(
            model.get("source_revision").as_str(),
            Some(digest(&b).as_str())
        );
        let action = payload(&path)
            .with("source_revision", model.get("source_revision").clone())
            .with("slide", 1)
            .with("expected_slide_count", 1);
        assert!(api::dispatch(&c, "ppt_native_slide", &action.to_string())
            .unwrap_err()
            .contains("Windows"));
        assert_eq!(std::fs::read(path).unwrap(), b);
    }
    #[test]
    fn native_slide_dispatch_rejects_unregistered_even_from_main_route() {
        use super::super::{api, http::StdHttp};
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let c = Core::new(
            dir.path().to_owned(),
            Arc::new(StdHttp),
            Arc::new(|_, _| {}),
        );
        let p = payload("other.pptx");
        let err = api::dispatch(&c, "ppt_native_slide", &p.to_string()).unwrap_err();
        assert!(err.contains("работы или задания"), "{err}");
        let err = api::dispatch(
            &c,
            "ppt_native_slide",
            &p.with("confirmed", false).to_string(),
        )
        .unwrap_err();
        assert!(err.contains("нажмите"), "{err}");
    }
}
