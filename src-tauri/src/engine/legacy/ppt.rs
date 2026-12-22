//! PowerPoint 97–2003. Follow the *current* object graph, not historical
//! byte strings. MS-PPT §§2.1.2, 2.3.2–4, 2.4.14, 2.7.1–2 and 2.9.
//! https://learn.microsoft.com/openspecs/office_file_formats/ms-ppt/1fc22d56-28f9-4818-bd45-67c2bf721ccf
use super::super::{
    docx::{Extracted, HID_END, HID_START},
    json::Json,
};
use super::cfb::Cfb;
use std::collections::{BTreeMap, BTreeSet};

#[path = "ppt_visual.rs"]
mod visual;

type R<T> = Result<T, String>;
const BAD: &str = "Повреждена структура презентации PowerPoint 97–2003";
const BIG: &str = "Презентация превышает предел безопасного чтения PPT";
const ENC: &str = "Презентация защищена паролем; сохраните незашифрованную копию";
const NOTE: &str = "Показаны текст, расположение блоков, простые фигуры и встроенные PNG/JPEG. Шрифты и оформление приблизительные. Сложная графика, анимация, заметки и вложенные объекты не воспроизводятся. Модель получает текст. Встроенные рисунки видимых слайдов доступны для распознавания в работах, если разрешена обработка изображений. Полный слайд фотографией не отправляется.";
const DOC: u16 = 1000;
const SLIDE: u16 = 1006;
const SLIDE_PERSIST: u16 = 1011;
const DRAWING: u16 = 1036;
const OUTLINE_REF: u16 = 3998;
const TEXT_HEADER: u16 = 3999;
const TEXT_CHARS: u16 = 4000;
const TEXT_BYTES: u16 = 4008;
const SLIDE_LIST: u16 = 4080;

fn word(b: &[u8], i: usize) -> R<u32> {
    b.get(i..i + 4)
        .and_then(|v| v.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| BAD.into())
}
#[derive(Copy, Clone)]
struct Rec<'a> {
    t: u16,
    vi: u16,
    b: &'a [u8],
}
fn record(b: &[u8], at: usize) -> R<Rec<'_>> {
    let a = b.get(at..).ok_or(BAD)?;
    let len = word(a, 4)? as usize;
    let body = a.get(8..).and_then(|s| s.get(..len)).ok_or(BAD)?;
    Ok(Rec {
        t: u16::from_le_bytes([a[2], a[3]]),
        vi: u16::from_le_bytes([a[0], a[1]]),
        b: body,
    })
}
fn expect(typ: u16, b: &[u8], at: usize) -> R<Rec<'_>> {
    let r = record(b, at)?;
    if r.t != typ {
        return Err(BAD.into());
    }
    Ok(r)
}
struct Budget {
    records: usize,
    text: usize,
    entries: usize,
}
impl Budget {
    fn new() -> Self {
        Self {
            records: 250_000,
            text: 4 << 20,
            entries: 250_000,
        }
    }
    fn next<'a>(&mut self, data: &mut &'a [u8]) -> R<Option<Rec<'a>>> {
        if data.is_empty() {
            return Ok(None);
        }
        self.records = self.records.checked_sub(1).ok_or(BIG)?;
        let r = record(data, 0)?;
        *data = &data[8 + r.b.len()..];
        Ok(Some(r))
    }
    fn text(&mut self, r: Rec<'_>) -> R<String> {
        self.text = self.text.checked_sub(r.b.len()).ok_or(BIG)?;
        if r.t == TEXT_CHARS && r.b.len() % 2 != 0 {
            return Err(BAD.into());
        }
        let clean = |c: char| match c {
            '\r' | '\u{b}' | '\n' => Some('\n'),
            '\t' => Some('\t'),
            HID_START | HID_END => None,
            c if c.is_control() => None,
            c => Some(c),
        };
        // MS-PPT TextBytesAtom is zero-extended Unicode, NOT an ANSI code page.
        let s: String = if r.t == TEXT_BYTES {
            r.b.iter()
                .copied()
                .map(char::from)
                .filter_map(clean)
                .collect()
        } else {
            char::decode_utf16(
                r.b.chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]])),
            )
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .filter_map(clean)
            .collect()
        };
        Ok(s)
    }
}
#[derive(Default)]
struct Block {
    typ: u32,
    style_seen: bool,
    style: Option<visual::TextStyle>,
    text: String,
    rect: Option<[f64; 4]>,
}
#[derive(Default)]
struct Slide {
    blocks: Vec<Block>,
    hidden: bool,
    art: Vec<visual::Art>,
}
struct Deck {
    ratio: f64,
    wpt: f64,
    media: BTreeMap<u32, Vec<u8>>,
    slides: Vec<Slide>,
}

fn directory(data: &[u8], current: &[u8], lim: &mut Budget) -> R<(u32, BTreeMap<u32, usize>)> {
    let u = expect(4086, current, 0)?;
    match word(u.b, 4)? {
        0xe391c05f => (),
        0xf3d1c4df => return Err(ENC.into()),
        _ => return Err(BAD.into()),
    }
    let mut at = word(u.b, 8)? as usize;
    let mut root = None;
    let mut map = BTreeMap::new();
    for _ in 0..4096 {
        let ue = expect(4085, data, at)?;
        if !matches!(ue.b.len(), 28 | 32) {
            return Err(BAD.into());
        }
        if root.is_none() {
            if ue.b.len() == 32 && word(ue.b, 28)? != 0 {
                return Err(ENC.into());
            }
            root = Some(word(ue.b, 16)?);
        }
        let prev = word(ue.b, 8)? as usize;
        let dir = word(ue.b, 12)? as usize;
        if prev >= dir || dir >= at {
            return Err(BAD.into());
        }
        let pd = expect(6002, data, dir)?;
        let mut d = pd.b;
        while !d.is_empty() {
            let a = word(d, 0)?;
            let id = a & 0x000f_ffff;
            let n = (a >> 20) as usize;
            if id == 0 || n == 0 || id + n as u32 > 0x10_0000 {
                return Err(BAD.into());
            }
            lim.entries = lim.entries.checked_sub(n).ok_or(BIG)?;
            let rest = d.get(4..4 + n * 4).ok_or(BAD)?;
            for i in 0..n {
                let p = word(rest, 4 * i)? as usize;
                if p >= dir || p < prev {
                    return Err(BAD.into());
                }
                map.entry(id + i as u32).or_insert(p); // newest edit visited first
            }
            d = &d[4 + n * 4..];
        }
        if prev == 0 {
            return Ok((root.ok_or(BAD)?, map));
        }
        at = prev;
    }
    Err(BIG.into())
}

fn anchor(b: &[u8], size: (f64, f64)) -> Option<[f64; 4]> {
    let p = |i: usize| match b.len() {
        8 => Some(i16::from_le_bytes([b[i * 2], b[i * 2 + 1]]) as f64),
        16 => Some(i32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().ok()?) as f64),
        _ => None,
    };
    let (t, l, r, h) = (
        p(0)? / size.1,
        p(1)? / size.0,
        p(2)? / size.0,
        p(3)? / size.1,
    );
    // Off-canvas and group-local shapes still have text in reading view.
    if l < 0. || t < 0. || r > 1. || h > 1. || r <= l || h <= t {
        None
    } else {
        Some([l, t, r - l, h - t])
    }
}
fn add_atom(block: &mut Block, r: Rec<'_>, lim: &mut Budget) -> R<()> {
    block.text.push_str(&lim.text(r)?);
    Ok(())
}
fn set_style(b: &mut Block, d: &[u8]) {
    if !b.style_seen {
        b.style_seen = true;
        b.style = visual::uniform_style(d, &b.text);
    }
}
fn shape(
    mut d: &[u8],
    outline: &mut [Option<Block>],
    slide: &mut Slide,
    size: (f64, f64),
    lim: &mut Budget,
) -> R<()> {
    let (mut rect, mut textbox, mut flags, mut typ) = (None, None, 0, 0);
    let mut props = visual::Props::default();
    while let Some(r) = lim.next(&mut d)? {
        match r.t {
            0xf010 => rect = anchor(r.b, size),
            0xf00d => textbox = Some(r.b),
            0xf00a => {
                flags = word(r.b, 4)?;
                typ = r.vi >> 4;
            }
            0xf00b | 0xf121 | 0xf122 => props.read(r)?,
            _ => (),
        }
    }
    let mut tb = textbox.unwrap_or(&[]);
    let deleted = flags & 0x8 != 0 || props.hide();
    let mut blocks = Vec::<Block>::new();
    while let Some(r) = lim.next(&mut tb)? {
        match r.t {
            OUTLINE_REF => {
                let idx = word(r.b, 0)? as usize;
                let b = outline.get_mut(idx).ok_or(BAD)?.take();
                if let Some(b) = b {
                    blocks.push(b)
                }
            }
            TEXT_HEADER if !deleted => blocks.push(Block {
                typ: word(r.b, 0)?,
                ..Default::default()
            }),
            4001 if !deleted => {
                if let Some(b) = blocks.last_mut() {
                    set_style(b, r.b);
                }
            }
            TEXT_BYTES | TEXT_CHARS if !deleted => {
                let b = blocks.last_mut().ok_or(BAD)?;
                add_atom(b, r, lim)?;
            }
            _ => (),
        }
    }
    if !deleted {
        let first = slide.blocks.len();
        for mut b in blocks {
            if !b.text.trim().is_empty() {
                if flags & 2 == 0 {
                    b.rect = rect
                }
                slide.blocks.push(b);
            }
        }
        // Group-local anchors and master/background shapes are not slide-space geometry.
        if flags & (0x400 | 0x1 | 0x2) == 0 {
            if let Some(rect) = rect {
                if slide.art.len() >= 4096 {
                    return Err(BIG.into());
                }
                slide.art.push(visual::Art {
                    rect,
                    typ,
                    props,
                    blocks: first..slide.blocks.len(),
                });
            }
        }
    }
    Ok(())
}
fn drawing(
    mut d: &[u8],
    level: usize,
    outline: &mut [Option<Block>],
    s: &mut Slide,
    size: (f64, f64),
    lim: &mut Budget,
) -> R<()> {
    if level > 32 {
        return Err(BIG.into());
    }
    while let Some(r) = lim.next(&mut d)? {
        match r.t {
            0xf002 | 0xf003 => drawing(r.b, level + 1, outline, s, size, lim)?,
            0xf004 => shape(r.b, outline, s, size, lim)?,
            _ => (), // never descend into embedded objects, notes, metadata etc.
        }
    }
    Ok(())
}
fn slide(
    r: Rec<'_>,
    mut outline: Vec<Option<Block>>,
    size: (f64, f64),
    lim: &mut Budget,
) -> R<Slide> {
    let mut s = Slide::default();
    let mut d = r.b;
    while let Some(rec) = lim.next(&mut d)? {
        match rec.t {
            DRAWING => drawing(rec.b, 0, &mut outline, &mut s, size, lim)?,
            // MS-PPT §2.6.6: transition flags (u16 after two 4-byte values
            // and the effect direction and type bytes).
            1017 => s.hidden = rec.b.get(10).ok_or(BAD)? & 4 != 0,
            _ => (),
        }
    }
    s.blocks.extend(
        outline
            .into_iter()
            .flatten()
            .filter(|b| !b.text.trim().is_empty()),
    );
    Ok(s)
}
fn parse_streams(data: &[u8], user: &[u8], pictures: Option<&[u8]>) -> R<Deck> {
    let mut lim = Budget::new();
    let (root, map) = directory(data, user, &mut lim)?;
    let mut doc = expect(DOC, data, *map.get(&root).ok_or(BAD)?)?.b;
    let (mut size, mut slide_list) = (None, None);
    let mut drawing_group: &[u8] = &[];
    while let Some(r) = lim.next(&mut doc)? {
        match r.t {
            1001 => {
                let (w, h) = (word(r.b, 0)? as i32, word(r.b, 4)? as i32);
                if w <= 0 || h <= 0 {
                    return Err(BAD.into());
                }
                size = Some((w as f64, h as f64));
            }
            1035 => drawing_group = r.b,
            SLIDE_LIST if r.vi >> 4 == 0 => {
                if slide_list.replace(r.b).is_some() {
                    return Err(BAD.into());
                }
            }
            _ => (),
        }
    }
    let size = size.ok_or(BAD)?;
    let mut data_list = slide_list.unwrap_or(&[]);
    let mut live = Vec::<(usize, Vec<Option<Block>>)>::new();
    let mut seen = BTreeSet::new();
    while let Some(r) = lim.next(&mut data_list)? {
        match r.t {
            SLIDE_PERSIST => {
                let off = *map.get(&word(r.b, 0)?).ok_or(BAD)?;
                if !seen.insert(off) {
                    return Err(BAD.into());
                }
                if live.len() >= 4096 {
                    return Err(BIG.into());
                }
                live.push((off, Vec::new()));
            }
            TEXT_HEADER => {
                live.last_mut().ok_or(BAD)?.1.push(Some(Block {
                    typ: word(r.b, 0)?,
                    ..Default::default()
                }));
            }
            4001 => {
                if let Some(b) = live
                    .last_mut()
                    .and_then(|s| s.1.last_mut())
                    .and_then(Option::as_mut)
                {
                    set_style(b, r.b);
                }
            }
            TEXT_BYTES | TEXT_CHARS => {
                let b = live
                    .last_mut()
                    .and_then(|x| x.1.last_mut())
                    .and_then(Option::as_mut)
                    .ok_or(BAD)?;
                add_atom(b, r, &mut lim)?;
            }
            _ => (),
        }
    }
    let mut slides = Vec::with_capacity(live.len());
    for (off, outline) in live {
        slides.push(slide(expect(SLIDE, data, off)?, outline, size, &mut lim)?);
    }
    if slides.is_empty() {
        return Err("В презентации нет слайдов".into());
    }
    Ok(Deck {
        ratio: size.1 / size.0,
        wpt: size.0 / 8.,
        media: match pictures {
            Some(p) => visual::media(drawing_group, p, &slides, &mut lim)?,
            None => BTreeMap::new(),
        },
        slides,
    })
}
fn parse(bytes: &[u8], with_media: bool) -> R<Deck> {
    let f = Cfb::open(bytes)?;
    if f.has_stream("EncryptedPackage") || f.has_stream("EncryptionInfo") {
        return Err(ENC.into());
    }
    if !f.has_stream("Current User") || !f.has_stream("PowerPoint Document") {
        return Err("Это не презентация PowerPoint 97–2003".into());
    }
    let pics = if with_media && f.has_stream("Pictures") {
        f.stream("Pictures")?
    } else {
        Vec::new()
    };
    parse_streams(
        &f.stream("PowerPoint Document")?,
        &f.stream("Current User")?,
        with_media.then_some(pics.as_slice()),
    )
}
pub(super) fn model(bytes: &[u8]) -> R<Json> {
    let deck = parse(bytes, true)?;
    let pictures: BTreeMap<String, Json> = deck
        .media
        .iter()
        .filter_map(|(id, data)| {
            super::super::docview::raster_url(data)
                .ok()
                .map(|u| (id.to_string(), Json::from(u)))
        })
        .collect();
    let slides = deck
        .slides
        .into_iter()
        .map(|s| {
            let title = s
                .blocks
                .iter()
                .find(|b| matches!(b.typ, 0 | 6))
                .map(|b| b.text.trim())
                .unwrap_or("");
            let boxes = s
                .blocks
                .iter()
                .filter_map(|b| {
                    b.rect.map(|[x, y, w, h]| {
                        Json::obj()
                            .with("x", x)
                            .with("y", y)
                            .with("w", w)
                            .with("h", h)
                            .with("text", b.text.trim())
                    })
                })
                .collect::<Vec<_>>();
            let shapes = s.art.iter().map(|a| a.model(&s.blocks)).collect::<Vec<_>>();
            let mut v = Json::obj()
                .with("shapes", shapes)
                .with("title", title)
                .with("boxes", boxes)
                .with("hidden", s.hidden);
            v.set(
                "paragraphs",
                s.blocks.into_iter().map(|b| b.text).collect::<Vec<_>>(),
            );
            v
        })
        .collect::<Vec<_>>();
    Ok(Json::obj()
        .with("kind", "legacy-ppt")
        .with("slides", slides)
        .with("ratio", deck.ratio)
        .with("wpt", deck.wpt)
        .with("pictures", pictures)
        .with("note", NOTE)
        .with("editable", false))
}
fn visible_picture_ids(deck: &Deck) -> Vec<u32> {
    let mut seen = BTreeSet::new();
    deck.slides
        .iter()
        .filter(|s| !s.hidden)
        .flat_map(|s| s.art.iter())
        .map(|a| a.props.visible_picture())
        .filter(|id| deck.media.contains_key(id) && seen.insert(*id))
        .take(60)
        .collect()
}
// Preserve slide order, without sending duplicate pictures, cropped originals,
// hidden slides, linked pictures or other historic objects out for recognition.
pub(super) fn work_pictures(bytes: &[u8]) -> R<Vec<Vec<u8>>> {
    let mut deck = parse(bytes, true)?;
    Ok(visible_picture_ids(&deck)
        .iter()
        .filter_map(|id| deck.media.remove(id))
        .collect())
}
pub(super) fn extract(bytes: &[u8]) -> R<Extracted> {
    let deck = parse(bytes, true)?;
    let mut e = Extracted {
        images: visible_picture_ids(&deck).len(),
        notes: vec![NOTE.into()],
        ..Default::default()
    };
    let mut nonempty = false;
    for (i, s) in deck.slides.into_iter().enumerate() {
        if s.hidden {
            e.marked.push(HID_START)
        }
        e.marked.push_str(&format!("Слайд {}\n", i + 1));
        for b in s.blocks {
            e.marked.push_str(b.text.trim());
            e.marked.push('\n');
            nonempty |= !s.hidden;
        }
        if s.hidden {
            e.marked.push(HID_END)
        }
        e.marked.push('\n');
    }
    if !nonempty && e.images == 0 {
        return Err("На видимых слайдах PPT нет извлекаемого текста. Для проверки иллюстраций приложите PDF или изображения слайдов.".into());
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Produced locally by LibreOffice Impress (PowerPoint 97 export) from a
    // wholly synthetic presentation. The third slide has only speaker notes.
    const PPT: &[u8] = include_bytes!("fixtures/slides.ppt");
    #[test]
    fn reads_real_binary_slides_titles_cyrillic_positions_and_empty_slide() {
        let v = model(PPT).unwrap();
        let slides = v.get("slides").as_arr();
        assert_eq!(slides.len(), 3);
        assert_eq!(v.get("ratio").as_f64(), Some(0.75));
        assert_eq!(slides[0].get("title").as_str(), Some("Наблюдение"));
        assert_eq!(slides[1].get("title").as_str(), Some("Выводы"));
        let boxes = slides[0].get("boxes").as_arr();
        assert_eq!(boxes.len(), 2);
        assert_eq!(boxes[0].get("x").as_f64(), Some(0.05));
        assert!(boxes[0].get("y").as_f64().unwrap() < boxes[1].get("y").as_f64().unwrap());
        assert!(slides[2].get("paragraphs").as_arr().is_empty());
        let ex = extract(PPT).unwrap();
        assert!(ex.marked.contains("Проверка суммы: 45 + 5 = 50."));
        assert!(!ex.marked.contains("заметка"));
        assert_eq!(ex.marked.matches("Final result").count(), 1);
    }
    fn atom(t: u16, v: u16, data: &[u8]) -> Vec<u8> {
        [
            v.to_le_bytes().as_slice(),
            t.to_le_bytes().as_slice(),
            (data.len() as u32).to_le_bytes().as_slice(),
            data,
        ]
        .concat()
    }
    fn put(buf: &mut [u8], p: usize, n: u32) {
        buf[p..p + 4].copy_from_slice(&n.to_le_bytes())
    }
    #[test]
    fn latest_save_excludes_deleted_slide_and_reuses_unmodified_live_objects() {
        // Append a legitimate incremental save to the original real stream.
        // Keep only its second slide and a new slide whose text is stored in
        // the document outline rather than directly in the shape.
        let f = Cfb::open(PPT).unwrap();
        let mut data = f.stream("PowerPoint Document").unwrap();
        let mut cur = f.stream("Current User").unwrap();
        let prev = word(&cur, 16).unwrap();
        let mut list = Vec::new();
        for (id, slide_id) in [(15u32, 257u32), (31, 500)] {
            let mut sp = [0u8; 20];
            put(&mut sp, 0, id);
            put(&mut sp, 12, slide_id);
            list.extend(atom(SLIDE_PERSIST, 0, &sp));
        }
        list.extend(atom(TEXT_HEADER, 0, &0u32.to_le_bytes()));
        list.extend(atom(TEXT_BYTES, 0, b"Caf\xe9"));
        let mut da = [0u8; 40];
        put(&mut da, 0, 5760);
        put(&mut da, 4, 4320);
        let doc = data.len() as u32;
        data.extend(atom(
            DOC,
            15,
            &[atom(1001, 1, &da), atom(SLIDE_LIST, 15, &list)].concat(),
        ));
        let slide = data.len() as u32;
        let mut anchor_data = [0u8; 16];
        put(&mut anchor_data, 0, 100);
        put(&mut anchor_data, 4, 200);
        put(&mut anchor_data, 8, 2000);
        put(&mut anchor_data, 12, 1000);
        let shape = atom(
            0xf004,
            15,
            &[
                atom(0xf010, 0, &anchor_data),
                atom(0xf00d, 0, &atom(OUTLINE_REF, 0, &0u32.to_le_bytes())),
            ]
            .concat(),
        );
        data.extend(atom(
            SLIDE,
            15,
            &atom(DRAWING, 15, &atom(0xf002, 15, &atom(0xf003, 15, &shape))),
        ));
        let dir = data.len() as u32;
        let mut pd = [0u8; 16];
        put(&mut pd, 0, 0x100001);
        put(&mut pd, 4, doc);
        put(&mut pd, 8, 0x10001f);
        put(&mut pd, 12, slide);
        data.extend(atom(6002, 0, &pd));
        let edit = data.len() as u32;
        let mut ue = [0u8; 28];
        put(&mut ue, 8, prev);
        put(&mut ue, 12, dir);
        put(&mut ue, 16, 1);
        put(&mut ue, 20, 32);
        data.extend(atom(4085, 0, &ue));
        put(&mut cur, 16, edit);
        let d = parse_streams(&data, &cur, None).unwrap();
        assert_eq!(d.slides.len(), 2);
        assert!(d.slides[0].blocks.iter().any(|b| b.text == "Выводы"));
        assert!(!d.slides[0].blocks.iter().any(|b| b.text == "Наблюдение"));
        assert_eq!(d.slides[1].blocks.len(), 1);
        assert_eq!(d.slides[1].blocks[0].text, "Café");
        assert_eq!(d.slides[1].blocks[0].rect.unwrap()[0], 200. / 5760.);
    }
    #[test]
    fn rejects_encrypted_and_invalid_current_edit_without_scanning_for_text() {
        let f = Cfb::open(PPT).unwrap();
        let data = f.stream("PowerPoint Document").unwrap();
        let mut c = f.stream("Current User").unwrap();
        put(&mut c, 12, 0xf3d1c4df);
        assert_eq!(parse_streams(&data, &c, None).err().as_deref(), Some(ENC));
        put(&mut c, 12, 0xe391c05f);
        put(&mut c, 16, u32::MAX);
        assert!(parse_streams(&data, &c, None).is_err());
    }
    #[test]
    fn protects_hidden_markers_and_refuses_partial_utf16() {
        let raw: Vec<u8> = "А\u{e000}Б\u{e001}\rВ"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut lim = Budget::new();
        assert_eq!(
            lim.text(Rec {
                t: TEXT_CHARS,
                vi: 0,
                b: &raw
            })
            .unwrap(),
            "АБ\nВ"
        );
        assert!(lim
            .text(Rec {
                t: TEXT_CHARS,
                vi: 0,
                b: &raw[..1]
            })
            .is_err());
    }
}
