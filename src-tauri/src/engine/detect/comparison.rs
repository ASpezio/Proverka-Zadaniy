//! Один набор признаков для поиска пары и её разбора. Снимок для проверки и
//! текст, отправляемый модели, не изменяем: адреса и значения нужны учителю.
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

pub(super) const N: usize = 6;
pub(crate) const MIN_FEATURES: usize = 25;
const SHARED: &str = "[формула, скопированная из ячейки выше/левее]";

struct Position {
    range: Range<usize>,
    hash: u64,
}
type CellRanges = HashMap<(usize, Arc<str>, String), Option<Range<usize>>>;

#[derive(Default)]
pub(crate) struct Material {
    display: String,
    spans: Vec<Position>,
    cells: CellRanges,
}

fn index(text: &str, offset: usize, spans: &mut Vec<Position>) {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if c.is_alphanumeric() {
            start.get_or_insert(i);
        } else if let Some(from) = start.take() {
            words.push((from, i, text[from..i].to_lowercase().replace('ё', "е")));
        }
    }
    for w in words.windows(N) {
        // Та же FNV-последовательность, что в сохранённых текстовых архивах.
        let mut h = 1469598103934665603u64;
        for (_, _, word) in w {
            for b in word.bytes().chain(std::iter::once(0xff)) {
                h = (h ^ u64::from(b)).wrapping_mul(1099511628211);
            }
        }
        spans.push(Position {
            range: offset + w[0].0..offset + w[N - 1].1,
            hash: h,
        });
    }
}

fn column(cell: &str) -> Option<(&str, &str)> {
    let n = cell
        .bytes()
        .take(4)
        .take_while(u8::is_ascii_uppercase)
        .count();
    if !(1..=3).contains(&n) {
        return None;
    }
    Some((&cell[..n], cell[n..].strip_prefix(": ")?))
}

fn row(line: &str) -> Option<(&str, &str)> {
    let (n, fields) = line.strip_prefix("Строка ")?.split_once(" — ")?;
    (!n.is_empty()
        && n.len() <= 7
        && n.bytes().all(|c| c.is_ascii_digit())
        && column(fields).is_some())
    .then_some((n, fields))
}

impl Material {
    pub(crate) fn new(raw: &str, main_excel: bool, attachments: &[String]) -> Self {
        // Не принимаем похожий на Excel текст из обычного отчёта за разметку.
        if !main_excel && attachments.is_empty() {
            let mut plain = Self {
                display: raw.to_owned(),
                ..Self::default()
            };
            plain.finish_plain(0);
            return plain;
        }
        let mut excel = main_excel;
        let mut result = Self::default();
        let mut sheet = None;
        let mut file = 0;
        let mut plain = 0;
        let mut lines = raw.split_inclusive('\n').peekable();
        while let Some(line) = lines.next() {
            let l = line.trim_end_matches(['\n', '\r']);
            if let Some(s) = l
                .strip_prefix("Лист «")
                .and_then(|x| {
                    x.strip_suffix("»:")
                        .or_else(|| x.strip_suffix("» (скрытый лист):"))
                })
                .filter(|_| excel && lines.peek().is_some_and(|next| row(next).is_some()))
            {
                if !excel {
                    result.finish_plain(plain);
                }
                result.display.push_str(line);
                sheet = Some(Arc::<str>::from(s));
                plain = result.display.len();
                continue;
            }
            if let Some(name) = l
                .strip_prefix("=== Файл «")
                .and_then(|v| v.strip_suffix("» ==="))
                .filter(|name| {
                    attachments
                        .iter()
                        .any(|p| super::super::core::file_name(p) == *name)
                })
            {
                if !excel {
                    result.finish_plain(plain);
                }
                excel = Self::is_workbook(name);
                result.display.push_str(line);
                sheet = None;
                file += 1;
                plain = result.display.len();
                continue;
            }
            // Только строки из сериализации Excel: метки программы не превращаем
            // в слова студента. Не склеиваем разные ячейки в искусственную фразу.
            if let (Some(s), Some((n, fields))) = (sheet.as_ref(), row(l)) {
                if !excel {
                    result.finish_plain(plain);
                }
                let mut rest = fields;
                while let Some((col, tail)) = column(rest) {
                    // Вертикальная черта сама по себе может быть текстом ячейки.
                    let next = tail
                        .match_indices(" | ")
                        .find(|(i, _)| column(&tail[i + 3..]).is_some())
                        .map(|(i, _)| i);
                    let value = next.map_or(tail, |i| &tail[..i]);
                    let address = format!("{col}{n}");
                    result.display.push_str(&address);
                    result.display.push_str("  ");
                    let start = result.display.len();
                    if let Some(cached) = value.strip_prefix(SHARED) {
                        result.display.push('ƒ');
                        result.display.push_str(cached);
                    } else {
                        result.display.push_str(value);
                        // Формулы и кэш сопоставляем по адресу, без текстового
                        // обвинения на основании одинаковых вычислений.
                        if !value.starts_with('=') && value.chars().any(char::is_alphabetic) {
                            index(value, start, &mut result.spans);
                        }
                    }
                    result
                        .cells
                        .entry((file, Arc::clone(s), address))
                        .and_modify(|r| *r = None)
                        .or_insert(Some(start..result.display.len()));
                    result.display.push('\n');
                    if let Some(i) = next {
                        rest = &tail[i + 3..];
                    } else {
                        break;
                    }
                }
                plain = result.display.len();
                continue;
            }
            if sheet.is_some()
                && (l.starts_with("[На листе:")
                    || l.starts_with("[Картинок на листе:")
                    || l.starts_with("… ещё строк:")
                    || l == "[В книге есть сводные таблицы]")
            {
                if !excel {
                    result.finish_plain(plain);
                }
                result.display.push_str(line);
                plain = result.display.len();
                continue;
            }
            result.display.push_str(line);
        }
        if !excel {
            result.finish_plain(plain);
        }
        result
    }

    pub(crate) fn is_workbook(name: &str) -> bool {
        matches!(
            super::super::core::ext_of(name).as_str(),
            "xlsx" | "xlsm" | "xltx"
        )
    }

    fn finish_plain(&mut self, from: usize) {
        index(&self.display[from..], from, &mut self.spans);
    }

    pub(crate) fn hashes(&self) -> HashSet<u64> {
        self.spans.iter().map(|s| s.hash).collect()
    }

    pub(crate) fn is_sheet(&self) -> bool {
        !self.cells.is_empty()
    }

    pub(crate) fn marks(
        &self,
        other: &Self,
        common: &HashSet<u64>,
        ignored: &HashSet<u64>,
    ) -> Vec<(String, u8)> {
        let mut styles = vec![0u8; self.display.len()];
        // Отдельная метка — значение, отличное по тому же адресу. Отсутствие
        // одноимённого листа/адреса не выдаём за вычисленное расхождение.
        for (addr, here) in &self.cells {
            if let (Some(a), Some(Some(b))) = (here, other.cells.get(addr)) {
                if self.display[a.clone()] != other.display[b.clone()] {
                    styles[a.clone()].fill(3);
                }
            }
        }
        for span in &self.spans {
            if ignored.contains(&span.hash) {
                styles[span.range.clone()].fill(2);
            }
        }
        for span in &self.spans {
            if common.contains(&span.hash) {
                styles[span.range.clone()].fill(1);
            }
        }
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < styles.len() {
            let kind = styles[pos];
            let end = pos + styles[pos..].iter().take_while(|k| **k == kind).count();
            out.push((self.display[pos..end].to_owned(), kind));
            pos = end;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn narrative(prefix: &str) -> String {
        (0..62)
            .map(|i| format!("{prefix}{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn workbook(tail: &str, change: usize) -> Material {
        let mut s = String::from("Лист «Анализ»:\n");
        for i in 1..=42 {
            s += &format!(
                "Строка {i} — A: Одна и та же категория | B: {SHARED} → {} | C: =SUM(A1:A5) → 20\n",
                i + change
            );
        }
        s += &format!(
            "Строка 43 — A: {tail}\n[На листе: условное форматирование, диаграммы и формулы]"
        );
        Material::new(&s, true, &[])
    }
    #[test]
    fn copied_formula_boilerplate_and_numbers_do_not_suggest_copying() {
        let (a, b) = (
            workbook("просто короткий текст", 0),
            workbook("иной вывод", 1),
        );
        assert!(a.is_sheet() && a.hashes().is_empty() && b.hashes().is_empty());
        let marks = a.marks(&b, &HashSet::new(), &HashSet::new());
        assert!(!marks.iter().any(|(s, k)| *k == 1 || s.contains(SHARED)));
        assert!(marks.iter().any(|(s, k)| *k == 3 && s == "ƒ → 1"));
        assert!(marks
            .iter()
            .any(|(s, k)| *k == 0 && s.contains("C1  =SUM(A1:A5) → 20")));
    }
    #[test]
    fn exclude_known_template_but_preserve_shared_narrative_inside_one_cell() {
        let template = narrative("образец");
        let text = narrative("пояснение");
        let a = workbook(&format!("{template} {text}"), 0);
        let b = workbook(&format!("{template} {text}"), 2);
        let (pairs, ignored) = super::super::plagiarism(
            vec![a.hashes(), b.hashes()],
            super::super::shingle_set(&template),
            0.60,
        );
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].score, 1.);
        let common = a.hashes().difference(&ignored).copied().collect();
        let marks = a.marks(&b, &common, &ignored);
        assert!(marks
            .iter()
            .any(|(s, k)| *k == 2 && s.contains("образец10")));
        assert!(marks
            .iter()
            .any(|(s, k)| *k == 1 && s.contains("пояснение10")));
    }
    #[test]
    fn ordinary_documents_and_archive_keep_their_own_boundaries() {
        let raw = "Лист «Анализ»:\nСтрока 1 — A: Ёж | B: цифры 25 и 30 здесь — просто слова";
        let ordinary = Material::new(raw, false, &[]);
        assert!(!ordinary.is_sheet());
        assert_eq!(ordinary.hashes(), super::super::archive_shingles(raw));
        let marks = ordinary.marks(&ordinary, &ordinary.hashes(), &HashSet::new());
        assert_eq!(marks.into_iter().map(|(s, _)| s).collect::<String>(), raw);
        assert_ne!(ordinary.hashes(), Material::new(raw, true, &[]).hashes());
    }
    #[test]
    fn cross_cell_fragments_and_incompatible_addresses_are_not_evidence() {
        let left = Material::new(
            "Лист «Итоги»:\nСтрока 3 — B: раз два три | C: четыре пять шесть",
            true,
            &[],
        );
        let right = Material::new(
            "Лист «Измерения»:\nСтрока 3 — B: четыре пять шесть | C: раз два три",
            true,
            &[],
        );
        assert!(left.hashes().is_empty());
        assert!(left
            .marks(&right, &HashSet::new(), &HashSet::new())
            .iter()
            .all(|(_, k)| *k == 0));
    }
}
