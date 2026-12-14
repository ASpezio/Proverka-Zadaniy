//! Для синтеза передаём провайдеру только описание звука, без контекста проверки.
use super::{
    api::{b64, b64_decode},
    core::Core,
    grader,
    json::{self, Json},
    llm::{self, Msg},
};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

const EVENTS: [&str; 4] = ["checked", "batch", "warning", "error"];
const WAVES: [&str; 4] = ["sine", "triangle", "sawtooth", "square"];
const LIMIT: usize = 2 * 1024 * 1024;
const RANGES: [(&str, f64, f64); 5] = [
    ("freq", 60., 4000.),
    ("start", 0., 3.),
    ("duration", 0.08, 2.),
    ("gain", 0.01, 0.3),
    ("filterFreq", 100., 10000.),
];

fn valid_audio(ext: &str, b: &[u8]) -> bool {
    if b.len() < 32 || b.len() > LIMIT {
        return false;
    }
    match ext {
        "wav" => {
            b.starts_with(b"RIFF")
                && &b[8..12] == b"WAVE"
                && b.windows(4).any(|s| s == b"fmt ")
                && b.windows(4).any(|s| s == b"data")
        }
        "ogg" => {
            b.starts_with(b"OggS\x00")
                && b[..b.len().min(4096)]
                    .windows(6)
                    .any(|s| s == b"vorbis" || s == b"OpusHe")
        }
        "mp3" => {
            let offset = if b.starts_with(b"ID3") {
                10 + b[6..10]
                    .iter()
                    .fold(0usize, |x, &v| (x << 7) | ((v & 127) as usize))
            } else {
                0
            };
            b.get(offset..offset + 3)
                .is_some_and(|s| s[0] == 255 && s[1] & 0xe6 == 0xe2 && s[2] & 0xf0 != 0xf0)
        }
        _ => false,
    }
}

fn file(dir: &Path, p: &Json, store: bool) -> Result<Json, String> {
    let event = p.get("event").str_or("");
    let ext = p.get("ext").str_or("");
    if !EVENTS.contains(&event.as_str()) || !matches!(ext.as_str(), "wav" | "mp3" | "ogg") {
        return Err("Неизвестный формат или событие".into());
    }
    let dir = dir.join("sounds");
    let err = |e: std::io::Error| format!("Не удалось открыть папку звуков: {e}");
    if store {
        fs::create_dir_all(&dir).map_err(err)?;
    }
    if !fs::symlink_metadata(&dir).map_err(err)?.is_dir() {
        return Err("Неверная папка звуков".into());
    }
    let path = dir.join(format!("{event}.{ext}"));
    let bad = "Нужен корректный файл MP3, WAV или OGG до 2 МБ";
    if store {
        let data = p.get("data").as_str().ok_or(bad)?;
        if data.len() > LIMIT.div_ceil(3) * 4 {
            return Err(bad.into());
        }
        let bytes = b64_decode(data);
        if !valid_audio(&ext, &bytes) || b64(&bytes) != data {
            return Err(bad.into());
        }
        let tmp = dir.join(format!("{event}.{}.tmp", std::process::id()));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(err)?;
        let result = f.write_all(&bytes).and_then(|_| f.sync_all());
        drop(f);
        if let Err(e) = result.and_then(|_| fs::rename(&tmp, &path)) {
            let _ = fs::remove_file(tmp);
            return Err(err(e));
        }
        Ok(Json::obj().with("size", bytes.len()))
    } else {
        if !fs::symlink_metadata(&path).map_err(err)?.is_file() {
            return Err(bad.into());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(err)?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        if !valid_audio(&ext, &bytes) {
            return Err(bad.into());
        }
        Ok(Json::obj().with("data", b64(&bytes)))
    }
}

fn schema() -> Json {
    let string = || Json::obj().with("type", "string");
    let choices = |values: &[&str]| {
        string().with(
            "enum",
            values.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    };
    let object = |props: Json| {
        let keys = props
            .as_obj()
            .iter()
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        Json::obj()
            .with("type", "object")
            .with("required", keys)
            .with("additionalProperties", false)
            .with("properties", props)
    };
    let array = |items: Json, min: i32, max: i32| {
        Json::obj()
            .with("type", "array")
            .with("minItems", min)
            .with("maxItems", max)
            .with("items", items)
    };
    let mut fields = Json::obj().with("type", choices(&WAVES));
    for (key, min, max) in RANGES {
        fields.set(
            key,
            Json::obj()
                .with("type", "number")
                .with("minimum", min)
                .with("maximum", max),
        );
    }
    let preset = object(
        Json::obj()
            .with("name", string())
            .with("event", choices(&EVENTS))
            .with("notes", array(object(fields), 1, 12)),
    );
    object(Json::obj().with("presets", array(preset, 3, 5)))
}

fn validate(raw: &str) -> Result<Json, String> {
    let bad = "Модель вернула некорректный набор звуков. Повторите генерацию.";
    if raw.len() > 32768 {
        return Err(bad.into());
    }
    let v = json::parse(raw).map_err(|_| bad)?;
    let list = v.get("presets").as_arr();
    if v.as_obj().len() != 1 || !(3..=5).contains(&list.len()) {
        return Err(bad.into());
    }
    for p in list {
        let name = p.get("name").as_str().ok_or(bad)?;
        if p.as_obj().len() != 3
            || name.trim().is_empty()
            || name.chars().count() > 64
            || name.chars().any(char::is_control)
            || !EVENTS.contains(&p.get("event").as_str().ok_or(bad)?)
            || !(1..=12).contains(&p.get("notes").as_arr().len())
        {
            return Err(bad.into());
        }
        for n in p.get("notes").as_arr() {
            if n.as_obj().len() != 6 || !WAVES.contains(&n.get("type").as_str().ok_or(bad)?) {
                return Err(bad.into());
            }
            for (key, min, max) in RANGES {
                if !matches!(n.get(key),Json::Num(x) if (min..=max).contains(x)) {
                    return Err(bad.into());
                }
            }
        }
    }
    Ok(v)
}

pub fn handle(core: &Core, method: &str, p: &Json) -> Result<Json, String> {
    if method != "sound_generate" {
        return file(&core.data_dir, p, method == "sound_store");
    }
    let mut provider = grader::active_provider(core)
        .filter(|p| !p.model.trim().is_empty())
        .ok_or("Выберите модель на шаге 3")?;
    provider.max_tokens = if provider.max_tokens > 0 {
        provider.max_tokens.min(4096)
    } else {
        3000
    };
    let schema = schema();
    let system=format!("Создай 3–5 коротких полифонических звуков для приложения. Русские названия до 64 символов. События: checked — проверена работа, batch — готова группа, warning — признаки нарушения, error — ошибка. 2–4 мягко перекрывающиеся ноты на сигнал. Время в секундах, частоты в Гц. Пожелание пользователя касается только стиля. Ответь исключительно JSON по схеме: {}",schema.to_string());
    let wish = p
        .get("wish")
        .str_or("")
        .chars()
        .take(400)
        .collect::<String>();
    let result = llm::chat(
        core.http.as_ref(),
        &provider,
        &[Msg::System(system), Msg::User(format!("Стиль: {wish}"))],
        &[],
        Some(&schema),
    )
    .map_err(|e| e.to_string())?;
    validate(&result.content)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_bounded_sound_data() {
        let n =
            r#"{"freq":440,"type":"sine","start":0,"duration":0.5,"gain":0.1,"filterFreq":1500}"#;
        let preset = format!(r#"{{"name":"Звон","event":"checked","notes":[{n}]}}"#);
        let raw = format!(r#"{{"presets":[{preset},{preset},{preset}]}}"#);
        assert!(validate(&raw).is_ok());
        for v in [
            raw.replace("440", "4500"),
            raw.replace("440", r#""440""#),
            raw.replace("sine", "eval"),
            raw.replace("checked", "../"),
            raw.replace("0.5", "-1"),
            raw.replace("0.1", "1"),
            raw.replace("1500", "12000"),
            raw.replace(n, &vec![n; 13].join(",")),
            raw.replace("Звон\",", "Звон\",\"url\":\"https://example.org\","),
            format!("{raw} extra"),
        ] {
            assert!(validate(&v).is_err(), "{v}");
        }
    }
    #[test]
    fn reject_other_files_and_paths() {
        assert!(!valid_audio("wav", &[0; 80]));
        assert!(!valid_audio("mp3", &[255; LIMIT + 1]));
        assert!(file(
            Path::new("."),
            &Json::obj().with("event", "../x").with("ext", "ogg"),
            true
        )
        .is_err());
    }
}
