//! Состав бинарника, в отличие от выбранного пользователем профиля полной версии.
//! Ни профиль, ни импорт настроек не могут расширить состав автономной сборки.
use super::{app_mode::Mode, json::Json};

#[cfg(all(feature = "journal-only", feature = "checking-only"))]
compile_error!("journal-only и checking-only несовместимы; для полной сборки опустите оба флага");

pub(super) const FIXED: Option<Mode> = if cfg!(feature = "journal-only") {
    Some(Mode::Journal)
} else if cfg!(feature = "checking-only") {
    Some(Mode::Checking)
} else {
    None
};
pub(super) const FULL: bool = FIXED.is_none();

// Нативный маркер используется проверкой установщика и обновлением. Он не
// зависит от названия файла: в каталоге установки exe всегда имеет общее имя.
pub(super) const MARKER: &str = match FIXED {
    Some(Mode::Journal) => "PROVERKA_EDITION=journal;",
    Some(Mode::Checking) => "PROVERKA_EDITION=checking;",
    _ => "PROVERKA_EDITION=full;",
};

pub(super) const NEED_FULL: &str = "В этой сборке нет нужного модуля. Установите полную версию Proverka-Setup.exe. Данные останутся в той же папке.";

// Обновление вида, сброс настроек или импорт в одном модуле не должны
// сбрасывать параметры другого модуля в том же каталоге данных.
pub(super) fn hidden_setting(key: &str) -> bool {
    if FULL { return false; }
    match key {
        "journal_auto" | "journal_manual" => true,
        "journal_opts" | "attestation_rules" | "reminders" => cfg!(feature = "checking-only"),
        "providers" | "active_provider" | "protected_service_credentials" | "mode" | "concurrency"
        | "reuse_copies" | "answer_style" | "learn" | "max_work_chars" | "links" | "media"
        | "penalties" | "caps" | "variant_missing_cap" | "rules" | "completeness_rules"
        | "criteria" | "custom_markers" | "extra_instructions" | "double_check" | "set_subjects"
        | "set_instructions" | "learning_links" | "rubrics" | "free_rubric" | "blind_review" | "subject_checks"
        | "archive" | "moodle_ws" | "llama" | "cache_results" | "compress" | "privacy"
        | "chat_layout" | "chat_retention_days" | "chat_stt" | "perf" | "mcp_servers" | "sound_scheme" | "sound_bindings" | "sound_library" =>
            cfg!(feature = "journal-only"),
        _ => false,
    }
}

pub(super) fn filter_patch(patch: &mut Json) {
    patch.remove("app_mode");
    patch.remove("app_edition");
    if !FULL {
        if let Json::Obj(rows) = patch {
            rows.retain(|(k, _)| !hidden_setting(k));
        }
    }
}

pub(super) fn preserve_hidden(next: &mut Json, current: &Json) {
    if FULL { return; }
    filter_patch(next);
    for (key, value) in current.as_obj() {
        if hidden_setting(key) {
            next.set(key, value.clone());
        }
    }
}


/// В файле журнала также лежит общий справочник студентов и групп.
/// При сохранении в Проверке берём оценки, посещаемость, правила и даже
/// ещё неизвестные поля из текущего файла без обратной сериализации типов.
#[cfg(feature = "checking-only")]
pub(super) fn roster_only(path: &std::path::Path, incoming: &Json) -> Result<Option<Json>, String> {
    let (mut current, mut changed) = match super::journal_store::read(path) {
        Ok(text) => (super::journal::Journal::parse_document(&text)?, false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound =>
            (Json::obj().with("entries", Json::arr()), true),
        Err(e) => return Err(format!("Не удалось прочитать список группы: {e}")),
    };
    for key in ["groups", "rosters", "assigned", "teams", "emails", "aliases", "profile_names", "variant_is_number"] {
        let value = incoming.get(key);
        if !value.is_null() && current.get(key) != value {
            current.set(key, value.clone());
            changed = true;
        }
    }
    Ok(changed.then_some(current))
}
