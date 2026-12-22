//! Limited XML reader for the diagrams.net interchange vocabulary. No resource
//! resolution, DTD, custom entities, namespaces processing or recursive token reads.
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct El {
    pub name: String,
    attrs: BTreeMap<String, String>,
    pub kids: Vec<El>,
    pub text: String,
    pub child_offsets: Vec<usize>, // positions in direct text, preserving mixed XML content

}
impl El {
    pub fn a(&self, k: &str) -> &str {
        self.attrs.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn kid(&self, k: &str) -> Option<&Self> {
        self.kids.iter().find(|c| c.name == k)
    }
}
const BAD: &str = "Некорректный XML схемы";
fn entity_text(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut s = s;
    while let Some((head, tail)) = s.split_once('&') {
        out.push_str(head);
        let end = tail.as_bytes().iter().take(12).position(|b| *b == b';').ok_or(BAD)?;
        let ent = &tail[..end];
        let c = match ent {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let v = if let Some(h) = ent.strip_prefix("#x") {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    ent.strip_prefix('#').and_then(|v| v.parse::<u32>().ok())
                };
                v.and_then(char::from_u32)
                    .filter(|c| !c.is_control() || matches!(c, '\t' | '\r' | '\n'))
                    .ok_or(BAD)?
            }
        };
        out.push(c);
        s = &tail[end + 1..];
    }
    out.push_str(s);
    Ok(out)
}
fn take_name<'a>(s: &mut &'a str) -> Result<&'a str, String> {
    let n = s
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'.' | b'-') || *b >= 128)
        .count();
    if n == 0 || n > 256 {
        return Err(BAD.into());
    }
    let (a, b) = s.split_at(n);
    *s = b;
    Ok(a)
}
fn add(el: El, stack: &mut [El], root: &mut Option<El>) -> Result<(), String> {
    if let Some(p) = stack.last_mut() {
        p.child_offsets.push(p.text.len());
        p.kids.push(el);
    } else if root.replace(el).is_some() {
        return Err(BAD.into());
    }
    Ok(())
}
pub(super) fn parse(s: &str) -> Result<El, String> {
    let mut s = s.trim_start_matches('\u{feff}');
    let mut stack: Vec<El> = Vec::new();
    let mut root = None;
    let mut count = 0usize;
    while !s.is_empty() {
        if let Some(t) = s.strip_prefix("<!--") {
            s = t.split_once("-->").ok_or(BAD)?.1;
        } else if let Some(t) = s.strip_prefix("<![CDATA[") {
            let (txt, rem) = t.split_once("]]>").ok_or(BAD)?;
            stack.last_mut().ok_or(BAD)?.text.push_str(txt);
            s = rem;
        } else if s.starts_with("<!") {
            return Err("DTD и объявления сущностей не поддерживаются".into());
        } else if let Some(t) = s.strip_prefix("<?") {
            s = t.split_once("?>").ok_or(BAD)?.1;
        } else if let Some(t) = s.strip_prefix("</") {
            s = t;
            let name = take_name(&mut s)?;
            s = s.trim_start().strip_prefix('>').ok_or(BAD)?;
            let el = stack.pop().ok_or(BAD)?;
            if el.name != name {
                return Err(BAD.into());
            }
            add(el, &mut stack, &mut root)?;
        } else if let Some(t) = s.strip_prefix('<') {
            s = t;
            count += 1;
            if count > 40_000 || stack.len() >= 64 {
                return Err("Превышена сложность XML схемы".into());
            }
            let mut el = El {
                name: take_name(&mut s)?.to_owned(),
                ..Default::default()
            };
            loop {
                let rem = s.trim_start();
                if let Some(t) = rem.strip_prefix("/>") {
                    s = t;
                    add(el, &mut stack, &mut root)?;
                    break;
                }
                if let Some(t) = rem.strip_prefix('>') {
                    s = t;
                    stack.push(el);
                    break;
                }
                if rem.len() == s.len() || el.attrs.len() >= 128 {
                    return Err(BAD.into());
                }
                s = rem;
                let k = take_name(&mut s)?;
                s = s.trim_start().strip_prefix('=').ok_or(BAD)?.trim_start();
                let q = s.chars().next().filter(|c| matches!(c, '"' | '\'')).ok_or(BAD)?;
                let (v, t) = s[1..].split_once(q).ok_or(BAD)?;
                if v.contains('<') || el.attrs.insert(k.to_owned(), entity_text(v)?).is_some() {
                    return Err(BAD.into());
                }
                s = t;
            }
        } else {
            let n = s.find('<').unwrap_or(s.len());
            if let Some(p) = stack.last_mut() {
                p.text.push_str(&entity_text(&s[..n])?);
            } else if !s[..n].trim().is_empty() {
                return Err(BAD.into());
            }
            s = &s[n..];
        }
    }
    if !stack.is_empty() {
        return Err(BAD.into());
    }
    root.ok_or_else(|| BAD.into())
}
