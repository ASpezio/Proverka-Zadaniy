//! Один лист/ячейка или запись на строку. Пустые и отсутствующие контейнеры,
//! порядок и дополнительные поля различимы при обратном экспорте.
use super::{Json, ResultS};
use rusqlite::{Connection, Transaction};
use std::collections::{BTreeMap, HashMap};

type Key = (String, Vec<String>);
#[derive(PartialEq)]
struct Row {
    ord: i64,
    kind: i64,
    value: Option<String>,
}
type Records = BTreeMap<Key, Row>;
const TABLES: [&str; 6] = [
    "structure",
    "grade_entries",
    "study_groups",
    "roster_students",
    "study_topics",
    "attendance_cells",
];
fn table(sec: &str, depth: usize) -> usize {
    match (sec, depth) {
        ("entries", 1) => 1,
        ("groups", 1) => 2,
        ("rosters", 2) => 3,
        ("topics", 2) => 4,
        ("attendance", 3) => 5,
        _ => 0,
    }
}
pub(super) fn schema(tx: &Transaction<'_>) -> ResultS<()> {
    for name in TABLES {
        tx.execute_batch(&format!("CREATE TABLE {name} (
            section TEXT NOT NULL, depth INTEGER NOT NULL CHECK(depth BETWEEN 0 AND 3),
            k1 TEXT NOT NULL,k2 TEXT NOT NULL,k3 TEXT NOT NULL, ord INTEGER NOT NULL CHECK(ord>=0),
            kind INTEGER NOT NULL CHECK(kind BETWEEN 0 AND 2), value TEXT,
            CHECK ((kind=0 AND value IS NOT NULL AND json_valid(value)) OR (kind!=0 AND value IS NULL)),
            PRIMARY KEY(section,depth,k1,k2,k3)
        ) STRICT, WITHOUT ROWID;")).map_err(super::sql)?;
    }
    tx.execute_batch("CREATE INDEX grade_lookup ON grade_entries(json_extract(value,'$.group'),json_extract(value,'$.student'),json_extract(value,'$.code'),json_extract(value,'$.date'));
        CREATE INDEX group_lookup ON study_groups(json_extract(value,'$.name'));
        CREATE INDEX roster_lookup ON roster_students(k1,json_extract(value,'$'));
        CREATE INDEX topic_scope ON study_topics(k1,json_extract(value,'$.subject'),json_extract(value,'$.semester'),k2);
        CREATE INDEX attendance_by_date ON attendance_cells(k1,k3,k2);
        CREATE TABLE journal_revision(singleton INTEGER PRIMARY KEY CHECK(singleton=1), revision INTEGER NOT NULL CHECK(revision>=0), epoch1 INTEGER NOT NULL, epoch2 INTEGER NOT NULL) STRICT;
        INSERT INTO journal_revision VALUES(1,0,random(),random());").map_err(super::sql)
}
fn levels(section: &str) -> &'static [i64] {
    match section {
        "entries" | "groups" | "semester_periods" => &[2],
        "rosters"
        | "assigned_subjects"
        | "lessons"
        | "averages"
        | "calcs"
        | "attestation_history" => &[1, 2],
        "topics" | "assigned" | "teams" | "emails" | "aliases" | "profile_names" => &[1, 1],
        "attendance" => &[1, 1, 1],
        "unassigned_rules" => &[1],
        _ => &[],
    }
}
fn flatten(doc: &Json) -> ResultS<Records> {
    fn walk(
        rows: &mut Records,
        sec: &str,
        path: &mut Vec<String>,
        ord: usize,
        value: &Json,
    ) -> ResultS<()> {
        let kind = match (levels(sec).get(path.len()), value) {
            (Some(1), Json::Obj(_)) => 1,
            (Some(2), Json::Arr(_)) => 2,
            _ => 0,
        };
        if rows
            .insert(
                (sec.into(), path.clone()),
                Row {
                    ord: ord as i64,
                    kind,
                    value: (kind == 0).then(|| value.to_string()),
                },
            )
            .is_some()
        {
            return Err(
                "Повторяющийся ключ в журнале; исходный файл оставлен без изменений".into(),
            );
        }
        if kind == 1 {
            for (i, (k, v)) in value.as_obj().iter().enumerate() {
                path.push(k.clone());
                walk(rows, sec, path, i, v)?;
                path.pop();
            }
        }
        if kind == 2 {
            for (i, v) in value.as_arr().iter().enumerate() {
                path.push(i.to_string());
                walk(rows, sec, path, i, v)?;
                path.pop();
            }
        }
        Ok(())
    }
    let mut rows = Records::new();
    for (i, (s, v)) in doc.as_obj().iter().enumerate() {
        walk(&mut rows, s, &mut Vec::new(), i, v)?
    }
    Ok(rows)
}

const ROSTER_KEYS: &[&str] = &[
    "groups",
    "rosters",
    "assigned",
    "teams",
    "emails",
    "aliases",
    "profile_names",
    "variant_is_number",
];
fn scope_filter(roster: bool) -> String {
    if !roster {
        return String::new();
    }
    format!(
        " WHERE section IN ({})",
        ROSTER_KEYS
            .iter()
            .map(|k| format!("'{k}'"))
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn roster_table(t: usize) -> bool {
    matches!(t, 0 | 2 | 3)
}
/// На диске меняются только изменённые строки. Для совместимости с текущей моделью
/// журнала пока сравниваем карты в памяти; это не обещание O(1) на всю операцию.
pub(super) fn replace(tx: &Transaction<'_>, before: Option<&Json>, after: &Json) -> ResultS<bool> {
    apply(tx, before, after, false)
}
pub(super) fn apply(
    tx: &Transaction<'_>,
    before: Option<&Json>,
    after: &Json,
    roster: bool,
) -> ResultS<bool> {
    let mut old = match before {
        Some(doc) => flatten(doc)?,
        None => Records::new(),
    };
    let mut new = flatten(after)?;
    if roster {
        // Не готовим ни одного SELECT/UPDATE персональных данных закрытых разделов.
        // Старые позиции берём только у доступных ключей; max касается числовых
        // порядковых позиций, не содержимого чужих разделов.
        for map in [&mut old, &mut new] {
            map.retain(|(s, _), _| ROSTER_KEYS.contains(&s.as_str()))
        }
        let mut positions = HashMap::<String, i64>::new();
        let mut stmt = tx
            .prepare(&format!(
                "SELECT section,ord FROM structure{} AND depth=0",
                scope_filter(true)
            ))
            .map_err(super::sql)?;
        let mut rows = stmt.query([]).map_err(super::sql)?;
        while let Some(r) = rows.next().map_err(super::sql)? {
            positions.insert(r.get(0).map_err(super::sql)?, r.get(1).map_err(super::sql)?);
        }
        let mut last: i64 = tx
            .query_row(
                "SELECT COALESCE(max(ord),-1) FROM structure WHERE depth=0",
                [],
                |r| r.get(0),
            )
            .map_err(super::sql)?;
        for map in [&mut old, &mut new] {
            for ((s, _), r) in map.iter_mut().filter(|((_, p), _)| p.is_empty()) {
                r.ord = *positions.entry(s.clone()).or_insert_with(|| {
                    last += 1;
                    last
                });
            }
        }
    }
    if !roster && before.is_some() {
        let mut stmt = tx
            .prepare("SELECT section,ord FROM structure WHERE depth=0")
            .map_err(super::sql)?;
        let mut rows = stmt.query([]).map_err(super::sql)?;
        while let Some(row) = rows.next().map_err(super::sql)? {
            if let Some(r) = old.get_mut(&(row.get::<_, String>(0).map_err(super::sql)?, vec![])) {
                r.ord = row.get(1).map_err(super::sql)?;
            }
        }
    }
    if new == old {
        return Ok(false);
    }
    for (ti, t) in TABLES.iter().enumerate() {
        if roster && !roster_table(ti) {
            continue;
        }
        let mut del = tx
            .prepare(&format!(
                "DELETE FROM {t} WHERE section=?1 AND depth=?2 AND k1=?3 AND k2=?4 AND k3=?5"
            ))
            .map_err(super::sql)?;
        let mut put=tx.prepare(&format!("INSERT INTO {t} VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
            ON CONFLICT(section,depth,k1,k2,k3) DO UPDATE SET ord=excluded.ord,kind=excluded.kind,value=excluded.value")).map_err(super::sql)?;
        for (sec, p) in old.keys().filter(|(s, p)| table(s, p.len()) == ti) {
            if !new.contains_key(&(sec.clone(), p.clone())) {
                del.execute(rusqlite::params![
                    sec,
                    p.len() as i64,
                    at(p, 0),
                    at(p, 1),
                    at(p, 2)
                ])
                .map_err(super::sql)?;
            }
        }
        for (k, v) in new.iter().filter(|((s, p), _)| table(s, p.len()) == ti) {
            if old.get(k) == Some(v) {
                continue;
            }
            let (sec, p) = k;
            put.execute(rusqlite::params![
                sec,
                p.len() as i64,
                at(p, 0),
                at(p, 1),
                at(p, 2),
                v.ord,
                v.kind,
                v.value
            ])
            .map_err(super::sql)?;
        }
    }
    tx.execute(
        "UPDATE journal_revision SET revision=revision+1 WHERE singleton=1",
        [],
    )
    .map_err(super::sql)?;
    Ok(true)
}
fn at(p: &[String], i: usize) -> &str {
    p.get(i).map_or("", String::as_str)
}
pub(super) fn reconstruct(db: &Connection) -> ResultS<Json> {
    project(db, false)
}
pub(super) fn project(db: &Connection, roster: bool) -> ResultS<Json> {
    type Children = HashMap<Vec<String>, Vec<(i64, String, i64, Option<String>)>>;
    let mut tree = Children::new();
    let mut total = 0usize;
    for (ti, t) in TABLES.iter().enumerate() {
        if roster && !roster_table(ti) {
            continue;
        }
        let mut stmt = db
            .prepare(&format!(
                "SELECT section,depth,k1,k2,k3,ord,kind,value FROM {t}{}",
                scope_filter(roster)
            ))
            .map_err(super::sql)?;
        let mut rows = stmt.query([]).map_err(super::sql)?;
        while let Some(row) = rows.next().map_err(super::sql)? {
            let sec: String = row.get(0).map_err(super::sql)?;
            let depth = row.get::<_, u32>(1).map_err(super::sql)? as usize;
            if depth > 3 || table(&sec, depth) != ti {
                return Err("Повреждена структура базы журнала".into());
            }
            let mut path = vec![sec];
            for i in 0..depth {
                path.push(row.get(2 + i).map_err(super::sql)?);
            }
            let k = path.pop().ok_or("Пустой путь строки")?;
            let value: Option<String> = row.get(7).map_err(super::sql)?;
            total = total.saturating_add(
                k.len()
                    + value.as_ref().map_or(0, String::len)
                    + path.iter().map(String::len).sum::<usize>()
                    + 12,
            );
            if total > 512 << 20 {
                return Err("Слишком большой журнал для открытия в этой версии".into());
            }
            tree.entry(path).or_default().push((
                row.get(5).map_err(super::sql)?,
                k,
                row.get(6).map_err(super::sql)?,
                value,
            ));
        }
    }
    fn build(tree: &mut Children, path: &mut Vec<String>, kind: i64) -> ResultS<Json> {
        let mut children = tree.remove(path).unwrap_or_default();
        children.sort_unstable_by_key(|r| r.0);
        let mut obj = vec![];
        let mut arr = vec![];
        let mut previous = -1;
        for (i, (ord, k, ck, v)) in children.into_iter().enumerate() {
            if ord <= previous || kind == 2 && (ord != i as i64 || k != i.to_string()) {
                return Err("Нарушен порядок записей журнала".into());
            }
            previous = ord;
            path.push(k.clone());
            let value = match ck {
                1 | 2 => build(tree, path, ck)?,
                0 => super::super::json::parse(v.as_deref().ok_or("Нет значения в строке")?)?,
                _ => return Err("Неизвестный тип строки журнала".into()),
            };
            path.pop();
            if kind == 1 {
                obj.push((k, value));
            } else {
                arr.push(value);
            }
        }
        Ok(if kind == 1 {
            Json::Obj(obj)
        } else {
            Json::Arr(arr)
        })
    }
    let mut doc = build(&mut tree, &mut vec![], 1)?;
    if roster {
        doc.set("entries", Json::arr());
    }
    if !tree.is_empty() {
        return Err("В журнале есть потерянные связи".into());
    }
    super::validate(&doc)?;
    Ok(doc)
}
