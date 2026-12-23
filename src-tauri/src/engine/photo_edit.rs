//! A prepared photograph is an OCR input, never a replacement submission.
//! The session stores only an immutable content reference, not JPEG data or a path from JS.
#[cfg(not(feature = "journal-only"))]
use super::vault;
use super::{
    core::{self, Core, Page, Work},
    json::Json,
};
use super::{imgfit, operations::digest};
use std::path::Path;
#[cfg(not(feature = "journal-only"))]
use std::sync::atomic::Ordering;

const MAX_BYTES: usize = 3 << 20;
pub(super) fn valid_ref(name: &str) -> bool {
    let Some((short, tail)) = name.split_once("-prepared-") else {
        return false;
    };
    let Some(full) = tail.strip_suffix(".jpg") else {
        return false;
    };
    short.len() == 16
        && full.len() == 64
        && short
            .bytes()
            .chain(full.bytes())
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(super) fn reference(p: &Page) -> Option<&str> {
    let n = Path::new(&p.file).file_name()?.to_str()?;
    (p.original.is_some() && valid_ref(n)).then_some(n)
}
pub(super) fn editable(p: &Page) -> bool {
    matches!(
        core::ext_of(&p.src).as_str(),
        "jpg" | "jpeg" | "png" | "webp"
    )
}
pub(super) fn save_refs(w: &Work, out: &mut Json) {
    // PDF pages can be regenerated in a different order. Bind a photograph
    // to its submitted source (main file or attachment), never gallery position.
    let list: Vec<_> = w
        .pages
        .iter()
        .filter_map(|p| {
            let name = reference(p)?;
            let slot = std::iter::once(&w.path)
                .chain(&w.sources)
                .position(|src| src == &p.src)?;
            Some(Json::obj().with("source", slot).with("file", name))
        })
        .collect();
    if !list.is_empty() {
        out.set("prepared_photos", Json::Arr(list));
    }
}
pub(super) fn restore(core: &Core, w: &mut Work, record: &Json) {
    if record.get("source_revision").as_str() != Some(w.revision.as_str()) {
        return;
    }
    for item in record.get("prepared_photos").as_arr() {
        let Some(i) = usize::try_from(item.get("source").i64_or(-1)).ok() else {
            continue;
        };
        let name = item.get("file").as_str().unwrap_or("");
        if !valid_ref(name) {
            continue;
        }
        let Some(src) = std::iter::once(&w.path).chain(&w.sources).nth(i) else {
            continue;
        };
        let Some(p) = w.pages.iter_mut().find(|p| editable(p) && &p.src == src) else {
            continue;
        };
        p.original = Some(p.src.clone());
        p.file = core
            .data_dir
            .join("pages")
            .join(name)
            .to_string_lossy()
            .into_owned();
        p.hash = u64::from_str_radix(&name[..16], 16).unwrap_or(0);
        p.ready = true;
        core.reset_transcript(w);
    }
}
pub(super) fn verify(name: &str, b: &[u8]) -> Result<(), String> {
    if !valid_ref(name)
        || b.len() > MAX_BYTES
        || !b.starts_with(&[0xff, 0xd8, 0xff])
        || !b.ends_with(&[0xff, 0xd9])
        || !imgfit::dims(b).is_some_and(|(x, y)| x > 0 && y > 0 && x.max(y) <= 2048)
        || digest(b) != name[26..90]
        || format!("{:016x}", core::fnv(b)) != name[..16]
    {
        return Err("Подготовленное фото повреждено. Создайте копию заново.".into());
    }
    Ok(())
}
pub(super) fn refs(session: &Json) -> Result<std::collections::BTreeSet<&str>, String> {
    let mut list = std::collections::BTreeSet::new();
    for row in session.get("works").as_arr() {
        for item in row.get("prepared_photos").as_arr() {
            let name = item
                .get("file")
                .as_str()
                .filter(|s| valid_ref(s))
                .ok_or("Недопустимая ссылка на подготовленное фото.")?;
            list.insert(name);
        }
    }
    Ok(list)
}
#[cfg(not(feature = "journal-only"))]
pub(super) fn read_prepared(p: &Page) -> Result<Vec<u8>, String> {
    let name = reference(p).ok_or("Нет подготовленной копии")?;
    let bytes=vault::read(&p.file).map_err(|_|"Подготовленное фото отсутствует. Откройте редактор фото и подготовьте копию повторно. Оригинал вместо неё не отправлен.")?;
    verify(name, &bytes)?;
    Ok(bytes)
}
#[cfg(not(feature = "journal-only"))]
pub(super) fn apply(core: &Core, p: &Json) -> Result<Json, String> {
    if vault::is_locked_in(&core.data_dir) {
        return Err("Сначала откройте хранилище.".into());
    }
    let id = p.get("id").as_str().ok_or("Выберите работу")?;
    let idx = usize::try_from(p.get("page").i64_or(-1)).map_err(|_| "Выберите страницу")?;
    let reset = p.get("reset").bool_or(false);
    let bytes = if !reset {
        let text = p.get("b64").as_str().ok_or("Нет подготовленной копии")?;
        if text.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err("Подготовленное фото больше 3 МиБ.".into());
        }
        let b = super::api::b64_decode(text);
        if b.len() > MAX_BYTES
            || !b.starts_with(&[0xff, 0xd8, 0xff])
            || !b.ends_with(&[0xff, 0xd9])
            || !imgfit::dims(&b).is_some_and(|(x, y)| x > 0 && y > 0 && x.max(y) <= 2048)
        {
            return Err("Нужен JPEG размером до 2048 пикселей и 3 МиБ.".into());
        }
        Some(b)
    } else {
        None
    };
    // The dispatcher already holds run_transition for this mutating operation.
    if core.running.load(Ordering::SeqCst) || super::grader::TRIAL.load(Ordering::SeqCst) {
        return Err("Дождитесь окончания проверки.".into());
    }
    let mut ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    if ws.paused.contains(&id.to_owned())
        || ws.outcomes.get(id).is_some_and(|o| o.has_review_data())
    {
        return Err(
            "Фото можно подготовить до проверки. Уже сохранённый разбор не изменён.".into(),
        );
    }
    let pos = ws
        .works
        .iter()
        .position(|w| w.id == id)
        .ok_or("Работа отсутствует")?;
    let w = &mut ws.works[pos];
    w.require_current()?;
    let page = w.pages.get(idx).filter(|p| editable(p)).ok_or(
        "Редактор предназначен для фотографий JPEG, PNG и WebP, добавленных отдельными файлами.",
    )?;
    if Some(w.revision.as_str()) != p.get("revision").as_str()
        || p.get("page_key").as_str() != Some(&format!("{:016x}", page.hash))
    {
        return Err("Страница изменилась. Откройте её заново.".into());
    }
    let new_page = if let Some(b) = bytes {
        let dir = core.data_dir.join("pages");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let hash = core::fnv(&b);
        let path = dir.join(format!("{hash:016x}-prepared-{}.jpg", digest(&b)));
        vault::write_sealed_atomic(&path, &b)
            .map_err(|e| format!("Не удалось сохранить копию: {e}"))?;
        Page {
            src: page.src.clone(),
            file: path.to_string_lossy().into_owned(),
            original: Some(page.src.clone()),
            hash,
            ready: true,
        }
    } else {
        core.page_for(
            &page.src,
            &vault::read_document(&page.src).map_err(|e| e.to_string())?,
        )
    };
    let previous = w.clone();
    core.reset_transcript(w);
    w.pages[idx] = new_page;
    if let Err(e) = core.write_session_locked(&ws) {
        ws.works[pos] = previous;
        return Err(e);
    }
    drop(ws);
    core.compute_plagiarism();
    Ok(Json::obj().with("ok", true))
}

#[cfg(not(feature = "journal-only"))]
pub(super) fn source(core: &Core, args: &Json) -> Result<Json, String> {
    if vault::is_locked_in(&core.data_dir) {
        return Err("Сначала откройте хранилище.".into());
    }
    let id = args.get("id").as_str().ok_or("Нет работы")?;
    let i = usize::try_from(args.get("page").i64_or(-1)).map_err(|_| "Выберите страницу")?;
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    let w = ws
        .works
        .iter()
        .find(|w| w.id == id)
        .ok_or("Работа отсутствует")?;
    let p = w
        .pages
        .get(i)
        .filter(|p| editable(p))
        .ok_or("Выберите отдельное фото JPEG, PNG или WebP.")?;
    if std::fs::metadata(&p.src).map_err(|e| e.to_string())?.len() > 21 << 20 {
        return Err("Редактор принимает фото до 20 МиБ.".into());
    }
    let b = vault::read_document(&p.src).map_err(|e| e.to_string())?;
    if b.len() > 20 << 20
        || !imgfit::dims(&b).is_some_and(|(x, y)| {
            x > 0 && y > 0 && x.max(y) <= 16000 && u64::from(x) * u64::from(y) <= 32_000_000
        })
    {
        return Err("Фото слишком велико или имеет неподдерживаемый заголовок. Для редактора нужно не более 32 мегапикселей.".into());
    }
    Ok(Json::obj()
        .with("src", super::docview::raster_url(&b)?)
        .with("revision", &w.revision)
        .with("page_key", format!("{:016x}", p.hash))
        .with("prepared", reference(p).is_some()))
}
