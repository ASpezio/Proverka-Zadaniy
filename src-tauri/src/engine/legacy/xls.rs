//! Read-only Excel 97–2003 (BIFF8), per Microsoft's [MS-XLS].
//! Workbook globals own the string table; worksheet offsets are taken from
//! BoundSheet8. No Excel engine, Office automation, URLs or VBA are used.
use super::super::{
    docx::{Extracted, HID_END, HID_START},
    json::Json,
};
use super::cfb::Cfb;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

type Res<T> = Result<T, String>;
const BAD: &str = "Повреждённая или неполная запись XLS (BIFF8)";
const LARGE: &str = "Книга XLS превышает лимит безопасного чтения";
const NOTE: &str = "Excel 97–2003: просмотр данных без редактирования. У формул показан сохранённый результат, без пересчёта. Оформление может отличаться; рисунки и диаграммы не отображаются.";
const UNKNOWN: &str = "[формула BIFF8: выражение не расшифровано]";
const MAX_SHEETS: usize = 256;
const MAX_RECORDS: usize = 600_000;
const MAX_CELLS: usize = 120_000;
const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_FMT: usize = 4096;
const MAX_ROWS_VIEW: usize = 3000;
const MAX_COLS_VIEW: usize = 150;

fn word(b: &[u8], i: usize) -> Res<u16> {
    Ok(u16::from_le_bytes(
        b.get(i..i + 2).ok_or(BAD)?.try_into().unwrap(),
    ))
}
fn dword(b: &[u8], i: usize) -> Res<u32> {
    Ok(u32::from_le_bytes(
        b.get(i..i + 4).ok_or(BAD)?.try_into().unwrap(),
    ))
}
fn record<'a>(b: &'a [u8], pos: &mut usize, left: &mut usize) -> Res<(u16, &'a [u8])> {
    *left = left.checked_sub(1).ok_or(LARGE)?;
    let t = word(b, *pos)?;
    let n = word(b, *pos + 2)? as usize;
    if n > 8224 {
        return Err(BAD.into());
    }
    let body = b.get(*pos + 4..*pos + 4 + n).ok_or(BAD)?;
    *pos += 4 + n;
    Ok((t, body))
}
fn bof(t: u16, data: &[u8], expected: u16) -> Res<()> {
    if t != 0x0809 || word(data, 0)? != 0x0600 {
        return Err(
            "Поддерживается двоичный Excel 97–2003 (BIFF8); пересохраните книгу как XLSX".into(),
        );
    }
    if word(data, 2)? != expected {
        return Err(BAD.into());
    }
    Ok(())
}
// A continuation starts with a new width flag only inside a character array.
// Rich-text formatting and phonetic bytes following it continue without one.
struct Pieces<'a> {
    chunks: Vec<&'a [u8]>,
    ix: usize,
    p: usize,
}
impl<'a> Pieces<'a> {
    fn new(chunks: Vec<&'a [u8]>) -> Self {
        Self {
            chunks,
            ix: 0,
            p: 0,
        }
    }
    fn left(&self) -> usize {
        self.chunks.get(self.ix).map_or(0, |x| x.len() - self.p)
    }
    fn next_chunk(&mut self) -> Res<()> {
        self.ix += 1;
        self.p = 0;
        if self.ix >= self.chunks.len() || self.left() == 0 {
            return Err(BAD.into());
        }
        Ok(())
    }
    fn get(&mut self) -> Res<u8> {
        if self.left() == 0 {
            self.next_chunk()?;
        }
        let v = self.chunks[self.ix][self.p];
        self.p += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Res<u16> {
        Ok(u16::from_le_bytes([self.get()?, self.get()?]))
    }
    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes([
            self.get()?,
            self.get()?,
            self.get()?,
            self.get()?,
        ]))
    }
    fn skip(&mut self, mut n: usize) -> Res<()> {
        while n > 0 {
            if self.left() == 0 {
                self.next_chunk()?;
            }
            let k = n.min(self.left());
            self.p += k;
            n -= k;
        }
        Ok(())
    }
    fn string(&mut self, n: usize, flags: u8) -> Res<String> {
        if n > 32767 || flags & !0x0d != 0 {
            return Err(BAD.into());
        }
        let runs = if flags & 8 != 0 {
            self.u16()? as usize
        } else {
            0
        };
        let ext = if flags & 4 != 0 {
            self.u32()? as usize
        } else {
            0
        };
        let mut wide = flags & 1 != 0;
        let mut chars = Vec::with_capacity(n);
        while chars.len() < n {
            if self.left() == 0 {
                self.next_chunk()?;
                wide = match self.get()? {
                    0 => false,
                    1 => true,
                    _ => return Err(BAD.into()),
                };
            }
            if self.left() < if wide { 2 } else { 1 } {
                return Err(BAD.into());
            }
            chars.push(if wide {
                self.u16()?
            } else {
                self.get()? as u16
            });
        }
        self.skip(runs * 4)?;
        self.skip(ext)?;
        let s = String::from_utf16(&chars).map_err(|_| BAD)?;
        Ok(s.replace([HID_START, HID_END, '\0'], "�"))
    }
    fn xlstr(&mut self) -> Res<String> {
        let n = self.u16()? as usize;
        let f = self.get()?;
        self.string(n, f)
    }
}
fn continued<'a>(
    first: &'a [u8],
    all: &'a [u8],
    pos: &mut usize,
    left: &mut usize,
) -> Res<Pieces<'a>> {
    let mut chunks = vec![first];
    while *pos + 4 <= all.len() && word(all, *pos)? == 0x003c {
        if chunks.len() >= 65_536 {
            return Err(LARGE.into());
        }
        chunks.push(record(all, pos, left)?.1);
    }
    Ok(Pieces::new(chunks))
}
fn col(mut col: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    s
}
fn addr(r: u16, c: u16) -> String {
    format!("{}{}", col(c as usize), r as usize + 1)
}
fn reference(row: u16, colbits: u16) -> Option<String> {
    if colbits & 0x3f00 != 0 {
        return None;
    }
    Some(format!(
        "{}{}{}{}",
        if colbits & 0x4000 == 0 { "$" } else { "" },
        col((colbits & 255) as usize),
        if colbits & 0x8000 == 0 { "$" } else { "" },
        row as usize + 1
    ))
}
fn err_text(code: u8) -> &'static str {
    match code {
        0 => "#NULL!",
        7 => "#DIV/0!",
        15 => "#VALUE!",
        23 => "#REF!",
        29 => "#NAME?",
        36 => "#NUM!",
        42 => "#N/A",
        43 => "#GETTING_DATA",
        _ => "#ОШИБКА!",
    }
}
fn numeric(b: &[u8]) -> Res<f64> {
    let n = f64::from_le_bytes(b.get(..8).ok_or(BAD)?.try_into().unwrap());
    if !n.is_finite() {
        return Err(BAD.into());
    }
    Ok(n)
}
fn rk(bits: u32) -> Res<f64> {
    let mut n = if bits & 2 != 0 {
        ((bits as i32) >> 2) as f64
    } else {
        f64::from_bits(((bits & !3) as u64) << 32)
    };
    if bits & 1 != 0 {
        n /= 100.0
    }
    if !n.is_finite() {
        return Err(BAD.into());
    }
    Ok(n)
}
// RPN is rendered, never evaluated. Unknown, shared, array, named or external
// expressions keep explicit provenance instead of presenting a made-up formula.
fn expr(tokens: &[u8]) -> Option<String> {
    let mut i = 0;
    let mut stack: Vec<String> = Vec::new();
    let mut ops = 0;
    while i < tokens.len() {
        let t = tokens[i];
        i += 1;
        ops += 1;
        if ops > 256 {
            return None;
        }
        let code = if (0x20..0x80).contains(&t) {
            0x20 | (t & 0x1f)
        } else {
            t
        };
        let s = match code {
            0x03..=0x11 => {
                let op = [
                    "+", "-", "*", "/", "^", "&", "<", "<=", "=", ">=", ">", "<>", " ", ",", ":",
                ][(code - 3) as usize];
                let b = stack.pop()?;
                let a = stack.pop()?;
                format!("({a}{op}{b})")
            }
            0x12 | 0x13 | 0x14 | 0x15 => {
                let a = stack.pop()?;
                match code {
                    0x12 => format!("+({a})"),
                    0x13 => format!("-({a})"),
                    0x14 => format!("({a})%"),
                    _ => format!("({a})"),
                }
            }
            0x16 => String::new(),
            0x17 => {
                let n = *tokens.get(i)? as usize;
                let flags = *tokens.get(i + 1)?;
                if flags > 1 {
                    return None;
                }
                let len = n * (1 + flags as usize);
                let bytes = tokens.get(i + 2..i + 2 + len)?;
                i += 2 + len;
                let v = Pieces::new(vec![bytes]).string(n, flags).ok()?;
                format!("\"{}\"", v.replace('"', "\"\""))
            }
            0x19 => {
                let f = *tokens.get(i)?;
                i += 3;
                if i > tokens.len() {
                    return None;
                }
                // Compiler hints for whitespace, volatility, IF and GOTO
                // do not contribute operands. CHOOSE has a variable jump
                // table; leave it unknown rather than guessing its extent.
                match f {
                    0x10 => format!("SUM({})", stack.pop()?),
                    0x01 | 0x02 | 0x08 | 0x40 | 0x41 => continue,
                    _ => return None,
                }
            }
            0x1c => {
                let v = err_text(*tokens.get(i)?);
                i += 1;
                v.into()
            }
            0x1d => {
                let v = match tokens.get(i)? {
                    0 => "FALSE",
                    1 => "TRUE",
                    _ => return None,
                };
                i += 1;
                v.into()
            }
            0x1e => {
                let v = word(tokens, i).ok()?;
                i += 2;
                v.to_string()
            }
            0x1f => {
                let v = numeric(tokens.get(i..)?).ok()?;
                i += 8;
                v.to_string()
            }
            0x24 => {
                let v = reference(word(tokens, i).ok()?, word(tokens, i + 2).ok()?)?;
                i += 4;
                v
            }
            0x25 => {
                let a = reference(word(tokens, i).ok()?, word(tokens, i + 4).ok()?)?;
                let b = reference(word(tokens, i + 2).ok()?, word(tokens, i + 6).ok()?)?;
                i += 8;
                format!("{a}:{b}")
            }
            0x21 | 0x22 => {
                let given = if code == 0x22 {
                    let n = *tokens.get(i)? as usize;
                    i += 1;
                    Some(n)
                } else {
                    None
                };
                let id = word(tokens, i).ok()?;
                i += 2;
                let (name, fixed) = match id {
                    0 => ("COUNT", None),
                    1 => ("IF", None),
                    4 => ("SUM", None),
                    5 => ("AVERAGE", None),
                    6 => ("MIN", None),
                    7 => ("MAX", None),
                    8 => ("ROW", None),
                    9 => ("COLUMN", None),
                    10 => ("NA", Some(0)),
                    15 => ("SIN", Some(1)),
                    16 => ("COS", Some(1)),
                    19 => ("PI", Some(0)),
                    20 => ("SQRT", Some(1)),
                    24 => ("ABS", Some(1)),
                    25 => ("INT", Some(1)),
                    27 => ("ROUND", Some(2)),
                    32 => ("LEN", Some(1)),
                    34 => ("TRUE", Some(0)),
                    35 => ("FALSE", Some(0)),
                    36 => ("AND", None),
                    37 => ("OR", None),
                    38 => ("NOT", Some(1)),
                    39 => ("MOD", Some(2)),
                    65 => ("DATE", Some(3)),
                    66 => ("TIME", Some(3)),
                    97 => ("ATAN2", Some(2)),
                    169 => ("COUNTA", None),
                    183 => ("PRODUCT", None),
                    345 => ("SUMIF", None),
                    346 => ("COUNTIF", Some(2)),
                    _ => return None,
                };
                let n = given.or(fixed)?;
                let from = stack.len().checked_sub(n)?;
                let args = stack.split_off(from);
                format!("{name}({})", args.join(","))
            }
            _ => return None,
        };
        if s.len() > 4096 {
            return None;
        }
        stack.push(s);
    }
    if stack.len() != 1 {
        return None;
    }
    Some(format!("={}", stack.pop()?))
}

enum Value {
    S(String),
    N(f64),
    Bool(bool),
    Error(u8),
    Blank,
}
struct Cell {
    value: Value,
    formula: Option<String>,
    xf: u16,
}
#[derive(Default)]
struct Sheet {
    name: String,
    hidden: bool,
    cells: BTreeMap<(u16, u16), Cell>,
    rows: BTreeMap<u16, u16>,
    cols: BTreeMap<u16, u16>,
    merges: Vec<(u16, u16, u16, u16)>,
}
struct Book {
    sheets: Vec<Sheet>,
    xf: Vec<u16>,
    formats: BTreeMap<u16, String>,
    skipped: usize,
    date1904: bool,
}
struct Limits {
    records: usize,
    cells: usize,
    bytes: usize,
    layout: usize,
}
impl Limits {
    fn text(&mut self, n: usize) -> Res<()> {
        self.bytes = self.bytes.checked_sub(n).ok_or(LARGE)?;
        Ok(())
    }
    fn layout(&mut self, n: usize) -> Res<()> {
        self.layout = self.layout.checked_sub(n).ok_or(LARGE)?;
        Ok(())
    }
}
impl Sheet {
    fn add(
        &mut self,
        r: u16,
        c: u16,
        xf: u16,
        v: Value,
        formula: Option<String>,
        limits: &mut Limits,
    ) -> Res<()> {
        if c >= 256 {
            return Err(BAD.into());
        }
        limits.cells = limits.cells.checked_sub(1).ok_or(LARGE)?;
        limits.text(
            formula.as_ref().map_or(0, String::len)
                + match &v {
                    Value::S(s) => s.len(),
                    _ => 32,
                },
        )?;
        if self
            .cells
            .insert(
                (r, c),
                Cell {
                    value: v,
                    xf,
                    formula,
                },
            )
            .is_some()
        {
            return Err("Повтор адреса ячейки в XLS".into());
        }
        Ok(())
    }
}
fn worksheet(b: &[u8], s: &mut Sheet, sst: &[String], limits: &mut Limits) -> Res<()> {
    let mut p = 0;
    let (t, d) = record(b, &mut p, &mut limits.records)?;
    bof(t, d, 0x10)?;
    let mut depth = 0u32;
    loop {
        let (t, d) = record(b, &mut p, &mut limits.records)?;
        if t == 0x0809 {
            depth += 1;
            continue;
        }
        if t == 0x000a {
            if !d.is_empty() {
                return Err(BAD.into());
            }
            if depth == 0 {
                break;
            }
            depth -= 1;
            continue;
        }
        if depth != 0 {
            continue;
        }
        match t {
            0x00fd | 0x0204 | 0x0203 | 0x027e | 0x0205 | 0x0006 => {
                let r = word(d, 0)?;
                let c = word(d, 2)?;
                let xf = word(d, 4)?;
                let mut f = None;
                let v = match t {
                    0x00fd => Value::S(sst.get(dword(d, 6)? as usize).ok_or(BAD)?.clone()),
                    0x0204 => {
                        let mut parts =
                            continued(d.get(6..).ok_or(BAD)?, b, &mut p, &mut limits.records)?;
                        Value::S(parts.xlstr()?)
                    }
                    0x0203 => Value::N(numeric(d.get(6..).ok_or(BAD)?)?),
                    0x027e => Value::N(rk(dword(d, 6)?)?),
                    0x0205 => match d.get(6..8).ok_or(BAD)? {
                        [v, 0] if *v <= 1 => Value::Bool(*v != 0),
                        [v, 1] => Value::Error(*v),
                        _ => return Err(BAD.into()),
                    },
                    _ => {
                        let n = word(d, 20)? as usize;
                        if n == 0 {
                            return Err(BAD.into());
                        }
                        f = Some(
                            expr(d.get(22..22 + n).ok_or(BAD)?).unwrap_or_else(|| UNKNOWN.into()),
                        );
                        if word(d, 12)? != 0xffff {
                            Value::N(numeric(&d[6..14])?)
                        } else {
                            match d[6] {
                                0 => {
                                    // Array/shared/table records may intervene before STRING.
                                    let (mut t, mut q) = record(b, &mut p, &mut limits.records)?;
                                    if matches!(t, 0x0221 | 0x04bc | 0x0236) {
                                        (t, q) = record(b, &mut p, &mut limits.records)?;
                                    }
                                    if t != 0x0207 {
                                        return Err(BAD.into());
                                    }
                                    let mut parts = continued(q, b, &mut p, &mut limits.records)?;
                                    Value::S(parts.xlstr()?)
                                }
                                1 if d[8] <= 1 => Value::Bool(d[8] != 0),
                                2 => Value::Error(d[8]),
                                3 => Value::Blank,
                                _ => return Err(BAD.into()),
                            }
                        }
                    }
                };
                s.add(r, c, xf, v, f, limits)?;
            }
            0x00bd => {
                if d.len() < 12 || (d.len() - 6) % 6 != 0 {
                    return Err(BAD.into());
                }
                let r = word(d, 0)?;
                let first = word(d, 2)?;
                let last = word(d, d.len() - 2)?;
                if last >= 256 || last < first || (last - first) as usize + 1 != (d.len() - 6) / 6 {
                    return Err(BAD.into());
                }
                for c in first..=last {
                    let i = 4 + 6 * (c - first) as usize;
                    s.add(
                        r,
                        c,
                        word(d, i)?,
                        Value::N(rk(dword(d, i + 2)?)?),
                        None,
                        limits,
                    )?;
                }
            }
            0x0208 => {
                let r = word(d, 0)?;
                let flags = word(d, 12)?;
                if flags & 0x60 != 0 {
                    limits.layout(1)?;
                    s.rows.insert(
                        r,
                        if flags & 0x20 != 0 {
                            0
                        } else {
                            word(d, 6)? & 0x7fff
                        },
                    );
                }
            }
            0x007d => {
                let first = word(d, 0)?;
                let last = word(d, 2)?;
                let w = word(d, 4)?;
                let hidden = word(d, 8)? & 1 != 0;
                if first > last || last > 256 {
                    return Err(BAD.into());
                }
                limits.layout((last - first + 1) as usize)?;
                for c in first..=last.min(255) {
                    s.cols.insert(c, if hidden { 0 } else { w });
                }
            }
            0x00e5 => {
                let count = word(d, 0)? as usize;
                if d.len() != 2 + 8 * count {
                    return Err(BAD.into());
                }
                limits.layout(count)?;
                for i in 0..count {
                    let k = 2 + 8 * i;
                    let (r1, r2, c1, c2) = (
                        word(d, k)?,
                        word(d, k + 2)?,
                        word(d, k + 4)?,
                        word(d, k + 6)?,
                    );
                    if r1 > r2 || c1 > c2 || c2 >= 256 {
                        return Err(BAD.into());
                    }
                    s.merges.push((r1, c1, r2, c2));
                }
            }
            0x002f => return Err("Зашифрованный XLS: сохраните незашифрованную копию".into()),
            _ => {}
        }
    }
    Ok(())
}

fn parse_stream(b: &[u8]) -> Res<Book> {
    if b.len() > 64 * 1024 * 1024 {
        return Err(LARGE.into());
    }
    let mut limits = Limits {
        records: MAX_RECORDS,
        cells: MAX_CELLS,
        bytes: MAX_TEXT,
        layout: 200_000,
    };
    let mut pos = 0;
    let (t, d) = record(b, &mut pos, &mut limits.records)?;
    bof(t, d, 5)?;
    let mut entries = Vec::new();
    let mut offsets = BTreeSet::new();
    let mut sst = Vec::new();
    let mut seen_sst = false;
    let mut book = Book {
        sheets: Vec::new(),
        xf: Vec::new(),
        formats: BTreeMap::new(),
        skipped: 0,
        date1904: false,
    };
    loop {
        let (t, d) = record(b, &mut pos, &mut limits.records)?;
        match t {
            0x000a if d.is_empty() => break,
            0x000a | 0x0809 => return Err(BAD.into()),
            0x002f => return Err("Зашифрованный XLS: сохраните незашифрованную копию".into()),
            0x0085 => {
                if entries.len() >= MAX_SHEETS {
                    return Err(LARGE.into());
                }
                let off = dword(d, 0)? as usize;
                let a = *d.get(4).ok_or(BAD)? & 3;
                let kind = *d.get(5).ok_or(BAD)?;
                let n = *d.get(6).ok_or(BAD)? as usize;
                let flags = *d.get(7).ok_or(BAD)?;
                if n == 0 || n > 31 || a > 2 || flags > 1 || !offsets.insert(off) {
                    return Err(BAD.into());
                }
                let name = Pieces::new(vec![&d[8..]]).string(n, flags)?;
                entries.push((off, a != 0, kind, name));
            }
            0x00fc => {
                if seen_sst {
                    return Err(BAD.into());
                }
                seen_sst = true;
                let mut blob = continued(d, b, &mut pos, &mut limits.records)?;
                let total = blob.u32()? as usize;
                let count = blob.u32()? as usize;
                if count > MAX_CELLS {
                    return Err(LARGE.into());
                }
                if total < count {
                    return Err(BAD.into());
                }
                for _ in 0..count {
                    let s = blob.xlstr()?;
                    limits.text(s.len())?;
                    sst.push(s);
                }
            }
            0x00e0 => {
                if book.xf.len() >= MAX_FMT {
                    return Err(LARGE.into());
                }
                book.xf.push(word(d, 2)?);
            }
            0x041e => {
                if book.formats.len() >= MAX_FMT {
                    return Err(LARGE.into());
                }
                let id = word(d, 0)?;
                let mut parts = continued(&d[2..], b, &mut pos, &mut limits.records)?;
                let s = parts.xlstr()?;
                limits.text(s.len())?;
                book.formats.insert(id, s);
            }
            0x0022 => {
                book.date1904 = word(d, 0)? != 0;
            }
            _ => {}
        }
    }
    for (off, hidden, kind, name) in entries {
        if off < pos || off >= b.len() {
            return Err(BAD.into());
        }
        if kind != 0 {
            book.skipped += 1;
            continue;
        }
        let end = offsets
            .range((std::ops::Bound::Excluded(off), std::ops::Bound::Unbounded))
            .next()
            .copied()
            .unwrap_or(b.len());
        let mut sheet = Sheet {
            name,
            hidden,
            ..Sheet::default()
        };
        worksheet(&b[off..end], &mut sheet, &sst, &mut limits)?;
        book.sheets.push(sheet);
    }
    if book.sheets.is_empty() {
        return Err("В XLS нет поддерживаемых рабочих листов".into());
    }
    Ok(book)
}
fn read(bytes: &[u8]) -> Res<Book> {
    let cfb = Cfb::open(bytes)?;
    let name = if cfb.has_stream("Workbook") {
        "Workbook"
    } else if cfb.has_stream("Book") {
        "Book"
    } else {
        return Err("Не найден поток Workbook/Book в XLS".into());
    };
    parse_stream(&cfb.stream(name)?)
}

impl Book {
    fn number(&self, n: f64, xf: u16) -> String {
        let id = self.xf.get(xf as usize).copied().unwrap_or(0);
        let custom = self.formats.get(&id).map(String::as_str).unwrap_or("");
        let precision = match (id, custom) {
            (9, _) | (_, "0%") => Some(0),
            (10, _) | (_, "0.00%") => Some(2),
            (_, "0.0%") => Some(1),
            _ => None,
        };
        if let Some(p) = precision {
            if (n * 100.).is_finite() {
                return format!("{:.*}%", p, n * 100.);
            }
        }
        let date = matches!(id, 14..=17 | 22)
            || matches!(
                custom.to_ascii_lowercase().as_str(),
                "m/d/yy" | "mm/dd/yyyy" | "dd/mm/yyyy" | "yyyy-mm-dd" | "dd.mm.yyyy" | "d.m.yyyy"
            );
        if date && (0.0..2_956_000.0).contains(&n) {
            let days = n.floor() as i64;
            let mut s = if !self.date1904 && days == 60 {
                "1900-02-29".into()
            } else {
                super::super::core::ymd(
                    (days
                        - if self.date1904 {
                            24107
                        } else if days < 60 {
                            25568
                        } else {
                            25569
                        })
                        * 86400,
                )
            };
            if id == 22 {
                let mins = (n.fract() * 1440.).floor() as u16;
                let _ = write!(s, " {:02}:{:02}", mins / 60, mins % 60);
            }
            return s;
        }
        n.to_string()
    }
    fn display(&self, c: &Cell) -> String {
        match &c.value {
            Value::S(s) => s.clone(),
            Value::N(n) => self.number(*n, c.xf),
            Value::Bool(v) => {
                if *v {
                    "ИСТИНА".into()
                } else {
                    "ЛОЖЬ".into()
                }
            }
            Value::Error(e) => err_text(*e).into(),
            Value::Blank => String::new(),
        }
    }
    fn note(&self) -> String {
        let mut s = NOTE.to_string();
        if self.skipped > 0 {
            let _ = write!(s, " Пропущено листов не с таблицами: {}.", self.skipped);
        }
        s
    }
    fn model(&self) -> Json {
        let mut sheets = Vec::new();
        for sheet in &self.sheets {
            let (mut nr, mut nc) = (0, 0);
            let mut cells = Vec::new();
            let mut trunc = false;
            for (&(r, c), cell) in &sheet.cells {
                let (ri, ci) = (r as usize + 1, c as usize + 1);
                if ri > MAX_ROWS_VIEW || ci > MAX_COLS_VIEW {
                    trunc = true;
                    continue;
                }
                let v = self.display(cell);
                let mut j = Json::obj()
                    .with("v", &v)
                    .with("raw", cell.formula.as_deref().unwrap_or(&v));
                if cell.formula.is_some() {
                    j.set("f", true);
                    j.set("cached", true);
                }
                match &cell.value {
                    Value::N(n) => j.set("num", *n),
                    Value::Bool(_) => j.set("valueType", "boolean"),
                    Value::Error(_) => j.set("valueType", "error"),
                    _ => j.set("valueType", "text"),
                }
                cells.push((addr(r, c), j));
                nr = nr.max(ri);
                nc = nc.max(ci);
            }
            let mut merges = Vec::new();
            for &(r1, c1, r2, c2) in &sheet.merges {
                if r2 as usize >= MAX_ROWS_VIEW || c2 as usize >= MAX_COLS_VIEW {
                    trunc = true;
                    continue;
                }
                nr = nr.max(r2 as usize + 1);
                nc = nc.max(c2 as usize + 1);
                merges.push(Json::Str(format!("{}:{}", addr(r1, c1), addr(r2, c2))));
            }
            let cols = (nc + 3).clamp(8, MAX_COLS_VIEW);
            let widths = (0..cols)
                .map(|c| {
                    Json::Num(match sheet.cols.get(&(c as u16)) {
                        Some(0) => 0.,
                        Some(w) => (5. + 7. * (*w as f64 / 256.)).round().clamp(12., 1024.),
                        None => 76.,
                    })
                })
                .collect();
            let heights = sheet
                .rows
                .iter()
                .filter(|(r, _)| (**r as usize) < MAX_ROWS_VIEW)
                .map(|(r, h)| {
                    (
                        (usize::from(*r) + 1).to_string(),
                        Json::Num(if *h == 0 {
                            0.
                        } else {
                            (*h as f64 / 15.).round().clamp(1., 546.)
                        }),
                    )
                })
                .collect();
            sheets.push(
                Json::obj()
                    .with("name", &sheet.name)
                    .with("hidden", sheet.hidden)
                    .with("rows", (nr + 10).clamp(20, MAX_ROWS_VIEW))
                    .with("cols", cols)
                    .with("widths", Json::Arr(widths))
                    .with("heights", Json::Obj(heights))
                    .with("cells", Json::Obj(cells))
                    .with("merges", Json::Arr(merges))
                    .with("arrays", Json::arr())
                    .with("freeze", Json::Null)
                    .with("drawings", Json::arr())
                    .with("truncated", trunc),
            );
        }
        Json::obj()
            .with("kind", "xlsx")
            .with("legacy", true)
            .with("editable", false)
            .with("note", self.note())
            .with("styles", Json::arr())
            .with("sheets", Json::Arr(sheets))
    }
    fn extract(&self) -> Res<Extracted> {
        let mut marked = String::new();
        let mut unknown = 0;
        for s in &self.sheets {
            if s.hidden {
                marked.push(HID_START);
            }
            let _ = writeln!(
                marked,
                "Лист «{}»{}",
                s.name,
                if s.hidden { " (скрыт)" } else { "" }
            );
            for (&(r, c), cell) in &s.cells {
                let hidden =
                    !s.hidden && (s.rows.get(&r) == Some(&0) || s.cols.get(&c) == Some(&0));
                if hidden {
                    marked.push(HID_START);
                }
                let text = self.display(cell);
                let loc = addr(r, c);
                if let Some(f) = cell.formula.as_deref() {
                    if f == UNKNOWN {
                        unknown += 1;
                    }
                    let _ = writeln!(
                        marked,
                        "{loc}: {f} → сохранённый результат: {}",
                        if text.is_empty() {
                            "(пусто)"
                        } else {
                            &text
                        }
                    );
                } else {
                    let _ = writeln!(marked, "{loc}: {text}");
                }
                if hidden {
                    marked.push(HID_END);
                }
                if marked.len() > 16 * 1024 * 1024 {
                    return Err(LARGE.into());
                }
            }
            if s.hidden {
                marked.push(HID_END);
            }
        }
        let mut notes = vec![self.note()];
        if unknown != 0 {
            notes.push(format!("Для {unknown} формул исходная запись сложнее поддерживаемых выражений; показаны только сохранённые результаты."));
        }
        Ok(Extracted {
            marked,
            notes,
            ..Default::default()
        })
    }
}
pub(super) fn model(bytes: &[u8]) -> Res<Json> {
    Ok(read(bytes)?.model())
}
pub(super) fn extract(bytes: &[u8]) -> Res<Extracted> {
    read(bytes)?.extract()
}

#[cfg(test)]
mod tests {
    use super::*;
    // Synthetic two-sheet workbook, exported by LibreOffice Calc as MS Excel 97.
    // Contains mixed RK/MULRK cells, Cyrillic SST, formulas (including a cached
    // string), a percentage and a merge. No real student work or external links.
    const REAL: &[u8] = include_bytes!("fixtures/grid-biff8.xls");
    #[test]
    fn actual_biff8_workbook_views_and_extracts() {
        let m = model(REAL).unwrap();
        let s = m.get("sheets").idx(0);
        assert_eq!(s.get("name").as_str(), Some("Заказы"));
        let c = s.get("cells");
        assert_eq!(c.get("A2").get("v").as_str(), Some("Тетрадь"));
        assert_eq!(c.get("D2").get("num").as_f64(), Some(60.));
        assert_eq!(c.get("D2").get("raw").as_str(), Some("=(B2*C2)"));
        assert_eq!(c.get("D3").get("raw").as_str(), Some("=SUM(B2:C2)"));
        assert_eq!(c.get("B3").get("num").as_f64(), Some(-2.));
        assert_eq!(c.get("C3").get("num").as_f64(), Some(12.5));
        assert_eq!(c.get("E2").get("v").as_str(), Some("15%"));
        assert_eq!(c.get("E3").get("valueType").as_str(), Some("boolean"));
        assert_eq!(c.get("F2").get("v").as_str(), Some("заказ принят"));
        assert_eq!(s.get("merges").idx(0).as_str(), Some("A5:B5"));
        assert_eq!(
            m.get("sheets").idx(1).get("name").as_str(),
            Some("Контроль")
        );
        let ex = extract(REAL).unwrap().marked;
        for item in [
            "Лист «Заказы»",
            "D2: =(B2*C2) → сохранённый результат: 60",
            "F2: =\"заказ принят\"",
            "Лист «Контроль»",
            "A1: Итого",
        ] {
            assert!(ex.contains(item), "{item}");
        }
    }
    #[test]
    fn sst_continue_character_width_switch_and_rich_tail() {
        // First string: two low bytes; then a UTF-16 chunk in the same string.
        // Last 4 bytes of the rich text formatting cross a record boundary.
        let mut parts = Pieces::new(vec![
            &[4, 0, 8, 1, 0, b'A', b'B'],
            &[1, 22, 4, 23, 4, 1],
            &[0, 0, 0, 1, 0, 0, b'Z'],
        ]);
        assert_eq!(parts.xlstr().unwrap(), "ABЖЗ");
        assert_eq!(parts.xlstr().unwrap(), "Z");
        let mut broken = Pieces::new(vec![&[1, 0, 1, 5], &[1, 0]]);
        assert!(broken.xlstr().is_err());
    }
    #[test]
    fn rejects_encryption_old_and_incomplete_workbooks() {
        let mut b = vec![9, 8, 4, 0, 0, 6, 5, 0];
        b.extend([47, 0, 0, 0, 10, 0, 0, 0]);
        assert!(parse_stream(&b).err().unwrap().contains("Зашифрован"));
        b[4] = 0;
        b[5] = 5;
        assert!(parse_stream(&b).is_err());
        let cfb = Cfb::open(REAL).unwrap();
        let wb = cfb.stream("Workbook").unwrap();
        for n in [0, 1, 8, 64, 256, 800, 1024] {
            assert!(parse_stream(&wb[..n]).is_err());
        }
        assert!(extract(b"unrelated raw metadata").is_err());
    }
    #[test]
    fn conditional_expression_keeps_compiler_hints_out_of_source() {
        // TRUE, AttrIf, 7, AttrGoto, 9, IF with three operands.
        let tokens = [
            0x1d, 1, 0x19, 2, 0, 0, 0x1e, 7, 0, 0x19, 8, 0, 0, 0x1e, 9, 0, 0x42, 3, 1, 0,
        ];
        assert_eq!(expr(&tokens).as_deref(), Some("=IF(TRUE,7,9)"));
        assert!(expr(&[0x01, 0, 0, 0, 0]).is_none()); // shared expression pointer, not a reference formula
    }
    #[test]
    fn no_recalc_and_hidden_evidence() {
        let b = Book {
            sheets: vec![Sheet {
                name: "Лист".into(),
                rows: [(1, 0)].into(),
                cols: [(2, 0)].into(),
                cells: [
                    (
                        (0, 0),
                        Cell {
                            value: Value::N(7.),
                            formula: Some("=1+1".into()),
                            xf: 0,
                        },
                    ),
                    (
                        (1, 1),
                        Cell {
                            value: Value::S("Скрытый ответ".into()),
                            formula: None,
                            xf: 0,
                        },
                    ),
                    (
                        (0, 2),
                        Cell {
                            value: Value::Error(7),
                            formula: Some(UNKNOWN.into()),
                            xf: 0,
                        },
                    ),
                ]
                .into(),
                ..Default::default()
            }],
            formats: BTreeMap::new(),
            xf: vec![],
            skipped: 0,
            date1904: false,
        };
        let e = b.extract().unwrap();
        assert!(e.visible().contains("сохранённый результат: 7"));
        assert!(!e.visible().contains("Скрытый ответ"));
        assert!(!e.visible().contains("#DIV/0!"));
        assert!(e.hidden().join(" ").contains("#DIV/0!"));
    }
}
