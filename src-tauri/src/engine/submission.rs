//! Связь между проверкой, подтверждёнными авторами и записью журнала.
//! Номера w1, w2… меняются при открытии сеанса; ФИО и шифр столбца можно изменить.
use super::{
    journal::{Entry, Journal},
    json::Json,
    operations::digest,
};

pub(super) fn source_id(previous: &str, path: &str, content: &str) -> String {
    // Равный текст в двух загруженных файлах не означает одну и ту же сдачу.
    digest(format!("submission\0{previous}\0{path}\0{content}").as_bytes())
}

#[derive(Clone, Debug)]
pub struct Author {
    pub id: String,
    pub name: String,
}

impl Author {
    pub(super) fn to_json(&self) -> Json {
        Json::obj().with("id", &self.id).with("name", &self.name)
    }

    pub(super) fn read(row: &Json) -> Option<Self> {
        let id = row.get("id").str_or("");
        let name = row.get("name").str_or("");
        (!id.is_empty() && !name.trim().is_empty()).then_some(Self { id, name })
    }
}

#[derive(Clone, Debug)]
pub struct Origin {
    pub revision: String,
    pub submission_id: String,
    pub student_id: String,
    pub assignment_id: String,
    pub semester: String,
    pub attempt: i64,
    pub history: Vec<Json>,
}

impl Origin {
    pub(super) fn to_json(&self) -> Json {
        Json::obj()
            .with("revision", &self.revision)
            .with("submission_id", &self.submission_id)
            .with("student_id", &self.student_id)
            .with("assignment_id", &self.assignment_id)
            .with("semester", &self.semester)
            .with("attempt", self.attempt)
            .with("history", self.history.clone())
    }

    pub(super) fn read(row: &Json) -> Option<Self> {
        let submission_id = row.get("submission_id").str_or("");
        let student_id = row.get("student_id").str_or("");
        let assignment_id = row.get("assignment_id").str_or("");
        if submission_id.is_empty() || student_id.is_empty() || assignment_id.is_empty() {
            return None;
        }
        Some(Self {
            revision: row.get("revision").str_or(""),
            submission_id,
            student_id,
            assignment_id,
            semester: row.get("semester").str_or(""),
            attempt: row.get("attempt").i64_or(1).max(1),
            history: row.get("history").as_arr().to_vec(),
        })
    }

    fn same_work(&self, other: &Self) -> bool {
        self.submission_id == other.submission_id
            && self.assignment_id == other.assignment_id
            && self.semester == other.semester
    }

    fn retired(&self, other: &Self) -> bool {
        self.history.iter().any(|past| {
            past.get("submission_id").as_str() == Some(&other.submission_id)
                && past.get("semester").as_str() == Some(&other.semester)
                && past.get("assignment_id").as_str() == Some(&other.assignment_id)
        })
    }
}

pub(super) enum Placement {
    Current(String),
    Retired,
    Conflict(Json),
}

impl Journal {
    /// Для старых списков не нужна разовая миграция. После смены ФИО и слияния
    /// оба ранее сохранённых ID разрешаются в один и тот же профиль.
    pub(super) fn author(&self, group: &str, name: &str) -> Author {
        let profiles = self.profile_names.get(group);
        let id = profiles
            .and_then(|m| {
                m.iter()
                    .find(|(_, n)| n.as_str() == name)
                    .map(|(id, _)| id.clone())
            })
            .unwrap_or_else(|| {
                let mut id = digest(format!("student\0{group}\0{name}").as_bytes());
                // Прежняя фамилия могла появиться у нового студента.
                while profiles.is_some_and(|m| m.contains_key(&id)) {
                    id = digest(id.as_bytes());
                }
                id
            });
        Author {
            id,
            name: name.into(),
        }
    }

    pub(super) fn author_name(&self, group: &str, author: &Author) -> String {
        self.profile_names
            .get(group)
            .and_then(|m| m.get(&author.id))
            .unwrap_or(&author.name)
            .clone()
    }

    pub(super) fn redirect_profile(&mut self, group: &str, from: &str, to: &str) {
        let source = self.author(group, from);
        let merge = self
            .rosters
            .get(group)
            .is_some_and(|r| r.iter().any(|n| n == to))
            || self
                .entries
                .iter()
                .any(|e| e.group == group && e.student == to)
            || self
                .profile_names
                .get(group)
                .is_some_and(|m| m.values().any(|n| n == to));
        let target = merge.then(|| self.author(group, to));
        let map = self.profile_names.entry(group.into()).or_default();
        for name in map.values_mut().filter(|n| n.as_str() == from) {
            *name = to.into();
        }
        map.insert(source.id, to.into());
        if let Some(target) = target {
            map.insert(target.id, to.into());
        }
    }

    pub(super) fn merge_student_grades(&mut self, group: &str, from: &str, to: &str) {
        let id = self.author(group, to).id;
        let mut moved = Vec::new();
        self.entries.retain(|e| {
            if e.group != group || e.student != from {
                return true;
            }
            moved.push(e.clone());
            false
        });
        for mut entry in moved {
            entry.student = to.into();
            if let Some(old) = self
                .entries
                .iter()
                .find(|e| e.group == group && e.student == to && e.code == entry.code)
            {
                if old
                    .origin
                    .as_ref()
                    .zip(entry.origin.as_ref())
                    .is_some_and(|(a, b)| a.same_work(b))
                {
                    continue;
                }
                // Разные сдачи (в том числе старые записи без ID) нельзя терять при слиянии.
                entry.code = self.additional_column(group, &entry.code);
            }
            self.entries.push(entry);
        }
        for e in self
            .entries
            .iter_mut()
            .filter(|e| e.group == group && e.student == to)
        {
            if let Some(meta) = &mut e.origin {
                meta.student_id = id.clone();
            }
        }
    }

    fn additional_column(&mut self, group: &str, code: &str) -> String {
        let mut n = 2;
        loop {
            let other = format!("{} №{n}", super::journal::topic_label(code));
            if !self
                .entries
                .iter()
                .any(|e| e.group == group && e.code == other)
                && !self
                    .topics
                    .get(group)
                    .is_some_and(|m| m.contains_key(&other))
            {
                let mut t = self.topic(group, code);
                // Индивидуальная дополнительная работа не создаёт долги другим студентам.
                t.no_debt = true;
                t.no_two = true;
                t.short.clear();
                t.moodle.clear();
                t.mscale.clear();
                self.set_topic(group, &other, t);
                return other;
            }
            n += 1;
        }
    }

    /// Размещаем на временной копии журнала. До разбора всех конфликтов
    /// ни запись, ни сроки, ни история, ни файл журнала не меняются.
    pub(super) fn place_submission(
        &mut self,
        mut e: Entry,
        choices: Option<&Json>,
    ) -> Result<Placement, String> {
        let meta = e.origin.as_mut().ok_or("Нет идентификатора сдачи.")?;
        meta.student_id = self.author(&e.group, &e.student).id;
        let student = |old: &&Entry| old.group == e.group && old.student == e.student;
        let same = self
            .entries
            .iter()
            .filter(student)
            .find(|old| old.origin.as_ref().is_some_and(|link| link.same_work(meta)));
        if same.is_none()
            && self
                .entries
                .iter()
                .filter(student)
                .any(|old| old.origin.as_ref().is_some_and(|link| link.retired(meta)))
        {
            return Ok(Placement::Retired);
        }
        // У соавторов должен быть один столбец, в том числе у дополнительной работы.
        if let Some(shared) = self.entries.iter().find(|old| {
            old.group == e.group && old.origin.as_ref().is_some_and(|link| link.same_work(meta))
        }) {
            e.code = shared.code.clone();
        }
        if let Some(old) = same.or_else(|| {
            self.entries
                .iter()
                .filter(student)
                .find(|old| old.code == e.code)
        }) {
            e.code = old.code.clone();
            let linked = same.is_some();
            if linked
                && old.grade == e.grade
                && old.violation == e.violation
                && old.comment == e.comment
            {
                return Ok(Placement::Current(e.code));
            }
            if linked && old.stale_grade() {
                // Старая оценка уже перенесена в историю при смене версии.
                let origin = old.origin.as_ref().unwrap();
                meta.history = origin.history.clone();
                meta.attempt = origin.attempt;
                let code = e.code.clone();
                self.upsert(e);
                return Ok(Placement::Current(code));
            }
            let action = if let Some(decisions) = choices {
                let mut previous = old.to_json();
                // Если первая запись в этой же партии не имела checked_at,
                // её время формируется заново при повторе запроса из диалога.
                previous.remove("date");
                if let Some(Json::Arr(history)) = previous
                    .get_mut("origin")
                    .and_then(|o| o.get_mut("history"))
                {
                    for prior in history {
                        prior.remove("date");
                    }
                }
                let request = Json::obj()
                    .with("previous", previous)
                    .with("submission", &meta.submission_id)
                    .with("assignment", &meta.assignment_id)
                    .with("semester", &meta.semester)
                    .with("grade", e.grade)
                    .with("comment", &e.comment)
                    .with("violation", &e.violation);
                let key = digest(request.to_string().as_bytes());
                match decisions.get(&key).as_str() {
                    Some("replace") => "replace",
                    Some("new") if !linked => "new",
                    Some("retake") if !linked => "retake",
                    _ => {
                        return Ok(Placement::Conflict(
                            Json::obj()
                                .with("key", key)
                                .with("group", &e.group)
                                .with("student", &e.student)
                                .with("code", super::journal::topic_label(&e.code))
                                .with("old_file", &old.file)
                                .with("new_file", &e.file)
                                .with("old_grade", old.grade)
                                .with("new_grade", e.grade)
                                .with("linked", linked),
                        ))
                    }
                }
            } else if !linked && meta.assignment_id == "__free" {
                "new"
            } else if linked && old.file == e.file {
                "update"
            } else {
                return Err(format!(
                    "У {} в столбце «{}» уже есть оценка. Выберите действие в ведомости.",
                    e.student, e.code
                ));
            };
            if action == "new" {
                e.code = self.additional_column(&e.group, &e.code);
            } else {
                let mut prior = old
                    .origin
                    .as_ref()
                    .map(Origin::to_json)
                    .unwrap_or_else(Json::obj);
                prior.remove("history");
                meta.history = old
                    .origin
                    .as_ref()
                    .map(|o| o.history.clone())
                    .unwrap_or_default();
                meta.attempt = old.origin.as_ref().map_or(1, |o| o.attempt);
                if action == "retake" {
                    meta.attempt = meta.attempt.saturating_add(1);
                }
                meta.history.push(
                    prior
                        .with("action", action)
                        .with("grade", old.grade)
                        .with("file", &old.file)
                        .with("date", old.date)
                        .with("comment", &old.comment)
                        .with("violation", &old.violation),
                );
            }
        }
        let code = e.code.clone();
        self.upsert(e);
        Ok(Placement::Current(code))
    }
}
