//! Учебные данные переносятся отдельно от общих настроек и ключей служб.
use super::{Core, Json, Parts};
use std::collections::BTreeSet;

const LIST_KEYS: [&str; 2] = ["subjects", "programs"];
const SET_KEYS: [&str; 4] = ["set_subjects", "set_instructions", "learning_links", "rubrics"];
const MAP_KEYS: [&str; 6] = [
    "attestation_rules",
    "set_subjects",
    "set_instructions",
    "learning_links",
    "rubrics",
    "learning_catalogs",
];

pub(super) fn remove_from(settings: &mut Json) {
    for k in LIST_KEYS.into_iter().chain(MAP_KEYS) {
        settings.remove(k);
    }
}

pub(super) fn preserve_in(settings: &mut Json, current: &Json) {
    for k in LIST_KEYS.into_iter().chain(MAP_KEYS) {
        settings.set(k, current.get(k).clone());
    }
}

pub(super) fn section(settings: &Json) -> Json {
    let mut out = Json::obj();
    for k in LIST_KEYS.into_iter().chain(MAP_KEYS) {
        if !settings.get(k).is_null() {
            out.set(k, settings.get(k).clone());
        }
    }
    out
}

pub(super) fn has_data(data: &Json) -> bool {
    LIST_KEYS.iter().any(|k| !data.get(k).as_arr().is_empty())
        || MAP_KEYS.iter().any(|k| !data.get(k).as_obj().is_empty())
}

pub(super) fn validate(data: &Json) -> Result<(), String> {
    let bad = |key| format!("Повреждён учебный раздел: {key}");
    let strings =
        |value: &Json| matches!(value, Json::Arr(v) if v.iter().all(|x| x.as_str().is_some()));
    if !matches!(data, Json::Obj(_)) {
        return Err(bad("curriculum.json"));
    }
    for k in LIST_KEYS {
        if !data.get(k).is_null() && !strings(data.get(k)) {
            return Err(bad(k));
        }
    }
    for k in MAP_KEYS {
        if !matches!(data.get(k), Json::Null | Json::Obj(_)) {
            return Err(bad(k));
        }
        let mut keys = BTreeSet::new();
        for (name, value) in data.get(k).as_obj() {
            let valid = match k {
                "attestation_rules" => super::super::attestation::validate(value).is_ok(),
                "set_subjects" => value.as_str().is_some(),
                "set_instructions" => value.as_str().is_some_and(|s| s.chars().count() <= 16_000),
                "learning_catalogs" => matches!(value, Json::Arr(rows) if {
                    let mut codes = BTreeSet::new();
                    rows.iter().all(|r| r.get("code").as_str().is_some_and(|s| !s.trim().is_empty() && codes.insert(s)))
                }),
                "learning_links" => {
                    value
                        .get("subject")
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty())
                        && strings(value.get("codes"))
                }
                "rubrics" => matches!(value.get("items"), Json::Arr(_)),
                _ => false,
            };
            if name.trim().is_empty() || !keys.insert(name) || !valid {
                return Err(bad(k));
            }
        }
    }
    Ok(())
}

pub(super) fn counts(data: &Json) -> [(&'static str, usize); 8] {
    [
        ("subjects", data.get("subjects").as_arr().len()),
        ("programs", data.get("programs").as_arr().len()),
        ("catalogs", data.get("learning_catalogs").as_obj().len()),
        (
            "competencies",
            data.get("learning_catalogs")
                .as_obj()
                .iter()
                .map(|(_, rows)| rows.as_arr().len())
                .sum(),
        ),
        ("assignments", data.get("set_subjects").as_obj().len()),
        ("set_instructions", data.get("set_instructions").as_obj().len()),
        ("learning_links", data.get("learning_links").as_obj().len()),
        ("rubrics", data.get("rubrics").as_obj().len()),
    ]
}

fn restrict_map(data: &mut Json, k: &str, allowed: &BTreeSet<String>) {
    if let Some(Json::Obj(entries)) = data.get_mut(k) {
        entries.retain(|(id, _)| allowed.contains(id));
    }
}

// При частичной выгрузке отбираем то, на что ссылаются выбранные работы
// и группы. Ключ набора (шифр, область действия, семестр) не зависит от пути.
pub(super) fn export_section(core: &Core, settings: &Json, parts: &Parts) -> Json {
    let mut out = section(settings);
    let work_filter = parts.works.as_ref().filter(|_| parts.session);
    let group_filter = parts.groups.as_ref().filter(|_| parts.journal);
    if work_filter.is_none() && group_filter.is_none() {
        return out;
    }
    let mut ids = BTreeSet::new();
    let mut programs = BTreeSet::new();
    let mut subjects = BTreeSet::new();
    let mut seen_groups = BTreeSet::new();
    let ws = core.ws.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(paths) = work_filter {
        for w in ws.works.iter().filter(|w| paths.contains(&w.path)) {
            seen_groups.insert(w.group.clone());
            if let Some(set) = core.set_for_work(&ws, w) {
                ids.insert(set.id.clone());
            }
        }
    } else if parts.session {
        for w in ws
            .works
            .iter()
            .filter(|w| group_filter.is_none_or(|gs| gs.contains(&w.group)))
        {
            seen_groups.insert(w.group.clone());
            if let Some(set) = core.set_for_work(&ws, w) {
                ids.insert(set.id.clone());
            }
        }
    }
    let j = core.journal.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(groups) = group_filter {
        for group in groups {
            seen_groups.insert(group.clone());
            let program = j.program_of(group);
            let topics = j.topics.get(group);
            subjects.extend(
                topics
                    .into_iter()
                    .flat_map(|t| t.values())
                    .map(|t| t.subject.clone())
                    .filter(|s| !s.is_empty()),
            );
            for set in &ws.sets {
                let topic = set.topic();
                let named = !set.scope.is_empty() && (set.scope == *group || set.scope == program);
                let used = set.scope.is_empty() && topics.is_some_and(|ts| ts.contains_key(&topic));
                if named || used {
                    ids.insert(set.id.clone());
                }
            }
        }
    }
    programs.extend(
        seen_groups
            .iter()
            .map(|g| j.program_of(g))
            .filter(|p| !p.is_empty()),
    );
    let known_programs = settings.get("programs").str_list();
    programs.extend(
        ws.sets
            .iter()
            .filter(|s| ids.contains(&s.id) && known_programs.contains(&s.scope))
            .map(|s| s.scope.clone()),
    );
    subjects.extend(
        ids.iter()
            .map(|id| settings.get("set_subjects").get(id).str_or(""))
            .filter(|s| !s.is_empty()),
    );
    for k in SET_KEYS {
        restrict_map(&mut out, k, &ids);
    }
    restrict_map(&mut out, "learning_catalogs", &subjects);
    restrict_map(&mut out, "attestation_rules", &subjects);
    out.set("subjects", subjects.into_iter().collect::<Vec<_>>());
    out.set("programs", programs.into_iter().collect::<Vec<_>>());
    out
}

fn union_list(current: &Json, incoming: &Json) -> Vec<String> {
    let mut values = current.str_list();
    for v in incoming.str_list() {
        if !v.is_empty() && !values.contains(&v) {
            values.push(v);
        }
    }
    values
}

/// Объединение по дисциплине, коду результата и полному ключу набора.
/// Даже в режиме обновления совпадений отсутствующее в пакете не удаляется.
pub(super) fn apply(settings: &mut Json, incoming: &Json, update: bool) -> usize {
    let mut conflicts = 0;
    for k in LIST_KEYS {
        settings.set(k, union_list(settings.get(k), incoming.get(k)));
    }
    let mut catalogs = object(settings.get("learning_catalogs"));
    for (name, catalog) in incoming.get("learning_catalogs").as_obj() {
        let mut rows = catalogs.get(name).as_arr().to_vec();
        for row in catalog.as_arr() {
            if let Some(old) = rows.iter_mut().find(|r| r.get("code") == row.get("code")) {
                if old != row {
                    if update {
                        *old = row.clone();
                    } else {
                        conflicts += 1;
                    }
                }
            } else {
                rows.push(row.clone());
            }
        }
        catalogs.set(name, rows);
    }
    let mut subjects = settings.get("subjects").str_list();
    let mut mapping = object(settings.get("set_subjects"));
    let mut blocked = BTreeSet::new();
    for (id, name) in incoming.get("set_subjects").as_obj() {
        let old = mapping.get(id);
        if !update && old.as_str().is_some_and(|s| !s.is_empty()) && old != name {
            conflicts += 1;
            blocked.insert(id);
        } else {
            mapping.set(id, name.clone());
        }
    }
    for name in
        catalogs
            .as_obj()
            .iter()
            .map(|(name, _)| name)
            .chain(incoming.get("attestation_rules").as_obj().iter().map(|(name, _)| name))
            .chain(mapping.as_obj().iter().filter_map(|(_, name)| match name {
                Json::Str(s) => Some(s),
                _ => None,
            }))
    {
        if !name.is_empty() && !subjects.contains(name) {
            subjects.push(name.clone());
        }
    }
    for k in ["learning_links", "rubrics", "set_instructions", "attestation_rules"] {
        let mut dest = object(settings.get(k));
        for (id, value) in incoming.get(k).as_obj() {
            if k != "attestation_rules" && blocked.contains(id) {
                continue;
            }
            if k == "learning_links" && mapping.get(id).as_str() != value.get("subject").as_str() {
                // Устаревший выбор из другой РПД не восстанавливаем как действующую связь.
                continue;
            }
            let old = dest.get(id);
            let inactive = k == "learning_links" && old.get("subject") != value.get("subject");
            if old.is_null() || inactive || update {
                dest.set(id, value.clone());
            } else if old != value {
                conflicts += 1;
            }
        }
        settings.set(k, dest);
    }
    settings.set("subjects", subjects);
    settings.set("learning_catalogs", catalogs);
    settings.set("set_subjects", mapping);
    conflicts
}

fn object(value: &Json) -> Json {
    if matches!(value, Json::Obj(_)) {
        value.clone()
    } else {
        Json::obj()
    }
}
