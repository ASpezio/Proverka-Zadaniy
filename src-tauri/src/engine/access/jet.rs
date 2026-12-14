//! Только каталог MSysObjects и два потока MSysAccessStorage (DirData, Blob).
//! Никаких провайдеров, запросов, обработки событий или открытия самой базы.
//! Формат Jet 4 / ACE: см. docs/access-preview.md.
use std::collections::HashSet;

const PAGE: usize = 4096;
const MAX_ROWS: usize = 32768;
const MAX_OBJECTS: usize = 1024;
const MAX_BLOB: usize = 8 << 20;
const BAD_CATALOG: &str = "Не удалось прочитать системный каталог Access. Проверьте формат, защиту паролем и целостность файла.";
const BAD_STORAGE: &str = "Не удалось прочитать сохранённый макет в MSysAccessStorage. Он может быть повреждён или иметь неподдерживаемый формат.";

fn short(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn long(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}
fn utf16(b: &[u8]) -> Option<String> {
    if b.len() % 2 != 0 {
        return None;
    }
    String::from_utf16(
        &b.chunks_exact(2)
            .map(|x| u16::from_le_bytes([x[0], x[1]]))
            .collect::<Vec<_>>(),
    )
    .ok()
}

// В коротких полях Jet после FF FE возможны чередующиеся блоки
// однобайтовых символов и UTF-16; ноль переключает режим чтения.
fn name(b: &[u8]) -> Option<String> {
    if b.len() > 520 {
        return None;
    }
    let Some(mut s) = b.strip_prefix(&[0xff, 0xfe]) else {
        return utf16(b);
    };
    let mut wide = false;
    let mut units = Vec::new();
    while let Some(&c) = s.first() {
        if c == 0 {
            wide = !wide;
            s = &s[1..];
        } else if wide {
            units.push(short(s, 0)? as u16);
            s = &s[2..];
        } else {
            units.push(c as u16);
            s = &s[1..];
        }
    }
    String::from_utf16(&units).ok()
}

struct Db<'a>(&'a [u8]);
impl<'a> Db<'a> {
    fn page(&self, n: usize) -> Option<&'a [u8]> {
        let at = n.checked_mul(PAGE)?;
        self.0.get(at..at.checked_add(PAGE)?)
    }
    fn record(page: &'a [u8], index: usize) -> Option<&'a [u8]> {
        let n = short(page, 12)?;
        if *page.first()? != 1 || index >= n || n > 255 {
            return None;
        }
        let entry = 14 + 2 * index;
        let start = short(page, entry)?;
        // Сохраняем бит 0x1000: предыдущая удалённая строка может
        // начинаться ровно на конце страницы (4096).
        if start & 0x4000 != 0 {
            return None;
        }
        let start = start & 0x1fff;
        let end = if index == 0 {
            PAGE
        } else {
            short(page, entry - 2)? & 0x1fff
        };
        if start < 14 + 2 * n || start >= end {
            return None;
        }
        page.get(start..end)
    }
    fn ref_row(&self, ptr: usize) -> Option<&'a [u8]> {
        Self::record(self.page(ptr >> 8)?, ptr & 255)
    }
    // Обходим только занятые страницы таблицы. Старые записи на свободных
    // страницах, служебные индексы, связанные и пользовательские таблицы не читаем.
    fn rows(&self, table: usize) -> Option<Vec<&'a [u8]>> {
        let def = self.page(table)?;
        if def[0] != 2 || long(def, 16)? > MAX_ROWS {
            return None;
        }
        let map = self.ref_row(long(def, 55)?)?;
        let mut rows = Vec::new();
        let mut collect = |start: usize, bits: &[u8]| -> Option<()> {
            for (i, byte) in bits.iter().enumerate().filter(|(_, v)| **v != 0) {
                for bit in 0..8 {
                    if byte & (1 << bit) == 0 {
                        continue;
                    }
                    let p = self.page(start.checked_add(8 * i + bit)?)?;
                    if p[0] != 1 || long(p, 4)? != table {
                        continue;
                    }
                    for n in 0..short(p, 12)?.min(255) {
                        if let Some(raw) = Self::record(p, n) {
                            if rows.len() >= MAX_ROWS {
                                return None;
                            }
                            rows.push(raw);
                        }
                    }
                }
            }
            Some(())
        };
        match map.first()? {
            0 => collect(long(map, 1)?, map.get(5..)?)?,
            1 => {
                for (i, ptr) in map[1..].chunks_exact(4).enumerate() {
                    let at = long(ptr, 0)?;
                    if at == 0 {
                        continue;
                    }
                    let page = self.page(at)?;
                    if page[0] != 5 {
                        return None;
                    }
                    collect(i * (PAGE - 4) * 8, &page[4..])?;
                }
            }
            _ => return None,
        }
        Some(rows)
    }
    // Длинное поле Lv: встроенные байты, ссылка на строку LVAL или цепочка.
    fn stream(&self, field: &[u8], limit: usize) -> Option<Vec<u8>> {
        let tag = long(field, 0)?;
        let n = tag & 0x3fff_ffff;
        if n == 0 || n > limit || field.len() < 12 {
            return None;
        }
        if tag >> 30 == 2 {
            return Some(field.get(12..12 + n)?.to_vec());
        }
        if tag >> 30 == 3 {
            return None;
        }
        let mut result = Vec::new();
        let mut next = long(field, 4)?;
        let mut seen = HashSet::new();
        while next != 0 {
            if seen.len() >= 4096
                || !seen.insert(next)
                || self.page(next >> 8)?.get(4..8)? != b"LVAL"
            {
                return None;
            }
            let part = self.ref_row(next)?;
            let data = if tag >> 30 == 1 {
                next = 0;
                part
            } else {
                next = long(part, 0)?;
                &part[4..]
            };
            if data.is_empty() || result.len() + data.len() > n {
                return None;
            }
            result.extend_from_slice(data);
        }
        (result.len() == n).then_some(result)
    }
}

// В обоих системных каталогах границы полей переменной длины идут
// с конца строки, перед количеством полей и маской NULL.
fn variable(raw: &[u8], slot: usize) -> Option<&[u8]> {
    let end = raw.len().checked_sub(2 + short(raw, 0)?.div_ceil(8))?;
    let count = short(raw, end)?;
    if slot >= count {
        return None;
    }
    let i = end.checked_sub(2 * (slot + 1))?;
    let last = short(raw, i.checked_sub(2)?)?;
    if last > end.checked_sub(2 * (count + 1))? {
        return None;
    }
    raw.get(short(raw, i)?..last)
}

pub(super) struct Catalog {
    pub forms: Vec<String>,
    pub reports: Vec<String>,
    storage: Option<usize>,
}
pub(super) fn catalog(bytes: &[u8]) -> Result<Catalog, &'static str> {
    if bytes.get(4..19) == Some(b"Standard Jet DB") && bytes.get(20) == Some(&0) {
        return Err("Базы Access 97 не поддерживаются. Сохраните копию в формате ACCDB.");
    }
    if !matches!(
        bytes.get(4..19),
        Some(b"Standard Jet DB" | b"Standard ACE DB")
    ) || !matches!(bytes.get(20), Some(1..=6))
    {
        return Err(BAD_CATALOG);
    }
    let mut cat = Catalog {
        forms: vec![],
        reports: vec![],
        storage: None,
    };
    // MSysObjects: Id и Type лежат в фиксированной части строки, Name — первое переменное поле.
    for row in Db(bytes).rows(2).ok_or(BAD_CATALOG)? {
        let Some(kind @ (1 | 0x8000 | 0x8004)) = short(row, 10) else {
            continue;
        };
        let Some(label) = variable(row, 0).and_then(name) else {
            continue;
        };
        if label.is_empty() || label.starts_with('~') {
            continue;
        }
        match kind {
            1 if label == "MSysAccessStorage" => cat.storage = long(row, 2).map(|i| i & 0xffffff),
            0x8000 => cat.forms.push(label),
            0x8004 => cat.reports.push(label),
            _ => {}
        }
        if cat.forms.len() + cat.reports.len() > MAX_OBJECTS {
            return Err("В базе больше 1024 форм и отчётов. Выберите меньшую копию базы.");
        }
    }
    Ok(cat)
}

// У базы, сохранённой в другом выпуске Access, может отличаться порядок
// колонок MSysAccessStorage. Определяем позиции по описанию таблицы.
fn fields(def: &[u8]) -> Option<[usize; 5]> {
    let count = short(def, 45)?;
    let indexes = long(def, 51)?;
    if count > 64 || indexes > 64 {
        return None;
    }
    let start = 63 + indexes * 12;
    let mut pos = start + 25 * count;
    let mut slots = [usize::MAX; 5];
    for i in 0..count {
        let size = short(def, pos)?;
        let key = utf16(def.get(pos + 2..pos + 2 + size)?)?;
        pos += 2 + size;
        if let Some(index) = ["Id", "ParentId", "Name", "Type", "Lv"]
            .iter()
            .position(|s| *s == key)
        {
            let col = def.get(start + 25 * i..start + 25 * (i + 1))?;
            if col[0] != [4, 4, 10, 4, 11][index] || col[15] & 1 != 0 {
                return None;
            }
            slots[index] = short(col, 7)?;
        }
    }
    slots.iter().all(|i| *i < count).then_some(slots)
}

struct Entry<'a> {
    id: usize,
    parent: usize,
    name: String,
    folder: bool,
    lv: &'a [u8],
}
fn entry<'a>(row: &'a [u8], slots: &[usize; 5]) -> Option<Entry<'a>> {
    let [id, parent, label, ty, lv] = *slots;
    let kind = long(variable(row, ty)?, 0)?;
    if !matches!(kind, 1 | 2) {
        return None;
    }
    Some(Entry {
        id: long(variable(row, id)?, 0)?,
        parent: long(variable(row, parent)?, 0)?,
        name: name(variable(row, label)?)?,
        folder: kind == 1,
        lv: variable(row, lv).unwrap_or(&[]),
    })
}

fn number(directory: &[u8], object: &str) -> Option<String> {
    let mut rest = directory.get(4..)?;
    while rest.first() == Some(&4) {
        let n = *rest.get(1)? as usize;
        let data = rest.get(2..2 + n)?;
        if n < 6 || short(data, n - 2)? != 0 {
            return None;
        }
        if utf16(&data[..n - 4])? == object {
            return Some(short(data, n - 4)?.to_string());
        }
        rest = &rest[2 + n..];
    }
    None
}

pub(super) fn blob(bytes: &[u8], report: bool, object: &str) -> Result<Vec<u8>, &'static str> {
    let cat = catalog(bytes)?;
    let (folder, names) = if report {
        ("Reports", cat.reports)
    } else {
        ("Forms", cat.forms)
    };
    if !names.iter().any(|s| s == object) {
        return Err("Объект не найден. Возможно, базу изменили. Откройте просмотр заново.");
    }
    let table = cat.storage.ok_or("В базе нет MSysAccessStorage. Для прямого просмотра нужен формат Access 2002–2003 или ACCDB.")?;
    let db = Db(bytes);
    let slots = fields(db.page(table).ok_or(BAD_STORAGE)?).ok_or(BAD_STORAGE)?;
    let entries: Vec<_> = db
        .rows(table)
        .ok_or(BAD_STORAGE)?
        .into_iter()
        .filter_map(|r| entry(r, &slots))
        .collect();
    let child = |parent: usize, label: &str, folder: bool| {
        entries
            .iter()
            .find(|e| {
                e.parent == parent
                    && e.folder == folder
                    && e.name.trim_start_matches('\x03') == label
            })
            .ok_or(BAD_STORAGE)
    };
    let root = entries
        .iter()
        .find(|e| e.folder && e.id == e.parent && e.name == "MSysAccessStorage_ROOT")
        .ok_or(BAD_STORAGE)?;
    let group = child(root.id, folder, true)?;
    let dir = db
        .stream(child(group.id, "DirData", false)?.lv, 256 << 10)
        .ok_or(BAD_STORAGE)?;
    let key = number(&dir, object).ok_or(BAD_STORAGE)?;
    let node = child(group.id, &key, true)?;
    let lv = child(node.id, "Blob", false)?.lv;
    if long(lv, 0).is_some_and(|tag| tag & 0x3fff_ffff > MAX_BLOB) {
        return Err("Макет больше 8 МБ. Для просмотра выберите готовый PDF.");
    }
    db.stream(lv, MAX_BLOB).ok_or(BAD_STORAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_inputs_and_oversize_are_rejected() {
        let db = Db(&[]);
        for size in 0..=128 {
            let bytes = vec![255; size];
            assert!(catalog(&bytes).is_err());
            assert!(db.stream(&bytes, MAX_BLOB).is_none());
            assert!(variable(&bytes, 0).is_none());
            assert!(fields(&bytes).is_none());
        }
        let mut lv = vec![0; 12];
        lv[..4].copy_from_slice(&(0x80000000 | (MAX_BLOB as u32 + 1)).to_le_bytes());
        assert!(db.stream(&lv, MAX_BLOB).is_none());
        assert_eq!(name(&[0xff, 0xfe, b'A', 0, 0x14, 4]).as_deref(), Some("AД"));
    }

    #[test]
    fn lval_chain_has_exact_length_and_no_cycles() {
        let mut data = vec![0u8; 3 * PAGE];
        let descriptor = [2u8, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for i in 1..=2 {
            let page = &mut data[i * PAGE..(i + 1) * PAGE];
            page[0] = 1;
            page[4..8].copy_from_slice(b"LVAL");
            page[12] = 1;
            page[14..16].copy_from_slice(&((PAGE - 5) as u16).to_le_bytes());
            page[PAGE - 1] = i as u8;
        }
        data[2 * PAGE - 4] = 2; // указатель вперёд на вторую порцию
        assert_eq!(Db(&data).stream(&descriptor, 2), Some(vec![1, 2]));
        data[3 * PAGE - 4] = 1; // указатель назад
        assert!(Db(&data).stream(&descriptor, 2).is_none());
        data[3 * PAGE - 4] = 0;
        data[2 * PAGE + 15] |= 0x40; // удалённое значение
        assert!(Db(&data).stream(&descriptor, 2).is_none());
    }

    #[test]
    fn deleted_first_slot_does_not_hide_the_next_record() {
        let mut page = [0; PAGE];
        page[0] = 1;
        page[12] = 2;
        page[14..18].copy_from_slice(&[0, 0xd0, 0xfd, 0x0f]);
        page[PAGE - 3..].copy_from_slice(b"abc");
        assert_eq!(Db::record(&page, 0), None);
        assert_eq!(Db::record(&page, 1), Some(&b"abc"[..]));
    }
}
