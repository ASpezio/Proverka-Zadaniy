//! Small read-only subset of MS-ODRAW for the PPT canvas. A picture is reached
//! only via the current slide's pib -> current Dgg/BStore -> embedded BLIP.
//! External links, OLE objects and executable/vector payloads are never opened.
use super::{record, word, Block, Budget, Json, Rec, Slide, BAD, R};
use std::collections::{BTreeMap, BTreeSet};

// MS-PPT §§2.9.14, 2.9.20: only accept an explicit uniform paragraph/run
// covering this entire text (+ paragraph terminator). Never guess sizes from
// bytes within an unknown run or copy the first run's font onto mixed text.
#[derive(Default)]
pub(super) struct TextStyle {
    pt: Option<u16>,
    align: Option<&'static str>,
    bold: bool,
    italic: bool,
    underline: bool,
    color: Option<String>,
}
pub(super) fn uniform_style(d: &[u8], text: &str) -> Option<TextStyle> {
    let count = u32::try_from(text.encode_utf16().count().checked_add(1)?).ok()?;
    let read = |i: usize| d.get(i..i + 2).map(|p| u16::from_le_bytes([p[0], p[1]]));
    if word(d, 0).ok()? != count || read(4)? > 4 {
        return None;
    }
    let pf = word(d, 6).ok()?;
    if pf & !0x003fffff != 0 || pf & (1 << 20) != 0 {
        return None;
    } // tab stops or extended PF: skip
    let mut i = 10usize;
    if pf & 15 != 0 {
        i += 2;
    }
    for (flag, n) in [(7, 2), (4, 2), (6, 2), (5, 4)] {
        if pf & (1 << flag) != 0 {
            i += n;
        }
    }
    let mut t = TextStyle::default();
    if pf & (1 << 11) != 0 {
        t.align = match read(i)? {
            0 => Some("left"),
            1 => Some("center"),
            2 => Some("right"),
            3 => Some("justify"),
            _ => None,
        };
        i += 2;
    }
    for flag in [12, 13, 14, 8, 10, 15, 16] {
        if pf & (1 << flag) != 0 {
            i += 2;
        }
    }
    if pf & 0x000e0000 != 0 {
        i += 2;
    }
    if pf & (1 << 21) != 0 {
        i += 2;
    }
    if word(d, i).ok()? != count {
        return None;
    }
    let cf = word(d, i + 4).ok()?;
    i += 8;
    if cf & !0x00efffff != 0 {
        return None;
    } // no extra version-dependent fields
    if cf & 0xffff != 0 {
        let flags = u32::from(read(i)?) & cf;
        i += 2;
        t.bold = flags & 1 != 0;
        t.italic = flags & 2 != 0;
        t.underline = flags & 4 != 0;
    }
    for flag in [16, 21, 22, 23] {
        if cf & (1 << flag) != 0 {
            i += 2;
        }
    }
    if cf & (1 << 17) != 0 {
        t.pt = Some(read(i)?).filter(|v| (1..=400).contains(v));
        i += 2;
    }
    if cf & (1 << 18) != 0 {
        let c = d.get(i..i + 4)?;
        if c[3] == 0xfe {
            t.color = Some(format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
        }
        i += 4;
    }
    if cf & (1 << 19) != 0 {
        i += 2;
    }
    (i == d.len()).then_some(t)
}

#[derive(Default)]
pub(super) struct Props {
    pub picture: u32,
    pub fill: Option<String>,
    pub line: Option<String>,
    solid: Option<u32>,
    fill_flags: u32,
    line_flags: u32,
    hidden: bool,
    cropped: bool,
}
impl Props {
    pub fn read(&mut self, r: Rec<'_>) -> R<()> {
        let n = usize::from(r.vi >> 4);
        for p in r.b.get(..6 * n).ok_or(BAD)?.chunks_exact(6) {
            let id = u16::from_le_bytes([p[0], p[1]]);
            if id & 0x8000 != 0 {
                continue;
            } // never interpret complex payload
            let v = word(p, 2)?;
            let rgb = || (v >> 24 == 0).then(|| format!("#{:02X}{:02X}{:02X}", p[2], p[3], p[4]));
            match id & 0x3fff {
                0x100..=0x103 if v != 0 => self.cropped = true,
                0x104 => self.picture = v,
                0x180 => self.solid = Some(v),
                0x181 => self.fill = rgb(),
                0x1bf => self.fill_flags = v,
                0x1c0 => self.line = rgb(),
                0x1ff => self.line_flags = v,
                0x3bf => self.hidden = (v & 0x00020002) == 0x00020002,
                _ => (),
            }
        }
        Ok(())
    }
    pub fn visible_picture(&self) -> u32 {
        if self.cropped {
            0
        } else {
            self.picture
        }
    }
    pub fn hide(&self) -> bool {
        self.hidden
    }
    fn fill_rgb(&self) -> Option<&str> {
        (self.solid.unwrap_or(0) == 0 && self.fill_flags & 0x00100010 != 0x00100000)
            .then_some(self.fill.as_deref())
            .flatten()
    }
    fn line_rgb(&self) -> Option<&str> {
        (self.line_flags & 0x00080008 != 0x00080000)
            .then_some(self.line.as_deref())
            .flatten()
    }
}

pub(super) struct Art {
    pub rect: [f64; 4],
    pub typ: u16,
    pub props: Props,
    pub blocks: std::ops::Range<usize>,
}
impl Art {
    pub fn model(&self, blocks: &[Block]) -> Json {
        let [x, y, w, h] = self.rect;
        let mut v = Json::obj()
            .with("x", 100. * x)
            .with("y", 100. * y)
            .with("w", 100. * w)
            .with("h", 100. * h);
        let text = &blocks[self.blocks.clone()];
        if self.typ == 75 || self.props.picture != 0 {
            return v
                .with("t", "pic")
                .with("pictureRef", self.props.visible_picture());
        }
        let geom = match self.typ {
            1 | 202 => "rect",
            2 => "roundRect",
            3 => "ellipse",
            _ => "",
        };
        if geom.is_empty() && text.is_empty() {
            return v.with("t", "obj");
        }
        if !geom.is_empty() {
            v.set("geom", geom);
            if let Some(c) = self.props.fill_rgb() {
                v.set("fill", c);
            }
            if let Some(c) = self.props.line_rgb() {
                v.set("line", c);
            }
        }
        let title = text.first().is_some_and(|b| matches!(b.typ, 0 | 6));
        let paras = text
            .iter()
            .map(|b| {
                let mut run = Json::obj().with("t", b.text.trim());
                let mut para = Json::obj().with("pi", -1);
                let fallback = if matches!(b.typ, 0 | 6) { 32 } else { 18 };
                let mut pt = fallback;
                if let Some(t) = b.style.as_ref() {
                    pt = t.pt.map(i32::from).unwrap_or(fallback);
                    if let Some(a) = t.align {
                        para.set("align", a);
                    }
                    if let Some(c) = &t.color {
                        run.set("color", c.as_str());
                    }
                    for (k, v) in [("b", t.bold), ("i", t.italic), ("u", t.underline)] {
                        if v {
                            run.set(k, true);
                        }
                    }
                }
                para.with("sz", pt).with("runs", vec![run])
            })
            .collect::<Vec<_>>();
        v.with("t", "sp")
            .with("ph", if title { "title" } else { "" })
            .with("paras", paras)
    }
}

fn raster(r: Rec<'_>) -> Option<&[u8]> {
    let n = match (r.t, r.vi) {
        (0xf01e, 0x6e00) | (0xf01d, 0x46a0 | 0x6e20) => 17,
        (0xf01e, 0x6e10) | (0xf01d, 0x46b0 | 0x6e30) => 33,
        _ => return None,
    };
    let b = r.b.get(n..)?;
    if b.len() > (8 << 20)
        || !(if r.t == 0xf01e {
            b.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                && b.ends_with(b"\x00\x00\x00\x00IEND\xaeB\x60\x82")
        } else {
            b.starts_with(b"\xff\xd8\xff") && b.ends_with(b"\xff\xd9")
        })
    {
        return None;
    }
    let (w, h) = super::super::super::imgfit::dims(b)?;
    (w > 0 && h > 0 && w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= 24_000_000)
        .then_some(b)
}

// One string per referenced shared picture, no duplicate payload per shape.
pub(super) fn media(
    mut container: &[u8],
    delay: &[u8],
    slides: &[Slide],
    lim: &mut Budget,
) -> R<BTreeMap<u32, Vec<u8>>> {
    let used: BTreeSet<u32> = slides
        .iter()
        .flat_map(|s| s.art.iter().map(|x| x.props.visible_picture()))
        .filter(|&x| x > 0)
        .collect();
    let mut result = BTreeMap::new();
    if used.is_empty() {
        return Ok(result);
    }
    let mut bytes_left = 24 << 20;
    let mut inspection_left = 48usize << 20;
    let mut pixels_left = 64_000_000u64;
    while let Some(dgg) = lim.next(&mut container)? {
        if dgg.t != 0xf000 {
            continue;
        }
        let mut group = dgg.b;
        while let Some(store) = lim.next(&mut group)? {
            if store.t != 0xf001 {
                continue;
            }
            let mut list = store.b;
            let mut ix = 0u32;
            while let Some(e) = lim.next(&mut list)? {
                ix += 1;
                if !used.contains(&ix) || e.t != 0xf007 || e.b.len() < 36 {
                    continue;
                }
                let name_len = usize::from(e.b[33]);
                let Some(tail) = e.b.get(36 + name_len..) else {
                    continue;
                };
                let rec = if tail.is_empty() {
                    record(delay, word(e.b, 28)? as usize)
                } else {
                    record(tail, 0)
                };
                let Ok(rec) = rec else { continue };
                if rec.b.len() > (8 << 20) + 33
                    || rec.b.len() > inspection_left
                    || result.len() >= 512
                {
                    continue;
                }
                inspection_left -= rec.b.len();
                let Some(p) = raster(rec) else {
                    continue;
                };
                if p.len() > bytes_left {
                    continue;
                }
                bytes_left -= p.len();
                let Some((w, h)) = super::super::super::imgfit::dims(p) else {
                    continue;
                };
                let pixels = u64::from(w) * u64::from(h);
                if pixels > pixels_left {
                    continue;
                }
                pixels_left -= pixels;
                result.insert(ix, p.to_vec());
            }
            return Ok(result);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raster_checks_record_variant_dimensions_and_completeness() {
        let header = [
            vec![0; 17],
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec(),
            10000u32.to_be_bytes().to_vec(),
            10000u32.to_be_bytes().to_vec(),
            b"\0\0\0\0IEND\xaeB\x60\x82".to_vec(),
        ]
        .concat();
        assert!(raster(Rec {
            t: 0xf01e,
            vi: 0x6e00,
            b: &header
        })
        .is_none());
        assert!(raster(Rec {
            t: 0xf01e,
            vi: 0x6e10,
            b: &header
        })
        .is_none());
        assert!(raster(Rec {
            t: 0xf01d,
            vi: 0x46a0,
            b: &header
        })
        .is_none());
    }
    #[test]
    fn cropped_payload_not_exposed_and_hidden_slides_excluded_from_grading() {
        let mut p = Props::default();
        p.read(Rec {
            t: 0xf00b,
            vi: 0x23,
            b: &[4, 0x41, 7, 0, 0, 0, 0, 1, 1, 0, 0, 0],
        })
        .unwrap();
        assert_eq!(p.picture, 7);
        assert_eq!(p.visible_picture(), 0);
        let art = |id| Art {
            rect: [0.; 4],
            typ: 75,
            props: Props {
                picture: id,
                ..Default::default()
            },
            blocks: 0..0,
        };
        let deck = super::super::Deck {
            ratio: 0.75,
            wpt: 720.,
            slides: vec![
                Slide {
                    art: vec![art(9)],
                    hidden: true,
                    ..Default::default()
                },
                Slide {
                    art: vec![art(2), art(2), art(4)],
                    ..Default::default()
                },
            ],
            media: [(9, vec![1]), (2, vec![2]), (4, vec![3])]
                .into_iter()
                .collect(),
        };
        assert_eq!(super::super::visible_picture_ids(&deck), vec![2, 4]);
    }
}
