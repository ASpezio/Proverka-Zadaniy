//! Сдача идентифицирует попытку, версия — байты основного документа и каждого
//! вложения по порядку. Перенос всей папки не является новой версией.
use super::{
    core::{file_name, now_s, Core, Outcome, Work, Workspace},
    journal::Entry,
    json::Json,
    operations::digest,
    vault,
};
use std::time::SystemTime;

pub(super) type Stamp = Option<(u64, SystemTime)>;

pub(super) fn stamp(path: &str) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn extend(previous: &str, hash: &str) -> String {
    digest(format!("files-v1:{previous}:{hash}").as_bytes())
}

pub(super) fn keys(id: &str, revision: &str, path: &str, bytes: &[u8]) -> (String, String) {
    let hash = digest(bytes);
    (
        super::submission::source_id(id, path, &hash),
        extend(revision, &hash),
    )
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    vault::read_document(path).map_err(|e| format!("Недоступен файл «{}»: {e}", file_name(path)))
}

impl Work {
    pub(super) fn contains_path(&self, path: &str) -> bool {
        std::iter::once(&self.path).chain(&self.sources).any(|p| {
            p == path
                || cfg!(windows)
                    && p.replace('\\', "/")
                        .eq_ignore_ascii_case(&path.replace('\\', "/"))
        })
    }

    fn stamps(&self) -> Vec<Stamp> {
        std::iter::once(&self.path)
            .chain(&self.sources)
            .map(|p| stamp(p))
            .collect()
    }

    pub(super) fn disk_revision(&self) -> Result<String, String> {
        let mut result = String::new();
        for path in std::iter::once(&self.path).chain(&self.sources) {
            result = extend(&result, &digest(&read(path)?));
        }
        Ok(result)
    }

    /// Проверка у границы операции: одного размера и даты файла недостаточно.
    pub(super) fn require_current(&self) -> Result<(), String> {
        if !self.unavailable.is_empty() {
            return Err(self.unavailable.clone());
        }
        if self.disk_revision()? != self.revision {
            return Err(
                "Файлы работы изменились. Обновите список и проверьте работу заново.".into(),
            );
        }
        Ok(())
    }

    /// Никакие решения из предыдущего разбора (включая override и отзыв)
    /// не становятся результатом проверки новой версии.
    pub(super) fn retire(&mut self, o: &mut Outcome) {
        if let Some(grade) = o.final_grade() {
            self.past_grades.push(
                Json::obj()
                    .with("grade", grade)
                    .with("checked_at", o.checked_at)
                    .with("retired_at", now_s()),
            );
        }
        *o = Outcome {
            status: "pending".into(),
            ..Default::default()
        };
    }
}

impl Entry {
    pub(super) fn stale_grade(&self) -> bool {
        self.grade.is_none()
            && self
                .origin
                .as_ref()
                .and_then(|o| o.history.last())
                .is_some_and(|p| p.get("action").as_str() == Some("source_changed"))
    }

    fn retire_changed(&mut self, w: &Work, legacy_change: bool) -> bool {
        let Some(meta) = &self.origin else {
            return false;
        };
        if self.grade.is_none()
            || self.file == "вручную"
            || w.revision.is_empty()
            || self.group
                != if w.group.trim().is_empty() {
                    "Без группы"
                } else {
                    &w.group
                }
            || meta.submission_id != w.submission_id
            || meta.semester != w.semester
            || meta.revision == w.revision
            || meta.revision.is_empty() && !legacy_change
        {
            return false;
        }
        let mut past = meta.to_json();
        past.remove("history");
        let meta = self.origin.as_mut().unwrap();
        meta.history.push(
            past.with("action", "source_changed")
                .with("date", self.date)
                .with("grade", self.grade.take())
                .with("file", &self.file)
                .with("comment", std::mem::take(&mut self.comment))
                .with("violation", std::mem::take(&mut self.violation)),
        );
        self.style.clear();
        self.flag.clear();
        self.learning = Json::Null;
        true
    }
}

impl Core {
    pub(super) fn check_source_revision(&self, id: &str) -> Result<(), String> {
        let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
        ws.works
            .iter()
            .find(|w| w.id == id)
            .ok_or("Работа не найдена.")?
            .require_current()
    }

    /// Обновляем только ячейки этой сдачи. Ручные оценки, другие попытки,
    /// семестры и записи без идентификатора не перепривязываем по имени.
    pub(super) fn retire_journal<'a>(&self, files: impl IntoIterator<Item = (&'a Work, bool)>) {
        if !super::edition::FULL { return; }
        let mut journal = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = false;
        for (w, legacy_change) in files {
            for e in &mut journal.entries {
                changed |= e.retire_changed(w, legacy_change);
            }
        }
        if changed {
            let result = journal.save();
            drop(journal);
            if let Err(e) = result {
                self.log(&e);
            }
        }
    }

    /// Перечитываем весь комплект через тот же разбор, что при загрузке.
    /// Старые формулы, страницы и OCR не смешиваются с новым содержимым.
    pub(super) fn reread_work(&self, old: &Work, pdf_text: Option<&str>) -> Result<Work, String> {
        let bytes = read(&old.path)?;
        let mut w = self.load_work(
            &old.path,
            &bytes,
            old.group.clone(),
            old.assignment.clone(),
            None,
        )?;
        if let Some(text) = pdf_text {
            w.notes.retain(|n| !n.contains("PDF"));
            w.visible = super::text::tidy(text);
            w.marked = w.visible.clone();
            w.needs_pdf = w.visible.trim().is_empty() && w.pages.is_empty();
            w.notes
                .push("Текст извлечён из PDF; скрытый текст в PDF не определяется".into());
        }
        for path in &old.sources {
            let b = read(path)?;
            self.attach_one(&mut w, path, &b)?;
        }
        self.finish_bundle(&mut w);
        w.id = old.id.clone();
        if !old.submission_id.is_empty() {
            w.submission_id = old.submission_id.clone();
        }
        w.approved_authors = old.approved_authors.clone();
        w.name = old.name.clone();
        w.student = old.student.clone();
        w.confirmed_student = old.confirmed_student;
        w.semester = old.semester.clone();
        w.free_note = old.free_note.clone();
        w.review_tags = old.review_tags.clone();
        w.submitted = old.submitted;
        w.deadline = old.deadline;
        w.past_grades = old.past_grades.clone();
        if old.revision == w.revision {
            // Rereading a PDF text layer or reconnecting an unchanged bundle
            // must not silently revert an edited photograph to the original.
            let mut record=Json::obj().with("source_revision",&old.revision);
            super::photo_edit::save_refs(old,&mut record);
            super::photo_edit::restore(self,&mut w,&record);
        }
        Ok(w)
    }

    /// Обычный снимок интерфейса смотрит только метаданные. При записи оценки,
    /// запуске проверки и выгрузке сверяются байты даже при прежнем времени файла.
    pub(super) fn refresh_revisions(
        &self,
        strict: bool,
        selected: impl Fn(&Work) -> bool,
    ) -> usize {
        if self.ensure_loaded().is_err() {
            return 0;
        }
        let mut ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = Vec::new();
        let Workspace {
            works,
            outcomes,
            run_originals,
            ..
        } = &mut *ws;
        for w in works.iter_mut() {
            if !selected(w) || run_originals.contains_key(&w.id) {
                continue;
            }
            let stamps = w.stamps();
            if !strict && stamps == w.source_stamps {
                continue;
            }
            w.source_stamps = stamps;
            let revision = match w.disk_revision() {
                Ok(rev) if rev == w.revision && w.unavailable.is_empty() => continue,
                Err(e) => {
                    w.unavailable = e;
                    continue;
                }
                Ok(rev) => rev,
            };
            let old = w.revision.clone();
            match self.reread_work(w, None) {
                Err(e) => {
                    w.unavailable = e;
                    if old == revision {
                        continue;
                    }
                    // Файл заменили, но разобрать новый документ не удалось.
                    // Не показываем прежний текст и формулы как актуальные.
                    w.revision = revision;
                    w.visible.clear();
                    w.marked.clear();
                    w.hidden.clear();
                    w.transcript.clear();
                    w.pages.clear();
                    w.xlsx.clear();
                    w.urls.clear();
                    w.link_docs.clear();
                    w.notes = vec![w.unavailable.clone()];
                }
                Ok(fresh) => *w = fresh,
            }
            if !old.is_empty() && w.revision != old {
                w.retire(outcomes.entry(w.id.clone()).or_default());
            }
            changed.push((w.id.clone(), !old.is_empty() && w.revision != old));
        }
        if !changed.is_empty() {
            self.retire_journal(works.iter().filter_map(|w| {
                changed
                    .iter()
                    .find(|(id, _)| id == &w.id)
                    .map(|(_, different)| (w, *different))
            }));
            drop(ws);
            self.compute_plagiarism();
            self.save_session();
        }
        changed.len()
    }
}
