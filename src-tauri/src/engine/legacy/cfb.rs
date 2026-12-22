//! Read-only, bounded OLE container reader. MS-CFB §§2.2–2.6.1:
//! https://learn.microsoft.com/openspecs/windows_protocols/ms-cfb/
//! Only direct children of the root storage can be opened; names inside embedded
//! documents, macros or deleted directory slots must not impersonate the host.
use std::collections::{BTreeMap, BTreeSet};

const END: u32 = 0xfffffffe;
const FREE: u32 = 0xffffffff;
const FAT: u32 = 0xfffffffd;
const DIF: u32 = 0xfffffffc;
const LIMIT: usize = 96 * 1024 * 1024;
const BAD: &str = "Повреждён контейнер старого файла Office (OLE)";
const BIG: &str = "Файл Office слишком велик для безопасного просмотра";

// Callers only use the following helpers on an already-sized header, entry, or word.
fn u16at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn stream_size(entry: &[u8], v: u16) -> Result<usize, String> {
    // MS-CFB §2.6.1: ignore the high DWORD for compatibility with older V3 writers.
    let hi = if v == 4 { u32at(entry, 124) } else { 0 };
    if hi != 0 || u32at(entry, 120) as usize > LIMIT {
        return Err(BIG.into());
    }
    Ok(u32at(entry, 120) as usize)
}
struct Sectors<'a> {
    bytes: &'a [u8],
    size: usize,
    count: usize,
}
impl<'a> Sectors<'a> {
    fn get(&self, id: u32) -> Result<&'a [u8], String> {
        if id as usize >= self.count {
            return Err(BAD.into());
        }
        let at = (1 + id as usize) * self.size;
        Ok(&self.bytes[at..at + self.size])
    }
}
// All normal chains share a `used` array (small streams share a different one).
// This rejects both cycles and cross-links with other streams or infrastructure.
fn mark(id: u32, used: &mut [bool]) -> Result<(), String> {
    let slot = used.get_mut(id as usize).ok_or(BAD)?;
    if *slot {
        return Err(BAD.into());
    }
    *slot = true;
    Ok(())
}
fn chain(
    mut id: u32,
    fat: &[u32],
    used: &mut [bool],
    expected: Option<usize>,
) -> Result<Vec<u32>, String> {
    let mut list = Vec::new();
    while id != END {
        if expected == Some(list.len()) {
            return Err(BAD.into());
        }
        mark(id, used)?;
        list.push(id);
        id = *fat.get(id as usize).ok_or(BAD)?;
    }
    if expected.is_some_and(|n| n != list.len()) {
        return Err(BAD.into());
    }
    Ok(list)
}
fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks_exact(4).map(|w| u32at(w, 0))
}

struct Stream {
    sectors: Vec<u32>,
    size: usize,
}
pub(super) struct Cfb<'a> {
    file: Sectors<'a>,
    mini: Vec<u32>,
    streams: BTreeMap<String, Stream>,
}
impl<'a> Cfb<'a> {
    pub(super) fn open(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() > LIMIT {
            return Err(BIG.into());
        }
        let h = bytes.get(..512).ok_or(BAD)?;
        if !h.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")
            || u16at(h, 28) != 0xfffe
            || u16at(h, 32) != 6
            || u32at(h, 56) != 4096
        {
            return Err(BAD.into());
        }
        let v = u16at(h, 26);
        let size = match (v, u16at(h, 30)) {
            (3, 9) => 512,
            (4, 12) => 4096,
            _ => return Err(BAD.into()),
        };
        if bytes.len() < size * 3 || bytes.len() % size != 0 {
            return Err(BAD.into());
        }
        let count = bytes.len() / size - 1;
        let file = Sectors { bytes, size, count };
        let n_dir = u32at(h, 40) as usize;
        let n_fat = u32at(h, 44) as usize;
        let n_mfat = u32at(h, 64) as usize;
        let n_dif = u32at(h, 72) as usize;
        if n_dir > count
            || (v == 3 && n_dir != 0)
            || n_fat == 0
            || n_fat > count
            || n_mfat > count
            || n_dif > count
        {
            return Err(BAD.into());
        }
        let mut used = vec![false; count];
        let mut fat_ids = Vec::new();
        let mut dif_ids = Vec::new();
        let mut add_fat = |id, used: &mut [bool]| -> Result<(), String> {
            if id != FREE {
                if fat_ids.len() >= n_fat {
                    return Err(BAD.into());
                }
                mark(id, used)?;
                fat_ids.push(id);
            }
            Ok(())
        };
        for id in words(&h[76..]) {
            add_fat(id, &mut used)?;
        }
        let mut dif = u32at(h, 68);
        for _ in 0..n_dif {
            mark(dif, &mut used)?;
            dif_ids.push(dif);
            let block = file.get(dif)?;
            for id in words(&block[..size - 4]) {
                add_fat(id, &mut used)?;
            }
            dif = u32at(block, size - 4);
        }
        if dif != END || fat_ids.len() != n_fat {
            return Err(BAD.into());
        }
        let mut fat = Vec::with_capacity(count);
        for id in &fat_ids {
            fat.extend(words(file.get(*id)?).take(count - fat.len()));
        }
        if fat.len() != count
            || fat_ids.iter().any(|id| fat[*id as usize] != FAT)
            || dif_ids.iter().any(|id| fat[*id as usize] != DIF)
        {
            return Err(BAD.into());
        }
        let dir = chain(
            u32at(h, 48),
            &fat,
            &mut used,
            if v == 4 { Some(n_dir) } else { None },
        )?;
        // Look directory entries up in-place rather than copying all sector padding.
        let entries = dir.len() * (size / 128);
        let entry = |id: u32| -> Result<&'a [u8], String> {
            let n = id as usize;
            if n >= entries {
                return Err(BAD.into());
            }
            let block = file.get(dir[n / (size / 128)])?;
            let at = n % (size / 128) * 128;
            Ok(&block[at..at + 128])
        };
        let root = entry(0)?;
        if root[66] != 5 || u32at(root, 68) != FREE || u32at(root, 72) != FREE {
            return Err(BAD.into());
        }
        let mini_len = stream_size(root, v)?;
        if mini_len % 64 != 0 {
            return Err(BAD.into());
        }
        let mini = chain(
            u32at(root, 116),
            &fat,
            &mut used,
            Some(mini_len.div_ceil(size)),
        )?;
        let mf_ids = chain(u32at(h, 60), &fat, &mut used, Some(n_mfat))?;
        let n_mini = mini_len / 64;
        let mut mf = Vec::with_capacity(n_mini);
        for id in mf_ids {
            mf.extend(words(file.get(id)?).take(n_mini - mf.len()));
        }
        if mf.len() != n_mini {
            return Err(BAD.into());
        }
        let mut mini_used = vec![false; n_mini];
        let mut seen = vec![false; entries];
        let mut names = BTreeSet::new();
        let mut streams = BTreeMap::new();
        let mut stack = vec![u32at(root, 76)];
        while let Some(id) = stack.pop() {
            if id == FREE {
                continue;
            }
            if names.len() >= 32768 {
                return Err(BIG.into());
            }
            mark(id, &mut seen)?;
            let e = entry(id)?;
            let n = u16at(e, 64) as usize;
            if !(2..=64).contains(&n) || n % 2 != 0 || u16at(e, n - 2) != 0 {
                return Err(BAD.into());
            }
            let name = String::from_utf16(
                &e[..n - 2]
                    .chunks_exact(2)
                    .map(|b| u16at(b, 0))
                    .collect::<Vec<_>>(),
            )
            .map_err(|_| BAD)?
            .to_uppercase();
            if name.is_empty() || name.contains('\0') || !names.insert(name.clone()) {
                return Err(BAD.into());
            }
            stack.extend([u32at(e, 68), u32at(e, 72)]);
            // Never follow a substorage's child pointer.
            if e[66] == 1 {
                continue;
            }
            if e[66] != 2 || u32at(e, 76) != FREE {
                return Err(BAD.into());
            }
            if matches!(name.as_str(), "ENCRYPTEDPACKAGE" | "ENCRYPTIONINFO") {
                return Err("Файл Office зашифрован и не может быть прочитан".into());
            }
            let len = stream_size(e, v)?;
            let start = u32at(e, 116);
            let sectors = if len < 4096 {
                chain(start, &mf, &mut mini_used, Some(len.div_ceil(64)))?
            } else {
                chain(start, &fat, &mut used, Some(len.div_ceil(size)))?
            };
            streams.insert(name, Stream { sectors, size: len });
        }
        Ok(Self {
            file,
            mini,
            streams,
        })
    }
    pub(super) fn has_stream(&self, name: &str) -> bool {
        self.streams.contains_key(&name.to_uppercase())
    }
    pub(super) fn stream(&self, name: &str) -> Result<Vec<u8>, String> {
        let stream = self
            .streams
            .get(&name.to_uppercase())
            .ok_or("В файле Office нет ожидаемого потока данных")?;
        let mut out = Vec::with_capacity(stream.size);
        for &id in &stream.sectors {
            let bytes = if stream.size < 4096 {
                let offset = (id as usize) * 64;
                let block = self
                    .file
                    .get(*self.mini.get(offset / self.file.size).ok_or(BAD)?)?;
                let p = offset % self.file.size;
                &block[p..p + 64]
            } else {
                self.file.get(id)?
            };
            out.extend_from_slice(&bytes[..bytes.len().min(stream.size - out.len())]);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn set32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn set16(b: &mut [u8], at: usize, v: u16) {
        b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn dir_ent(b: &mut [u8], name: &str, kind: u8, start: u32, len: u32) {
        b.fill(0);
        let name: Vec<u16> = name.encode_utf16().collect();
        for (i, c) in name.iter().enumerate() {
            set16(b, i * 2, *c);
        }
        set16(b, 64, (2 + 2 * name.len()) as u16);
        b[66] = kind;
        b[67] = 1;
        for i in [68, 72, 76] {
            set32(b, i, FREE);
        }
        set32(b, 116, start);
        set32(b, 120, len);
    }
    fn sector(b: &mut [u8], size: usize, id: usize) -> &mut [u8] {
        &mut b[(1 + id) * size..(2 + id) * size]
    }
    // Logical sectors: 0 directory; 1 FAT; 2 miniFAT; 3 root mini stream;
    // 4..n normal stream; second directory sector at n+1.
    fn sample(v: u16) -> Vec<u8> {
        let (size, shift) = if v == 3 { (512, 9) } else { (4096, 12) };
        let n = 4096 / size;
        let extra = 4 + n;
        let mut b = vec![0u8; size * (extra + 2)];
        b[..8].copy_from_slice(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
        set16(&mut b, 24, 0x3e);
        set16(&mut b, 26, v);
        set16(&mut b, 28, 0xfffe);
        set16(&mut b, 30, shift);
        set16(&mut b, 32, 6);
        set32(&mut b, 40, if v == 4 { 2 } else { 0 });
        set32(&mut b, 44, 1);
        set32(&mut b, 56, 4096);
        set32(&mut b, 60, 2);
        set32(&mut b, 64, 1);
        set32(&mut b, 68, END);
        b[76..512].fill(0xff);
        set32(&mut b, 76, 1);
        let f = sector(&mut b, size, 1);
        f.fill(0xff);
        for (i, id) in [extra as u32, FAT, END, END].iter().enumerate() {
            set32(f, i * 4, *id);
        }
        // Reverse physical order to exercise non-contiguous indexing.
        for i in 4..extra {
            set32(f, 4 * i, if i == 4 { END } else { (i - 1) as u32 });
        }
        set32(f, 4 * extra, END);
        let d = sector(&mut b, size, 0);
        dir_ent(&mut d[..128], "Root Entry", 5, 3, 192);
        set32(d, 76, 2);
        dir_ent(&mut d[128..256], "Small", 2, 2, 70);
        dir_ent(&mut d[256..384], "Workbook", 2, (extra - 1) as u32, 4096);
        set32(d, 256 + 68, 1);
        set32(d, 256 + 72, 3);
        let nested_id = (size / 128) as u32;
        dir_ent(&mut d[384..512], "ObjectPool", 1, 0, 0);
        set32(d, 384 + 76, nested_id);
        dir_ent(
            &mut sector(&mut b, size, extra)[..128],
            "WordDocument",
            2,
            0,
            6,
        );
        let mf = sector(&mut b, size, 2);
        mf.fill(0xff);
        set32(mf, 0, END);
        set32(mf, 8, 0);
        let m = sector(&mut b, size, 3);
        m[..6].copy_from_slice(b"abcdef");
        m[128..192].fill(0x24);
        for i in 4..extra {
            sector(&mut b, size, i).fill(i as u8);
        }
        b
    }
    #[test]
    fn mini_and_full_streams_in_both_sector_sizes() {
        for v in [3, 4] {
            let b = sample(v);
            let c = Cfb::open(&b).unwrap();
            assert_eq!(
                c.stream("Small").unwrap(),
                [vec![0x24; 64], b"abcdef".to_vec()].concat()
            );
            let big = c.stream("workbook").unwrap();
            assert_eq!(big.len(), 4096);
            assert_eq!(*big.last().unwrap(), 4);
            assert_eq!(big[0], if v == 3 { 11 } else { 4 });
            assert!(c.has_stream("WORKBOOK"));
            assert!(!c.has_stream("WordDocument"));
            assert!(c.stream("ObjectPool").is_err());
        }
    }
    #[test]
    fn directory_cycle_duplicate_and_invalid_name_are_errors() {
        let mut b = sample(3);
        set32(sector(&mut b, 512, 0), 256 + 68, 2);
        assert!(Cfb::open(&b).is_err());
        let mut b = sample(3);
        dir_ent(&mut sector(&mut b, 512, 0)[128..256], "workBOOK", 2, 2, 70);
        assert!(Cfb::open(&b).is_err());
        let mut b = sample(3);
        set16(sector(&mut b, 512, 0), 128 + 64, 66);
        assert!(Cfb::open(&b).is_err());
    }
    #[test]
    fn rejects_chain_alias_cycle_truncation_and_invalid_ids() {
        let mut b = sample(3);
        set32(sector(&mut b, 512, 2), 8, 2);
        assert!(Cfb::open(&b).is_err());
        let mut b = sample(3);
        set32(sector(&mut b, 512, 1), 44, 10);
        set32(sector(&mut b, 512, 1), 40, 11);
        assert!(Cfb::open(&b).is_err());
        let mut b = sample(3);
        set32(sector(&mut b, 512, 0), 256 + 116, 0);
        assert!(Cfb::open(&b).is_err());
        let mut b = sample(3);
        set32(sector(&mut b, 512, 0), 256 + 116, u32::MAX - 10);
        assert!(Cfb::open(&b).is_err());
        let b = sample(3);
        for end in [0, 1, 511, 512, b.len() - 1, b.len() - 512] {
            assert!(Cfb::open(&b[..end]).is_err());
        }
    }
    #[test]
    fn v3_ignores_high_dword_but_v4_enforces_size() {
        let mut b = sample(3);
        set32(sector(&mut b, 512, 0), 256 + 124, 1);
        assert!(Cfb::open(&b).is_ok());
        let mut b = sample(4);
        set32(sector(&mut b, 4096, 0), 256 + 124, 1);
        assert!(Cfb::open(&b).is_err());
    }
    #[test]
    fn rejects_encrypted_container() {
        for name in ["EncryptionInfo", "EncryptedPackage"] {
            let mut b = sample(3);
            dir_ent(&mut sector(&mut b, 512, 0)[128..256], name, 2, 2, 70);
            assert!(Cfb::open(&b).err().unwrap().contains("зашифрован"));
        }
    }
    #[test]
    fn reads_difat_extension_and_rejects_bad_terminator() {
        let mut b = sample(3);
        let sec = 512;
        let n = 109usize * 128 + 1;
        b.resize((n + 1) * sec, 0xff);
        set32(&mut b, 44, 110);
        set32(&mut b, 68, 122);
        set32(&mut b, 72, 1);
        for i in 1..109 {
            set32(&mut b, 76 + 4 * i, (12 + i) as u32);
        }
        let ext = sector(&mut b, sec, 122);
        ext.fill(0xff);
        set32(ext, 0, 121);
        set32(ext, sec - 4, END);
        let fat = sector(&mut b, sec, 1);
        for i in 13..122 {
            set32(fat, 4 * i, FAT);
        }
        set32(fat, 4 * 122, DIF);
        assert_eq!(Cfb::open(&b).unwrap().stream("Small").unwrap().len(), 70);
        set32(sector(&mut b, sec, 122), sec - 4, 122);
        assert!(Cfb::open(&b).is_err());
    }
}
