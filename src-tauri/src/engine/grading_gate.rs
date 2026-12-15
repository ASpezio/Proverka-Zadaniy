//! Оценка модели остаётся предложением, пока не проверены ответы и доказательства.
//! У журнала и выдачи итогов преподавателем одна граница допуска.
use super::core::{fmt_grade, fnv, norm_grade, Outcome, Rubric, Work};
use super::json::Json;

pub const INVALID_GRADE: &str =
    "На ручную проверку: модель не указала число от 2 до 5 в поле grade.";

pub fn number(input: &Json, min: f64, max: f64) -> Option<f64> {
    match input {
        Json::Num(n) if (min..=max).contains(n) => Some(*n),
        _ => None,
    }
}

pub fn grade(input: &Json) -> Option<f64> {
    number(input.get("grade"), 2., 5.)
}

/// До нормализации, иначе пустой ответ превращается в «100 %, ошибок нет».
pub fn response_issue(input: &Json) -> Option<&'static str> {
    if grade(input).is_none() {
        return Some(INVALID_GRADE);
    }
    if input.get("salvaged").bool_or(false) {
        return Some("Оценка восстановлена из текста или оборванного ответа.");
    }
    let empty = |s: &Json| s.as_str().unwrap_or("").trim().is_empty();
    if empty(input.get("summary"))
        || !number(input.get("completeness"), 0., 100.).is_some_and(|n| n.fract() == 0.)
        || !matches!(input.get("ai_detected"), Json::Bool(_))
        || number(input.get("ai_confidence"), 0., 1.).is_none()
        || !matches!(input.get("ai_evidence"), Json::Arr(_))
        || !matches!(input.get("errors"), Json::Arr(_))
        || !matches!(input.get("tasks"), Json::Arr(_))
    {
        return Some(
            "Ответ модели неполный: проверьте вывод, полноту работы, ошибки и признаки ИИ.",
        );
    }
    if (input.get("tasks").as_arr().is_empty() && input.get("rubric").as_arr().is_empty())
        || input.get("tasks").as_arr().iter().any(|task| {
            empty(task.get("n"))
                || !matches!(
                    task.get("status").as_str(),
                    Some("верно" | "есть ошибки" | "частично" | "не выполнено")
                )
        })
    {
        return Some("Нет полного разбора по заданиям или критериям.");
    }
    if input.get("errors").as_arr().iter().any(|e| {
        empty(e.get("description"))
            || number(e.get("deduction"), 0., 3.).is_none()
            || !e.get("points_lost").is_null()
                && number(e.get("points_lost"), 0., f64::MAX).is_none()
    }) {
        return Some("В ответе нет разбивки ошибок с корректными числовыми снижениями.");
    }
    None
}

pub(super) fn has_quote(row: &Json) -> bool {
    !row.get("hallucinated").bool_or(false)
        && row
            .get("quotes")
            .as_arr()
            .iter()
            .any(|q| q.get("match").as_str() == Some("exact"))
}

/// Не трактуем пустую цитату как доказательство отсутствия ответа.
/// Вычисленные программой ограничения применяются отдельно от доводов модели.
fn unsupported(j: &Json) -> bool {
    if j.get("unverified_completeness").bool_or(false)
        || j.get("deductions_incomplete").bool_or(false)
        || j.get("hallucinations").i64_or(0) > 0
        || j.get("tasks")
            .as_arr()
            .iter()
            .any(|t| t.get("status").as_str() != Some("верно") && !has_quote(t))
    {
        return true;
    }
    let errors = j.get("error_details").as_arr();
    if errors.iter().any(|e| {
        !has_quote(e)
            && (e.get("deduction").as_f64() != Some(0.) || e.get("points_lost").f64_or(0.) > 0.)
    }) {
        return true;
    }
    if !j.get("rubric_grade").is_null() {
        return j.get("rubric").as_arr().iter().any(|r| {
            r.get("raw_points").f64_or(0.) < r.get("max").f64_or(0.)
                && !has_quote(r)
                && !errors.iter().any(|e| {
                    e.get("criterion") == r.get("name")
                        && has_quote(e)
                        && e.get("points_lost").f64_or(0.) > 0.
                })
        });
    }
    let lost = errors
        .iter()
        .map(|e| e.get("deduction").f64_or(0.))
        .sum::<f64>();
    j.get("raw_grade")
        .as_f64()
        .is_some_and(|n| (5. - n - lost).abs() > 0.001)
}

fn opinions(answer: &Json) -> &[Json] {
    let list = answer.get("opinions").as_arr();
    if list.is_empty() && !answer.get("second_opinion").is_null() {
        std::slice::from_ref(answer.get("second_opinion"))
    } else {
        list
    }
}

fn opinion_issue(j: &Json) -> Option<&str> {
    if grade(j).is_none() {
        return Some(INVALID_GRADE);
    }
    if let Some(reason) = j.get("response_issue").as_str() {
        return Some(reason);
    }
    if j.get("rubric_incomplete").bool_or(false) {
        return Some("Рубрика не заполнена полностью или баллы выходят за допустимые пределы.");
    }
    None
}

impl Outcome {
    // Подтверждение относится к конкретному разбору, а не просто к наличию
    // ранее выбранной оценки. В новый разбор и кэш подтверждение не переносим.
    fn review_key(&self) -> String {
        let data = Json::obj()
            .with("grade", self.grade)
            .with("manual", self.override_grade)
            .with("violation", &self.violation)
            .with("decision", &self.ai_decision)
            .with("llm", self.llm.clone())
            .with("review", self.review.clone())
            .with(
                "plag",
                self.plag
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<Vec<_>>(),
            );
        format!("{:016x}", fnv(data.to_string().as_bytes()))
    }

    pub fn confirm_review(&mut self) {
        self.review_confirmation = if self.override_grade.is_some() {
            self.review_key()
        } else {
            String::new()
        };
    }

    fn review_confirmed(&self) -> bool {
        self.override_grade.is_some()
            && !self.review_confirmation.is_empty()
            && self.review_confirmation == self.review_key()
    }

    pub fn review_reasons(&self) -> Vec<String> {
        let mut reasons = self.review.clone();
        let mut add = |message: String| {
            if !reasons.contains(&message) {
                reasons.push(message);
            }
        };
        let j = &self.llm;
        if !self.ai_suspect.is_null() && self.ai_decision.is_empty() {
            add("Нужно решение преподавателя по признакам ИИ.".into());
        }
        if j.is_null() {
            return reasons;
        }
        let other = opinions(j);
        // Старую сессию можно открыть, но из заполненных значений по умолчанию
        // уже нельзя установить, получил ли проверяющий полный ответ.
        if self.override_grade.is_none()
            && std::iter::once(j)
                .chain(other)
                .any(|x| !x.get("response_checked").bool_or(false))
        {
            add("Старый разбор без проверки полноты. Подтвердите оценку или проверьте работу заново.".into());
        }
        if other.len() < j.get("expected_opinions").i64_or(0).max(0) as usize {
            add("Не получены все дополнительные мнения. Повторите проверку или выставьте оценку вручную.".into());
        }
        for item in std::iter::once(j).chain(other) {
            let model = item.get("model").as_str().unwrap_or("Основная модель");
            if let Some(issue) = opinion_issue(item) {
                add(format!("{model}: {issue}"));
            }
            if unsupported(item) {
                add(format!(
                    "{model}: не все снижения подтверждены точными цитатами и разбивкой баллов."
                ));
            }
            if item.get("ai_detected").bool_or(false)
                && !item.get("ai_details").as_arr().iter().any(has_quote)
            {
                add(format!("{model}: нет подтверждения вывода об ИИ."));
            }
        }
        if other.iter().any(|item| {
            grade(item) != grade(j)
                || item.get("raw_grade") != j.get("raw_grade")
                || item
                    .get("rubric")
                    .as_arr()
                    .iter()
                    .map(|r| r.get("raw_points"))
                    .ne(j.get("rubric").as_arr().iter().map(|r| r.get("raw_points")))
                || item.get("ai_detected").bool_or(false) != j.get("ai_detected").bool_or(false)
        }) && !self.review.iter().any(|r| r.starts_with("Модели раз"))
        {
            add("Модели расходятся в оценке или выводе об ИИ.".into());
        }
        reasons
    }

    pub fn manual_review(&self) -> bool {
        if !self.ai_suspect.is_null() && self.ai_decision.is_empty() {
            return true;
        }
        !self.review_confirmed() && !self.review_reasons().is_empty()
    }

    pub fn journal_grade(&self) -> Option<f64> {
        if self.manual_review()
            || matches!(self.status.as_str(), "queued" | "running")
            || self.status != "done"
                && self.override_grade.is_none()
                && !matches!(self.override_violation.as_str(), "ai" | "plagiarism")
        {
            return None;
        }
        self.final_grade().filter(|n| (2.0..=5.0).contains(n))
    }
}

/// При смене рубрики сначала пересчитываем каждое мнение по исходным баллам.
fn apply_rubric(j: &mut Json, rub: &Rubric, half: bool) {
    if !rub.items.is_empty() && j.get("rubric").is_null() && !j.get("paused_rubric").is_null() {
        j.set("rubric", j.get("paused_rubric").clone());
    }
    if rub.apply(j, half) {
        j.remove("paused_rubric");
    } else if !j.get("rubric").is_null() {
        if let Some(g) = j.get("model_grade").as_f64() {
            j.set("grade", g);
        }
        j.set("paused_rubric", j.get("rubric").clone());
        for key in ["rubric", "rubric_total", "rubric_max", "rubric_grade"] {
            j.set(key, Json::Null);
        }
        j.set("rubric_incomplete", false);
    }
}

/// В основной записи grade — результат первой модели. Объединение выполняется
/// один раз, до применения сроков и других правил к общей рекомендации.
pub fn rescore(o: &mut Outcome, rub: &Rubric, half: bool, policy: &str) -> Option<String> {
    let j = &mut o.llm;
    let mut ops = opinions(j).to_vec();
    j.remove("merged_grade");
    apply_rubric(j, rub, half);
    if ops.is_empty() {
        return None;
    }
    for op in &mut ops {
        if grade(op).is_some() {
            apply_rubric(op, rub, half);
            if let Some(g) = grade(op) {
                op.set("grade_text", fmt_grade(g));
            }
        }
    }
    j.set("second_opinion", ops[0].clone());
    j.set("opinions", ops.clone());
    if policy == "primary"
        || std::iter::once(&*j)
            .chain(&ops)
            .any(|x| opinion_issue(x).is_some())
    {
        return None;
    }
    let mut all: Vec<_> = std::iter::once(&*j).chain(&ops).filter_map(grade).collect();
    all.sort_by(f64::total_cmp);
    let len = all.len();
    let (label, value) = match policy {
        "min" => ("меньшая", all[0]),
        "max" => ("большая", all[len - 1]),
        "median" => ("медиана", (all[(len - 1) / 2] + all[len / 2]) / 2.),
        _ => ("среднее", all.iter().sum::<f64>() / len as f64),
    };
    let merged = norm_grade(value, half);
    j.set("merged_grade", merged);
    Some(format!(
        "Оценка по {len} моделям ({label}): {} → «{}»",
        all.iter()
            .map(|g| fmt_grade(*g))
            .collect::<Vec<_>>()
            .join(", "),
        fmt_grade(merged)
    ))
}

impl Work {
    /// Мультимножество: переименование и перестановка файлов не меняют комплект,
    /// а пропуск, замена или добавление экземпляра меняют. size — общий размер.
    pub fn bundle(&self) -> Option<Vec<(u64, u64)>> {
        if self.size == 0 || self.sources.len() != self.source_hashes.len() {
            return None;
        }
        let mut files = self.source_hashes.clone();
        let main_size = self.size.checked_sub(files.iter().map(|p| p.1).sum())?;
        files.push((self.hash, main_size));
        files.sort_unstable();
        Some(files)
    }
    pub fn bundle_key(&self) -> String {
        if self.sources.is_empty() {
            return format!("{:x}", self.hash);
        }
        match self.bundle() {
            Some(parts) => format!("bundle:{:016x}", fnv(format!("{parts:?}").as_bytes())),
            None => String::new(),
        }
    }
}

#[cfg(all(test, not(feature = "journal-only")))]
mod tests;
