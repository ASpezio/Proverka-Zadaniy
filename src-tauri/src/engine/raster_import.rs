//! TIFF scans and still AVIF: validate sizes before invoking a decoder.
//! TIFF data travels through anonymous pipes; the student file is never executed,
//! interpolated into a command, or written out unencrypted for conversion.
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BAD: &str = "Повреждённый или неподдерживаемый заголовок изображения";
const LIMIT: &str =
    "Изображение превышает лимит: 24 МБ, 16 страниц, 20 Мп на страницу и 48 Мп суммарно";
const MAX_BYTES: usize = 24 * 1024 * 1024;
const MAX_OUTPUT: usize = 32 * 1024 * 1024;
const MAX_PAGES: usize = 16;
fn pixels(w: u32, h: u32) -> Result<u64, String> {
    let n = u64::from(w) * u64::from(h);
    if n == 0 || w.max(h) > 16000 || n > 20_000_000 {
        Err(LIMIT.into())
    } else {
        Ok(n)
    }
}
pub fn is_tiff(path: &str) -> bool {
    matches!(super::core::ext_of(path).as_str(), "tif" | "tiff")
}
pub fn is_avif(path: &str) -> bool {
    super::core::ext_of(path) == "avif"
}

pub fn tiff_dimensions(b: &[u8]) -> Result<Vec<(u32, u32)>, String> {
    if b.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    let le = match b.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        Some(b"II+\0" | b"MM\0+") => {
            return Err("BigTIFF не поддерживается. Сохраните обычный TIFF или PNG.".into())
        }
        _ => return Err(BAD.into()),
    };
    let u16at = |i: usize| -> Result<u16, String> {
        let v = b.get(i..i + 2).ok_or(BAD)?.try_into().unwrap();
        Ok(if le {
            u16::from_le_bytes(v)
        } else {
            u16::from_be_bytes(v)
        })
    };
    let u32at = |i: usize| -> Result<u32, String> {
        let v = b.get(i..i + 4).ok_or(BAD)?.try_into().unwrap();
        Ok(if le {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        })
    };
    let mut pos = u32at(4)? as usize;
    let mut seen = Vec::new();
    let mut dims = Vec::new();
    let mut total = 0;
    while pos != 0 {
        if pos < 8 || pos >= b.len() || seen.contains(&pos) {
            return Err(BAD.into());
        }
        if dims.len() >= MAX_PAGES {
            return Err(LIMIT.into());
        }
        seen.push(pos);
        let count = u16at(pos)? as usize;
        if count > 512 {
            return Err(BAD.into());
        }
        let mut wh = [None, None];
        for i in 0..count {
            let at = pos + 2 + i * 12;
            let tag = u16at(at)?;
            if tag == 256 || tag == 257 {
                let idx = (tag - 256) as usize;
                if wh[idx].is_some() || u32at(at + 4)? != 1 {
                    return Err(BAD.into());
                }
                wh[idx] = Some(match u16at(at + 2)? {
                    3 => u16at(at + 8)? as u32,
                    4 => u32at(at + 8)?,
                    _ => return Err(BAD.into()),
                });
            }
            // Avoid hidden secondary image trees that are not in the primary page chain.
            if tag == 330 {
                return Err("Пирамидальный TIFF с вложенными страницами не поддерживается. Сохраните плоский TIFF или отдельные PNG.".into());
            }
        }
        let (w, h) = (wh[0].ok_or(BAD)?, wh[1].ok_or(BAD)?);
        total += pixels(w, h)?;
        if total > 48_000_000 {
            return Err(LIMIT.into());
        }
        dims.push((w, h));
        pos = u32at(pos + 2 + count * 12)? as usize;
    }
    if dims.is_empty() {
        Err(BAD.into())
    } else {
        Ok(dims)
    }
}

struct BoxCursor<'a> {
    data: &'a [u8],
}
impl<'a> BoxCursor<'a> {
    fn next(&mut self, budget: &mut usize) -> Result<Option<(&'a [u8], &'a [u8])>, String> {
        if self.data.is_empty() {
            return Ok(None);
        }
        *budget = budget.checked_sub(1).ok_or(BAD)?;
        let b = self.data;
        let typ = b.get(4..8).ok_or(BAD)?;
        let n = u32::from_be_bytes(b[0..4].try_into().unwrap());
        let (head, len) = match n {
            0 => (8, b.len()),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(
                    b.get(8..16).ok_or(BAD)?.try_into().unwrap(),
                ))
                .map_err(|_| BAD)?,
            ),
            _ => (8, n as usize),
        };
        let body = b.get(head..len).ok_or(BAD)?;
        self.data = &b[len..];
        Ok(Some((typ, body)))
    }
}
// Only still AVIF. Every declared image dimension (including grid tiles and alpha)
// must fit the budget before the WebView receives the file for decoding.
pub fn avif_dimensions(b: &[u8]) -> Result<(), String> {
    if b.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    if b.get(4..8) != Some(b"ftyp") {
        return Err(BAD.into());
    }
    let mut boxes = BoxCursor { data: b };
    let mut budget = 4096;
    let mut brand = false;
    let mut total = 0u64;
    let mut sizes = 0;
    while let Some((kind, body)) = boxes.next(&mut budget)? {
        match kind {
            b"ftyp" => {
                if body.len() < 8 || body.len() % 4 != 0 {
                    return Err(BAD.into());
                }
                for v in std::iter::once(&body[..4]).chain(body[8..].chunks_exact(4)) {
                    if v == b"avis" {
                        return Err(
                            "Анимированный AVIF не поддерживается. Сохраните отдельный кадр."
                                .into(),
                        );
                    }
                    brand |= v == b"avif";
                }
            }
            b"moov" => {
                return Err(
                    "Анимированный AVIF не поддерживается. Сохраните отдельный кадр.".into(),
                )
            }
            b"meta" => {
                let mut m = BoxCursor {
                    data: body.get(4..).ok_or(BAD)?,
                };
                while let Some((k, x)) = m.next(&mut budget)? {
                    if k != b"iprp" {
                        continue;
                    }
                    let mut r = BoxCursor { data: x };
                    while let Some((k, y)) = r.next(&mut budget)? {
                        if k != b"ipco" {
                            continue;
                        }
                        let mut c = BoxCursor { data: y };
                        while let Some((k, s)) = c.next(&mut budget)? {
                            if k == b"ispe" {
                                if s.len() != 12 {
                                    return Err(BAD.into());
                                }
                                let w = u32::from_be_bytes(s[4..8].try_into().unwrap());
                                let h = u32::from_be_bytes(s[8..12].try_into().unwrap());
                                total += pixels(w, h)?;
                                sizes += 1;
                                if sizes > 64 || total > 48_000_000 {
                                    return Err(LIMIT.into());
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if sizes == 0 || !brand {
        Err(BAD.into())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn decoder(count: usize) -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    // Static program, input exclusively on stdin. The native Windows Imaging
    // Component TIFF codec is part of Windows, not an Office/Store extension.
    const SCRIPT: &str = r#"$ErrorActionPreference='Stop'
try {
 Add-Type -AssemblyName PresentationCore
 $stream=[IO.MemoryStream]::new()
 [Console]::OpenStandardInput().CopyTo($stream); $stream.Position=0
 $dec=[System.Windows.Media.Imaging.TiffBitmapDecoder]::new($stream,[System.Windows.Media.Imaging.BitmapCreateOptions]::IgnoreColorProfile,[System.Windows.Media.Imaging.BitmapCacheOption]::OnDemand)
 if($dec.Frames.Count -ne [int]$env:PV_TIFF_FRAMES){throw 'frames'}
 $out=[Console]::OpenStandardOutput()
 foreach($f in $dec.Frames){
  $w=$f.PixelWidth; $h=$f.PixelHeight
  if($w -le 0 -or $h -le 0 -or ([long]$w*$h) -gt 20000000){throw 'dimensions'}
  $scale=[Math]::Min(1.0,2000.0/[Math]::Max($w,$h))
  $o=1
  if($f.Metadata){try{$v=$f.Metadata.GetQuery('/ifd/{ushort=274}');if($null -ne $v){$o=[int]$v}}catch{}}
  $matrix=switch($o){
   2{ -1,0,0,1 } 3{ -1,0,0,-1 } 4{ 1,0,0,-1 } 5{ 0,1,1,0 }
   6{ 0,1,-1,0 } 7{ 0,-1,-1,0 } 8{ 0,-1,1,0 } default{ 1,0,0,1 }
  }
  $bmp=$f
  if($scale -lt 1 -or $o -ne 1){
   $transform=[System.Windows.Media.MatrixTransform]::new(($matrix[0]*$scale),($matrix[1]*$scale),($matrix[2]*$scale),($matrix[3]*$scale),0,0)
   $bmp=[System.Windows.Media.Imaging.TransformedBitmap]::new($f,$transform)
  }
  $flat=[System.Windows.Media.Imaging.FormatConvertedBitmap]::new($bmp,[System.Windows.Media.PixelFormats]::Bgr24,$null,0)
  $encoder=[System.Windows.Media.Imaging.PngBitmapEncoder]::new()
  $encoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($flat,$null,$null,$null))
  $mem=[IO.MemoryStream]::new()
  try{$encoder.Save($mem);$mem.WriteTo($out)}finally{$mem.Dispose()}
 }
 $out.Flush()
}catch{exit 1}"#;
    let system = std::env::var_os("SystemRoot").ok_or("Не найдена системная папка Windows")?;
    let mut cmd = Command::new(
        std::path::Path::new(&system).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
    );
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-Command",
        SCRIPT,
    ])
    .env("PV_TIFF_FRAMES", count.to_string())
    .creation_flags(0x08000000);
    Ok(cmd)
}
#[cfg(not(windows))]
fn decoder(_count: usize) -> Result<Command, String> {
    let mut cmd = Command::new("convert");
    cmd.args([
        "-limit",
        "memory",
        "128MiB",
        "-limit",
        "map",
        "192MiB",
        "-limit",
        "disk",
        "0",
        "tiff:-",
        "-auto-orient",
        "-resize",
        "2000x2000>",
        "-background",
        "white",
        "-alpha",
        "remove",
        "-strip",
        "-depth",
        "8",
        "png24:-",
    ]);
    Ok(cmd)
}

pub fn tiff_pages(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let dims = tiff_dimensions(bytes)?;
    let mut child = decoder(dims.len())?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Не удалось запустить локальный декодер TIFF: {e}"))?;
    let mut input = child.stdin.take().ok_or(BAD)?;
    let mut output = child.stdout.take().ok_or(BAD)?;
    let result = std::thread::scope(|s| -> Result<_, String> {
        let writer = s.spawn(move || input.write_all(bytes));
        let reader = s.spawn(move || {
            let mut b = Vec::new();
            (&mut output)
                .take(MAX_OUTPUT as u64 + 1)
                .read_to_end(&mut b)
                .map(|_| b)
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Ok(st),
                Ok(None) if start.elapsed() < Duration::from_secs(30) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                r => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(if r.is_err() {
                        "Ошибка локального декодера TIFF"
                    } else {
                        "Время чтения TIFF превысило 30 секунд"
                    }
                    .to_owned());
                }
            }
        };
        let res = reader.join().map_err(|_| BAD)?.map_err(|e| e.to_string())?;
        let wr = writer.join().map_err(|_| BAD)?;
        if res.len() > MAX_OUTPUT {
            return Err("Страницы TIFF после преобразования больше 32 МБ".into());
        }
        let status = status?;
        if !status.success() || wr.is_err() {
            return Err("Не удалось декодировать все страницы TIFF. Проверьте кодек и целостность файла; можно пересохранить его в PNG.".into());
        }
        Ok(res)
    })?;
    let mut frames = Vec::new();
    let mut b = result.as_slice();
    while !b.is_empty() {
        if !b.starts_with(b"\x89PNG\r\n\x1a\n") || frames.len() >= dims.len() {
            return Err(BAD.into());
        }
        let (w, h) = super::imgfit::dims(b).ok_or(BAD)?;
        if w == 0 || h == 0 || w.max(h) > 2001 {
            return Err(BAD.into());
        }
        let mut i = 8;
        loop {
            let hdr = b.get(i..i + 8).ok_or(BAD)?;
            let len = u32::from_be_bytes(hdr[..4].try_into().unwrap()) as usize;
            if len > b.len() - i - 8 || b.len() - i - 8 - len < 4 {
                return Err(BAD.into());
            }
            i += 12 + len;
            if &hdr[4..] == b"IEND" {
                break;
            }
        }
        frames.push(b[..i].to_vec());
        b = &b[i..];
    }
    if frames.len() != dims.len() {
        return Err("Локальный декодер прочитал не все страницы TIFF".into());
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TIFF: &[u8] = include_bytes!("../../../tools/fixtures/raster/two-pages.tiff");
    const AVIF: &[u8] = include_bytes!("../../../tools/fixtures/raster/still.avif");
    #[test]
    fn raster_import_validates_input_before_decoder() {
        assert_eq!(tiff_dimensions(TIFF).unwrap(), vec![(120, 80), (120, 80)]);
        avif_dimensions(AVIF).unwrap();
        assert!(tiff_dimensions(AVIF).is_err());
        assert!(avif_dimensions(TIFF).is_err());
        assert!(tiff_dimensions(b"II+\0").unwrap_err().contains("BigTIFF"));
        let mut b = AVIF.to_vec();
        let i = b.windows(4).position(|v| v == b"ispe").unwrap() + 8;
        b[i..i + 4].copy_from_slice(&0xffff_ffffu32.to_be_bytes());
        assert!(avif_dimensions(&b).unwrap_err().contains("лимит"));
        let mut b = AVIF.to_vec();
        b[8..12].copy_from_slice(b"avis");
        assert!(avif_dimensions(&b).unwrap_err().contains("Анимированный"));
        let mut b = TIFF.to_vec();
        let ifd = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes(b[ifd..ifd + 2].try_into().unwrap()) as usize;
        let next = ifd + 2 + 12 * count;
        b[next..next + 4].copy_from_slice(&(ifd as u32).to_le_bytes());
        assert!(tiff_dimensions(&b).is_err());
    }
    #[test]
    fn raster_import_converts_two_pages_not_just_thumbnail() {
        let pages = tiff_pages(TIFF).unwrap();
        assert_eq!(pages.len(), 2);
        assert_ne!(pages[0], pages[1]);
        for im in pages {
            assert!(im.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(super::super::imgfit::dims(&im), Some((120, 80)));
        }
        let doc = super::super::docview::model("image.TIF", TIFF).unwrap();
        assert_eq!(doc.get("frames").as_arr().len(), 2);
        let av = super::super::docview::model("sample.AVIF", AVIF).unwrap();
        assert!(av
            .get("src")
            .str_or("")
            .starts_with("data:image/avif;base64,"));
    }
}
