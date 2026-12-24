//! Сравнение лексем исходного JSON с результатом штатного парсера. Сам парсер
//! хранит f64 и сворачивает повторные имена: одной проверки Json == Json мало.
use super::Json;
fn token<'a>(s: &mut &'a str) -> Option<&'a str> {
    let rest = s.trim_start_matches([' ', '\t', '\n', '\r']);
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    let n = match first {
        b'"' => {
            let mut end = 1usize;
            while end < bytes.len() {
                match bytes[end] {
                    b'\\' => end = (end + 2).min(bytes.len()),
                    b'"' => {
                        end += 1;
                        break;
                    }
                    _ => end += 1,
                }
            }
            end
        }
        b'{' | b'}' | b':' | b',' | b'[' | b']' => 1,
        _ => bytes
            .iter()
            .position(|b| matches!(*b, b' ' | b'\t' | b'\n' | b'\r' | b']' | b'}' | b','))
            .unwrap_or(bytes.len()),
    };
    let (a, b) = rest.split_at(n);
    *s = b;
    Some(a)
}
// По значащим десятичным цифрам, а не по приближению f64.
fn decimal(s: &str) -> Option<(bool, String, i64)> {
    let negative = s.starts_with('-');
    let body = s.trim_start_matches('-');
    let (mant, exp) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i64>().ok()?),
        None => (body, 0),
    };
    let shift = mant.split_once('.').map_or(0, |(_, v)| v.len());
    let digits = mant.replace('.', "");
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let d = digits.trim_start_matches('0');
    if d.is_empty() {
        return Some((negative, String::new(), 0));
    }
    let trim = d.trim_end_matches('0');
    Some((
        negative,
        trim.into(),
        exp.checked_sub(i64::try_from(shift).ok()?)?
            .checked_add(i64::try_from(d.len() - trim.len()).ok()?)?,
    ))
}
pub(super) fn exact(raw: &str, parsed: &Json) -> bool {
    let normalized = parsed.to_string();
    let mut a = raw;
    let mut b = normalized.as_str();
    loop {
        match (token(&mut a), token(&mut b)) {
            (None, None) => return true,
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) if x.starts_with('"') && y.starts_with('"') => {
                if super::super::json::parse(x).ok() != super::super::json::parse(y).ok() {
                    return false;
                }
            }
            (Some(x), Some(y))
                if x.starts_with(|c: char| c == '-' || c.is_ascii_digit())
                    && y.starts_with(|c: char| c == '-' || c.is_ascii_digit()) =>
            {
                if decimal(x).is_none_or(|n| Some(n) != decimal(y)) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_ids_duplicates_and_decimal_equivalence() {
        for (x, safe) in [
            (r#"{"a":1.2300000e+3,"b":"\u0041"}"#, true),
            (r#"{"a":9007199254740993}"#, false),
            (r#"{"a":1,"a":2}"#, false),
            (r#"{"a":0.100000000000000000001}"#, false),
            ("1e-500", false),
        ] {
            assert_eq!(
                exact(x, &super::super::super::json::parse(x).unwrap()),
                safe
            );
        }
    }
}
