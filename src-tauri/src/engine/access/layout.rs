//! Статический разбор дерева Blob, версии 20 и 21. Белый список свойств:
//! текст надписей и связей, геометрия и оформление. Бинарные вложения,
//! события и выражения никогда не исполняются, ActiveX заменяется рамкой.
use super::Json;
use std::collections::HashMap;

struct Reader<'a> {
    bytes: &'a [u8],
    remaining: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (v, tail) = self.bytes.split_at_checked(n)?;
        self.bytes = tail;
        Some(v)
    }
    fn word(&mut self) -> Option<usize> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?) as usize)
    }
    fn dword(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }
    // Возвращаем свойства и число вложенных узлов. Идентификатор
    // неизвестного свойства пропускаем по длине, а не по его содержимому.
    fn node(&mut self) -> Option<(usize, Json, usize)> {
        self.remaining = self.remaining.checked_sub(1)?;
        let kind = self.word()?;
        self.take(4)?;
        let mut node = Json::obj();
        for _ in 0..2048 {
            let id = self.word()?;
            let ty = self.dword()?;
            self.take(4)?;
            let len = self.dword()?;
            let value = self.take(len)?;
            match ty {
                10 | 12 if len <= 4096 && len % 2 == 0 => {
                    let key = match id {
                        0x11 => "caption",
                        0x14 => "name",
                        0x1b => "controlsource",
                        0x9c => "recordsource",
                        _ => "",
                    };
                    if !key.is_empty() {
                        let text = String::from_utf16_lossy(
                            &value
                                .chunks_exact(2)
                                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                                .collect::<Vec<_>>(),
                        );
                        node.set(key, text.trim_end_matches('\0'));
                    }
                }
                1..=4 => {
                    let value = match value {
                        [b] => Some(*b as i32),
                        [a, b] => Some(i16::from_le_bytes([*a, *b]) as i32),
                        [a, b, c, d] => Some(i32::from_le_bytes([*a, *b, *c, *d])),
                        _ => None,
                    };
                    if let Some(n) = value {
                        match id {
                            0x2c | 0x36 | 0x8d | 0x96 => {
                                let key = match id {
                                    0x2c => "height",
                                    0x36 => "left",
                                    0x8d => "top",
                                    _ => "width",
                                };
                                // 1 пиксель при 96 dpi = 15 твипов.
                                node.set(key, (n.clamp(0, 45000) + 7) / 15);
                            }
                            0x23 => node.set("fontSize", n.clamp(6, 48)),
                            0x25 => node.set("bold", n >= 600),
                            0x1c | 0xcc if (0..=0xffffff).contains(&n) => {
                                let color = format!(
                                    "#{:02x}{:02x}{:02x}",
                                    n & 255,
                                    (n >> 8) & 255,
                                    n >> 16
                                );
                                node.set(if id == 0x1c { "background" } else { "color" }, color);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            let children = match self.dword()? {
                253 => 0,
                254 => 1,
                255 => self.word()?,
                _ => continue,
            };
            if children > self.remaining {
                return None;
            }
            return Some((kind, node, children));
        }
        None
    }

    // Узлы верхнего уровня, не являющиеся секциями, задают значения
    // по умолчанию (обычно высоту, ширину, начертание) для своего типа.
    fn controls(
        &mut self,
        n: usize,
        depth: usize,
        defaults: &HashMap<usize, Json>,
        out: &mut Vec<Json>,
    ) -> Option<()> {
        if depth > 24 {
            return None;
        }
        for _ in 0..n {
            let (kind, mut control, children) = self.node()?;
            if let Some(style) = defaults.get(&kind) {
                for (key, value) in style.as_obj() {
                    if !matches!(
                        key.as_str(),
                        "caption" | "name" | "controlsource" | "recordsource"
                    ) && control.get(key).is_null()
                    {
                        control.set(key, value.clone());
                    }
                }
            }
            let label = match kind {
                100 => "Label",
                101 => "Rectangle",
                102 => "Line",
                103 => "Image",
                104 => "CommandButton",
                105 => "OptionButton",
                106 => "CheckBox",
                107 => "OptionGroup",
                109 => "TextBox",
                110 => "ListBox",
                111 => "ComboBox",
                112 => "Subform",
                122 => "ToggleButton",
                123 => "TabCtl",
                124 => "Page",
                127 => "EmptyCell",
                _ => "Unsupported",
            };
            if label != "EmptyCell" {
                control.set("type", label);
                out.push(control);
            }
            if children > 0 {
                self.controls(children, depth + 1, defaults, out)?
            }
        }
        Some(())
    }

    fn layout(&mut self, report: bool) -> Option<Json> {
        if !matches!(self.word()?, 20 | 21) || self.word()? != 20 {
            return None;
        }
        self.take(4)?;
        let (root, mut model, count) = self.node()?;
        if root != if report { 151 } else { 150 } {
            return None;
        }
        let mut defaults = HashMap::new();
        let mut sections = vec![];
        for _ in 0..count {
            let (kind, mut node, n) = self.node()?;
            if !(152..=158).contains(&kind) {
                defaults.insert(kind, node);
                if n > 0 {
                    self.controls(n, 0, &defaults, &mut vec![])?
                }
                continue;
            }
            if sections.len() >= 100 {
                return None;
            }
            let mut controls = vec![];
            self.controls(n, 0, &defaults, &mut controls)?;
            node.set("section", kind);
            node.set("controls", controls);
            sections.push(node);
        }
        if !self.bytes.is_empty() || sections.is_empty() {
            return None;
        }
        model.set("sections", sections);
        Some(model)
    }
}

pub(super) fn parse(bytes: &[u8], report: bool) -> Result<Json, &'static str> {
    let reader = &mut Reader {
        bytes,
        remaining: 1500,
    };
    reader.layout(report).ok_or("Не удалось прочитать дерево макета: версия не поддерживается, запись повреждена или превышен предел в 1500 элементов.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn property(id: u16, ty: u32, bytes: &[u8], end: u32) -> Vec<u8> {
        [
            &id.to_le_bytes()[..],
            &ty.to_le_bytes(),
            &[0; 4],
            &(bytes.len() as u32).to_le_bytes(),
            bytes,
            &end.to_le_bytes(),
        ]
        .concat()
    }

    #[test]
    fn unknown_properties_are_skipped_and_activex_is_inert() {
        let mut b = vec![21, 0, 20, 0, 0, 0, 0, 0, 150, 0, 0, 0, 0, 0];
        b.extend(property(0x11, 0x123, b"ignored", 1));
        b.extend(property(0x96, 3, &4500u16.to_le_bytes(), 254));
        b.extend([152, 0, 0, 0, 0, 0]);
        b.extend(property(0x2c, 3, &450u16.to_le_bytes(), 254));
        b.extend([119, 0, 0, 0, 0, 0]); // acCustomControl
        b.extend(property(0x68, 12, b"M\0a\0c\0r\0o\0", 1));
        b.extend(property(0x14, 10, b"B\0o\0x\0", 253));
        let layout = parse(&b, false).unwrap();
        assert_eq!(layout.get("width").i64_or(0), 300);
        let item = layout.get("sections").idx(0).get("controls").idx(0);
        assert_eq!(item.get("type").str_or(""), "Unsupported");
        assert_eq!(item.get("name").str_or(""), "Box");
        assert!(!layout.to_string().contains("Macro"));
        assert!(parse(&b, true).is_err());
        for len in 0..b.len() {
            assert!(parse(&b[..len], false).is_err())
        }
        b[24..28].fill(255); // неверная длина свойства
        assert!(parse(&b, false).is_err());
    }
}
