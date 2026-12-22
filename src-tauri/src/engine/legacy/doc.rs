//! Read-only Word 97–2003 main story. Follow the active FIB / CLX references:
//! never search a compound file for printable bytes (old saves and unrelated
//! streams can contain text that is not part of this document).
//! MS-DOC §§2.4.1 (Retrieving Text), 2.4.3 (Tables), 2.5.1 (Fib), 2.9.73 (FcCompressed).
use super::super::{
    docx::{self, Extracted},
    json::Json,
};
use super::cfb::Cfb;
use std::collections::BTreeSet;

type R<T> = Result<T, String>;
const INVALID: &str = "Повреждена структура текста документа Word (DOC)";
const UNSUPPORTED: &str =
    "Нужен бинарный документ Word 97–2003. Более ранний DOC пересохраните в DOCX.";
const PROTECTED: &str = "Документ Word защищён паролем. Предоставьте незашифрованную копию.";
const LARGE: &str =
    "Документ Word превышает лимит безопасного разбора. Разделите его или сохраните в DOCX.";
const NOTE: &str = "Показан текст основной части DOC и ячеек в порядке документа. Вёрстка, рисунки, колонтитулы, надписи и сноски не воспроизводятся. Скрытое форматирование и исправления Word не интерпретируются.";
const MAX_CP: usize = 2_000_000;
const MAX_PIECES: usize = 100_000;
const MAX_LINES: usize = 50_000;

fn part(b: &[u8], at: usize, n: usize) -> Option<&[u8]> {
    b.get(at..at.checked_add(n)?)
}
fn w(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(part(b, at, 2)?.try_into().ok()?))
}
fn d(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(part(b, at, 4)?.try_into().ok()?) as usize)
}

fn table_name(word: &[u8]) -> R<&'static str> {
    if w(word, 0) != Some(0xa5ec) {
        return Err(UNSUPPORTED.into());
    }
    let flags = w(word, 10).ok_or(INVALID)?;
    // Check protection before inspecting any table stream. Do not recover text by scanning.
    if flags & (0x0100 | 0x8000) != 0 {
        return Err(PROTECTED.into());
    }
    Ok(if flags & 0x0200 == 0 {
        "0Table"
    } else {
        "1Table"
    })
}

// The one-byte representation in Word 97+ is specified by MS-DOC, not by
// the Office installation language. Cyrillic in conforming files is UTF-16.
fn compressed(b: u8) -> u16 {
    const C1: [u16; 32] = [
        0x80, 0x81, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
        0x0152, 0x8d, 0x8e, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
        0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x9d, 0x9e, 0x0178,
    ];
    if (0x80..0xa0).contains(&b) {
        C1[(b - 0x80) as usize]
    } else {
        b.into()
    }
}

// Only count explicitly marked table-row ends; consecutive empty cells are
// NOT a reliable row delimiter. Unknown or extended formatting is optional:
// the text survives, but its cells stay linear rather than inventing a layout.
fn row_property(mut ops: &[u8]) -> bool {
    loop {
        let Some(op) = w(ops, 0) else { return false };
        ops = &ops[2..];
        if op == 0x2417 {
            return ops.first() == Some(&1);
        } // sprmPFTtp
        let len = match op >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            3 => 4,
            7 => 3,
            // Variable-size operands have exceptions. Do not guess their size.
            _ => return false,
        };
        let Some(next) = ops.get(len..) else {
            return false;
        };
        ops = next;
    }
}

fn table_row_ends(word: &[u8], table: &[u8]) -> BTreeSet<usize> {
    let mut ends = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let pair = 154 + 8 * 13; // fcPlcfBtePapx / lcbPlcfBtePapx
    let Some(plc) = d(word, pair)
        .zip(d(word, pair + 4))
        .and_then(|(a, n)| part(table, a, n))
    else {
        return ends;
    };
    if plc.len() < 4 || (plc.len() - 4) % 8 != 0 {
        return ends;
    }
    let count = (plc.len() - 4) / 8;
    if count > 16_384 {
        return ends;
    }
    for i in 0..count {
        let Some(pn) = d(plc, 4 * (count + 1 + i)) else {
            continue;
        };
        if !seen.insert(pn) {
            continue;
        }
        let Some(page) = pn.checked_mul(512).and_then(|at| part(word, at, 512)) else {
            continue;
        };
        let n = usize::from(page[511]);
        if !(1..=29).contains(&n) {
            continue;
        }
        for j in 0..n {
            let at = usize::from(page[4 * (n + 1) + 13 * j]) * 2;
            if at < 4 * (n + 1) + 13 * n {
                continue;
            }
            let cb = usize::from(page[at]);
            let (start, len) = if cb == 0 {
                (at + 2, usize::from(page[at + 1]) * 2)
            } else {
                (at + 1, 2 * cb - 1)
            };
            let Some(ops) = part(&page[..511], start, len).and_then(|s| s.get(2..)) else {
                continue;
            };
            if row_property(ops) {
                if let Some(end) = d(page, 4 * (j + 1)) {
                    ends.insert(end);
                }
            }
        }
    }
    ends
}

fn read_main(word: &[u8], table: &[u8]) -> R<String> {
    table_name(word)?;
    if w(word, 32) != Some(14) || w(word, 62) != Some(22) {
        return Err(UNSUPPORTED.into());
    }
    let pairs = usize::from(w(word, 152).ok_or(INVALID)?);
    let at_new = 154 + 8 * pairs;
    let new_len = usize::from(w(word, at_new).ok_or(INVALID)?);
    let fib_end = at_new + 2 + 2 * new_len;
    let n_fib = w(word, if new_len == 0 { 2 } else { at_new + 2 }).ok_or(INVALID)?;
    if !matches!(
        (n_fib, pairs),
        (0x00c1, 0x5d) | (0x00d9, 0x6c) | (0x0101, 0x88) | (0x010c, 0xa4) | (0x0112, 0xb7)
    ) {
        return Err(UNSUPPORTED.into());
    }
    if fib_end > word.len() {
        return Err(INVALID.into());
    }
    let ccp = d(word, 76).ok_or(INVALID)?; // FibRgLw97.ccpText, not text from other stories.
    if ccp > MAX_CP {
        return Err(LARGE.into());
    }
    let pair = 154 + 8 * 33; // fcClx/lcbClx in the common FibRgFcLcb97 prefix.
    let mut clx = part(
        table,
        d(word, pair).ok_or(INVALID)?,
        d(word, pair + 4).ok_or(INVALID)?,
    )
    .ok_or(INVALID)?;
    let mut modifiers = 0;
    while clx.first() == Some(&1) {
        // Prc: formatting, not text
        modifiers += 1;
        if modifiers > MAX_PIECES {
            return Err(LARGE.into());
        }
        let size = usize::from(w(clx, 1).ok_or(INVALID)?);
        if size > 0x7fff {
            return Err(INVALID.into());
        }
        clx = clx.get(3 + size..).ok_or(INVALID)?;
    }
    if clx.first() != Some(&2) {
        return Err(INVALID.into());
    }
    let size = d(clx, 1).ok_or(INVALID)?;
    let plc = clx.get(5..).ok_or(INVALID)?;
    if plc.len() != size || size < 4 || (size - 4) % 12 != 0 {
        return Err(INVALID.into());
    }
    let n = (size - 4) / 12;
    if n > MAX_PIECES {
        return Err(LARGE.into());
    }
    if d(plc, 0) != Some(0) || d(plc, 4 * n).ok_or(INVALID)? < ccp {
        return Err(INVALID.into());
    }
    let rows = table_row_ends(word, table);
    let mut units = Vec::with_capacity(ccp);
    for i in 0..n {
        let start = d(plc, 4 * i).ok_or(INVALID)?;
        let end = d(plc, 4 * (i + 1)).ok_or(INVALID)?;
        if end <= start || end >= 0x7fff_ffff {
            return Err(INVALID.into());
        }
        if start >= ccp {
            continue;
        }
        let raw_fc = d(plc, 4 * (n + 1) + 8 * i + 2).ok_or(INVALID)?;
        let packed = raw_fc & 0x4000_0000 != 0;
        let fc = raw_fc & 0x3fff_ffff;
        if packed && fc % 2 != 0 {
            return Err(INVALID.into());
        }
        let at = if packed { fc / 2 } else { fc };
        if at < fib_end {
            return Err(INVALID.into());
        }
        let width = if packed { 1 } else { 2 };
        let count = end.min(ccp) - start;
        let slice = part(word, at, width * count).ok_or(INVALID)?;
        for (c, b) in slice.chunks_exact(width).enumerate() {
            let ch = if packed {
                compressed(b[0])
            } else {
                u16::from_le_bytes([b[0], b[1]])
            };
            // For a known row marker use an ordinary paragraph break instead of a cell separator.
            units.push(if ch == 7 && rows.contains(&(at + (c + 1) * width)) {
                13
            } else {
                ch
            });
        }
    }
    if units.len() != ccp {
        return Err(INVALID.into());
    }
    display_text(&units)
}

fn display_text(units: &[u16]) -> R<String> {
    let mut out = String::new();
    let mut fields = Vec::new();
    let mut instructions = 0usize;
    let mut cell_end = false;
    let mut lines = 0usize;
    for scalar in char::decode_utf16(units.iter().copied()) {
        let ch = scalar.map_err(|_| INVALID)?; // don't silently fabricate grading evidence
        match ch {
            '\u{13}' => {
                // field begin; suppress instructions but preserve cached visible result
                if fields.len() >= 64 {
                    return Err(LARGE.into());
                }
                fields.push(false);
                instructions += 1;
                continue;
            }
            '\u{14}' => {
                let state = fields.last_mut().ok_or(INVALID)?;
                if *state {
                    return Err(INVALID.into());
                }
                *state = true;
                instructions -= 1;
                continue;
            }
            '\u{15}' => {
                if !fields.pop().ok_or(INVALID)? {
                    instructions -= 1;
                }
                continue;
            }
            _ if instructions != 0 => continue,
            '\r' | '\n' | '\u{b}' | '\u{c}' | '\u{e}' => {
                out.push('\n');
                cell_end = false;
                lines += 1;
                if lines > MAX_LINES {
                    return Err(LARGE.into());
                }
                continue;
            }
            '\u{7}' => {
                if cell_end {
                    out.push_str(" | ");
                }
                cell_end = true;
                continue;
            }
            '\u{1e}' => {
                if cell_end {
                    out.push_str(" | ");
                    cell_end = false;
                }
                out.push('\u{2011}');
                continue;
            }
            '\t' => {}
            _ if ch.is_control() || matches!(ch, docx::HID_START | docx::HID_END) => continue,
            _ => {}
        }
        if cell_end {
            out.push_str(" | ");
            cell_end = false;
        }
        out.push(ch);
    }
    if !fields.is_empty() {
        return Err(INVALID.into());
    }
    out.truncate(out.trim_end().len());
    Ok(out)
}

fn read(bytes: &[u8]) -> R<String> {
    let file = Cfb::open(bytes)?;
    let word = file.stream("WordDocument")?;
    let table = file.stream(table_name(&word)?)?;
    read_main(&word, &table)
}

pub(super) fn model(bytes: &[u8]) -> R<Json> {
    let text = read(bytes)?;
    let paras: Vec<String> = text.lines().map(str::to_owned).collect();
    Ok(Json::obj()
        .with("kind", "legacy-doc")
        .with("paragraphs", paras)
        .with("text", text)
        .with("note", NOTE))
}
pub(super) fn extract(bytes: &[u8]) -> R<Extracted> {
    let marked = read(bytes)?;
    let mut notes = vec![NOTE.to_owned()];
    if marked.trim().is_empty() {
        notes.push("В основной части DOC не найден текст для проверки. Нужен ручной просмотр или текстовая копия.".into());
    }
    Ok(Extracted {
        marked,
        notes,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // Synthetic example exported with LibreOffice Writer’s “MS Word 97” filter.
    // The test runner and application do not require LibreOffice.
    const DOC: &[u8] = include_bytes!("fixtures/discount-table.doc");

    fn streams() -> (Vec<u8>, Vec<u8>) {
        let c = Cfb::open(DOC).unwrap();
        let wd = c.stream("WordDocument").unwrap();
        let t = c.stream(table_name(&wd).unwrap()).unwrap();
        (wd, t)
    }
    fn put32(b: &mut [u8], at: usize, n: usize) {
        b[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
    }

    #[test]
    fn word97_libreoffice_real_cyrillic_table_and_header() {
        let ex = extract(DOC).unwrap();
        let expected = "Вариант 7. Работа со скидкой.\nИсходная цена: 2 000 рублей.\nСкидка | Итого\n25 % | 1 500 рублей\nВывод: скидка составляет 500 рублей.";
        assert_eq!(ex.marked, expected);
        assert!(!ex.visible().contains("HEADER_ONLY_MARKER"));
        let m = model(DOC).unwrap();
        assert_eq!(m.get("text").as_str(), Some(expected));
        assert_eq!(m.get("paragraphs").as_arr().len(), 5);
    }

    // Synthesize the logical piece index atop a genuine Word FIB to test things
    // a freshly saved Word file seldom contains: mixed encoding, old discarded
    // bytes, physical order different from reading order and a second story.
    #[test]
    fn word97_mixed_pieces_only_current_main_story() {
        let (mut word, mut table) = streams();
        let second = word.len();
        let end: Vec<u16> = "Ёж 🦔\rSECRET_IN_FOOTNOTE".encode_utf16().collect();
        for u in &end {
            word.extend_from_slice(&u.to_le_bytes());
        }
        word.extend_from_slice(b"OLD REVISION DATA");
        let first = word.len();
        word.extend_from_slice(b"Total\x96");
        let main_cp = 6 + "Ёж 🦔\r".encode_utf16().count();
        put32(&mut word, 76, main_cp);
        let mut plc = vec![0u8; 28];
        put32(&mut plc, 4, 6);
        put32(&mut plc, 8, 6 + end.len());
        put32(&mut plc, 14, (first * 2) | 0x40000000);
        put32(&mut plc, 22, second);
        let clx_start = table.len();
        table.extend_from_slice(&[1, 2, 0, 0, 0, 2]);
        table.extend_from_slice(&(plc.len() as u32).to_le_bytes());
        table.extend_from_slice(&plc);
        put32(&mut word, 418, clx_start);
        put32(&mut word, 422, table.len() - clx_start);
        assert_eq!(read_main(&word, &table).unwrap(), "Total–Ёж 🦔");
        put32(&mut word, 76, 0xffff_ffff);
        assert!(read_main(&word, &table).is_err());
    }

    #[test]
    fn word97_does_not_expose_field_instructions_or_fake_hidden_markers() {
        let v: Vec<_> = "A \u{13}FIELD \u{13}instruction\u{14}nested value\u{15}\u{14}Видимый текст\u{15}\u{e000}!\u{e001}\r".encode_utf16().collect();
        assert_eq!(display_text(&v).unwrap(), "A Видимый текст!");
        assert!(display_text(&[0x13, 65]).is_err());
        assert!(display_text(&[0xdc00]).is_err());
    }
    #[test]
    fn word97_does_not_fall_back_on_plaintext_if_protected_or_broken() {
        let (mut word, mut table) = streams();
        let flags = w(&word, 10).unwrap();
        for flag in [0x100, 0x8100] {
            word[10..12].copy_from_slice(&(flags | flag).to_le_bytes());
            assert!(read_main(&word, &table).unwrap_err().contains("паролем"));
        }
        word[10..12].copy_from_slice(&(flags & !0x200).to_le_bytes());
        assert_eq!(table_name(&word).unwrap(), "0Table");
        let start = d(&word, 418).unwrap();
        table[start] = 0xff;
        assert!(read_main(&word, &table).is_err());
        assert!(read_main(&word[..100], &table).is_err());
        assert!(extract(b"not a compound file but some readable words").is_err());
    }
}
