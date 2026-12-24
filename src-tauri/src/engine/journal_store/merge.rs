//! Накладываем изменения знакомой модели на документ предыдущей ревизии.
//! Если поле не менялось, не добавляем в него значения по умолчанию.
use super::Json;
use std::collections::{HashMap, VecDeque};

fn identity(section: &str, v: &Json) -> String {
    let keys: &[&str] = match section {
        // Это точный ключ Journal::upsert. При ручной правке меняются date,
        // file и variant, но ячейка и источник записи остаются теми же.
        "entries" => &["group", "student", "code"],
        "groups" | "semester_periods" | "averages" | "calcs" => &["name"],
        "lessons" => &["date", "subject", "makeup", "for"],
        _ => &[],
    };
    if keys.is_empty() {
        return v.to_string();
    }
    let mut parts: Vec<Json> = keys
        .iter()
        .map(|k| match *k {
            "makeup" => Json::from(v.get(k).bool_or(false)),
            "name" if matches!(section, "calcs" | "semester_periods") => {
                Json::from(v.get(k).str_or("").trim())
            }
            _ => Json::from(v.get(k).str_or("")),
        })
        .collect();
    if section == "entries" {
        if let Some(o) = super::super::submission::Origin::read(v.get("origin")) {
            parts.extend([
                Json::from(o.student_id),
                Json::from(o.assignment_id),
                Json::from(o.submission_id),
                Json::from(o.semester),
                Json::from(o.attempt),
            ]);
        }
    }
    Json::Arr(parts).to_string()
}

fn extras(raw: &Json, model: &Json) -> bool {
    match (raw, model) {
        (Json::Obj(all), Json::Obj(was)) => all.iter().any(|(k, r)| {
            was.iter()
                .find(|(s, _)| s == k)
                .is_none_or(|(_, w)| extras(r, w))
        }),
        (Json::Arr(all), Json::Arr(was)) => {
            all.len() != was.len() || all.iter().zip(was).any(|(r, w)| extras(r, w))
        }
        _ => false,
    }
}
const AMBIG:&str="Изменение не сохранено: старый журнал содержит дополнительные поля, для которых нельзя однозначно определить запись после изменения. Ничего не перезаписано.";
pub(crate) fn overlay(raw: &Json, old: &Json, new: &Json, section: &str) -> Result<Json, String> {
    if old == new {
        return Ok(raw.clone());
    }
    Ok(match (raw, old, new) {
        (Json::Obj(all), Json::Obj(was), Json::Obj(now)) => {
            if now.iter().any(|(k, _)| !was.iter().any(|(s, _)| s == k))
                && was.iter().any(|(k, v)| {
                    !now.iter().any(|(s, _)| s == k)
                        && all
                            .iter()
                            .find(|(s, _)| s == k)
                            .is_some_and(|(_, r)| extras(r, v))
                })
            {
                return Err(AMBIG.into());
            }
            let mut out = vec![];
            for (k, v) in all {
                let key = if section.is_empty() {
                    k.as_str()
                } else {
                    section
                };
                match (
                    was.iter().find(|(s, _)| s == k),
                    now.iter().find(|(s, _)| s == k),
                ) {
                    (Some((_, a)), Some((_, b))) => out.push((k.clone(), overlay(v, a, b, key)?)),
                    (None, Some((_, b))) => out.push((k.clone(), b.clone())),
                    (None, None) => out.push((k.clone(), v.clone())),
                    (Some(_), None) => {}
                }
            }
            for (k, v) in now {
                if !all.iter().any(|(s, _)| s == k) && !was.iter().any(|(s, w)| s == k && w == v) {
                    out.push((k.clone(), v.clone()));
                }
            }
            Json::Obj(out)
        }
        (Json::Arr(all), Json::Arr(was), Json::Arr(now)) => {
            let mut raw_keys: HashMap<String, VecDeque<usize>> = HashMap::new();
            for (i, v) in all.iter().enumerate() {
                raw_keys
                    .entry(identity(section, v))
                    .or_default()
                    .push_back(i)
            }
            let mut matched = vec![false; all.len()];
            let mut by_key: HashMap<String, VecDeque<(usize, usize)>> = HashMap::new();

            for (i, v) in was.iter().enumerate() {
                let k = identity(section, v);
                if let Some(ri) = raw_keys.get_mut(&k).and_then(|q| q.pop_front()) {
                    matched[ri] = true;
                    by_key.entry(k).or_default().push_back((i, ri))
                }
            }
            let mut new_by_key: HashMap<String, Vec<&Json>> = HashMap::new();
            for item in now {
                new_by_key
                    .entry(identity(section, item))
                    .or_default()
                    .push(item);
            }
            // Одинаковая идентичность с разными дополнительными сведениями: без
            // доказуемого соответствия нельзя перенести примечание от другой попытки.
            for (k, rows) in &by_key {
                if rows.len() > 1
                    && rows.iter().any(|(i, ri)| extras(&all[*ri], &was[*i]))
                    && rows.iter().map(|(i, _)| &was[*i]).ne(new_by_key
                        .get(k)
                        .into_iter()
                        .flatten()
                        .copied())
                {
                    return Err(AMBIG.into());
                }
            }
            let links: Vec<_> = now
                .iter()
                .map(|v| {
                    by_key
                        .get_mut(&identity(section, v))
                        .and_then(|q| q.pop_front())
                })
                .collect();
            // При новом идентификаторе и удалении другого не угадываем, было это
            // переименование или замена студента. Удаление без замены допустимо.
            if links.iter().any(Option::is_none)
                && by_key
                    .values()
                    .flatten()
                    .any(|(i, ri)| extras(&all[*ri], &was[*i]))
            {
                return Err(AMBIG.into());
            }
            let mut out: Vec<_> = now
                .iter()
                .zip(links)
                .map(|(b, p)| match p {
                    Some((i, ri)) => overlay(&all[ri], &was[i], b, section),
                    None => Ok(b.clone()),
                })
                .collect::<Result<_, String>>()?;
            // Пропущенные старой типизированной моделью записи не удаляются молча.
            for (i, v) in all.iter().enumerate().filter(|(i, _)| !matched[*i]) {
                out.insert(i.min(out.len()), v.clone())
            }
            Json::Arr(out)
        }
        _ => new.clone(),
    })
}
