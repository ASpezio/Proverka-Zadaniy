//! Для ссылок SmartArt важен URI пространства имён, а не выбранный автором
//! XML префикс. Один небольшой стек для встроенного просмотра и чтения для ИИ.
use super::{decode_entities, Tag};

fn attrs(mut raw: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        raw = raw.trim_start();
        let k = raw.find(|c: char| c == '=' || c.is_whitespace())?;
        let key = raw.get(..k)?;
        raw = raw.get(k..)?.trim_start().strip_prefix('=')?.trim_start();
        let quote = raw.chars().next().filter(|q| matches!(q, '"' | '\''))?;
        let value = raw.get(1..)?;
        let end = value.find(quote)?;
        raw = value.get(end + 1..)?;
        Some((key, &value[..end]))
    })
}

#[derive(Default)]
pub(in super::super) struct Scopes<'a> {
    depth: usize,
    defs: Vec<(usize, &'a str)>,
}

impl<'a> Scopes<'a> {
    pub(in super::super) fn tag(&mut self, t: &Tag<'a>) {
        // Предыдущий пустой элемент на той же глубине больше не в области видимости.
        while self.defs.last().is_some_and(|(d, _)| *d > self.depth) {
            self.defs.pop();
        }
        if t.closing {
            self.depth = self.depth.saturating_sub(1);
        } else {
            let at = self.depth.saturating_add(1);
            if at <= 128 && t.raw.contains("xmlns") {
                self.defs.push((at, t.raw));
            }
            if !t.self_closing {
                self.depth = at;
            }
        }
    }

    fn uri(&self, prefix: &str) -> Option<&str> {
        self.defs.iter().rev().find_map(|(_, raw)| {
            attrs(raw).find_map(|(k, v)| {
                ((prefix.is_empty() && k == "xmlns") || k.strip_prefix("xmlns:") == Some(prefix))
                    .then_some(v)
            })
        })
    }

    pub(in super::super) fn is_diagram_drawing(&self, t: &Tag) -> bool {
        let p = t.name.rsplit_once(':').map_or("", |(p, _)| p);
        matches!(
            self.uri(p),
            Some("http://schemas.microsoft.com/office/drawing/2008/diagram")
        ) || (self.uri(p).is_none() && p == "dsp")
    }

    pub(in super::super) fn data_id(&self, t: &Tag) -> Option<String> {
        let (p, local) = t.name.rsplit_once(':').unwrap_or(("", t.name));
        if local != "relIds" || self.depth > 128 {
            return None;
        }
        if !matches!(
            self.uri(p),
            Some(
                "http://schemas.openxmlformats.org/drawingml/2006/diagram"
                    | "http://purl.oclc.org/ooxml/drawingml/diagram"
            )
        ) && !(p == "dgm" && self.uri(p).is_none())
        {
            return None;
        }
        self.rel_attr(t, "dm")
    }

    pub(in super::super) fn rel_attr(&self, t: &Tag, key: &str) -> Option<String> {
        let mut matches = attrs(t.raw).filter_map(|(k, v)| {
            let (prefix, local) = k.rsplit_once(':')?;
            if local != key {
                return None;
            }
            let uri = self.uri(prefix);
            (matches!(
                uri,
                Some(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                        | "http://purl.oclc.org/ooxml/officeDocument/relationships"
                )
            ) || (uri.is_none() && prefix == "r"))
                .then_some(v)
        });
        let value = matches.next()?;
        (value.len() <= 256 && matches.next().is_none()).then(|| decode_entities(value))
    }
}
