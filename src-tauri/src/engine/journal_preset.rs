//! Portable journal workbook presentation. Never serialize the profile, journal or arbitrary payload.
//! The Excel custom property is optional; unsupported versions and unrelated properties are ignored.
use super::{
    docx::{decode_entities, xml_iter, Tok},
    json::{self, Json},
    zip::ZipArchive,
};
const MODES: &[&str] = &[
    "template",
    "template_total",
    "pooled",
    "split",
    "filter",
    "each",
    "joined",
    "summary",
];
fn safe_text(s: &str, limit: usize) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars().count() <= limit
        && !s.chars().any(|c| c.is_control())
}
fn copy_bools(out: &mut Json, src: &Json, fields: &[&str]) {
    for k in fields {
        if let Json::Bool(b) = src.get(k) {
            out.set(k, *b);
        }
    }
}
fn clean(p: &Json) -> Json {
    let mut out = Json::obj();
    copy_bools(
        &mut out,
        p,
        &[
            "summary",
            "final_na",
            "competencies",
            "round_average",
            "attendance_result",
            "hide_semester_year",
        ],
    );
    for (k, allowed) in [
        ("sem_mode", MODES),
        ("final_round", &["0.5", "0.6", "0.7", "none"]),
        ("year_mode", &["grades", "finals"]),
    ] {
        if let Some(v) = p.get(k).as_str().filter(|v| allowed.contains(v)) {
            out.set(k, v);
        }
    }
    for (key, names) in [
        (
            "cols",
            &[
                "num",
                "avg",
                "avg_works",
                "avg_tests",
                "completion",
                "final",
                "avg_own",
                "calc",
                "custom",
                "viol_ai",
                "viol_copy",
                "violations",
                "missing",
            ][..],
        ),
        (
            "marks",
            &["violation", "ai_text", "copy_text", "no_variant"][..],
        ),
    ] {
        let mut obj = Json::obj();
        copy_bools(&mut obj, p.get(key), names);
        if !obj.as_obj().is_empty() {
            out.set(key, obj);
        }
    }
    let mut labels = Json::obj();
    for k in ["+", "+-", "н", "у"] {
        if let Some(s) = p
            .get("att_labels")
            .get(k)
            .as_str()
            .filter(|s| safe_text(s, 40))
        {
            labels.set(k, s);
        }
    }
    if !labels.as_obj().is_empty() {
        out.set("att_labels", labels);
    }
    if let Some(s) = p.get("f_semester").as_str().filter(|s| safe_text(s, 100)) {
        out.set("f_semester", s);
    }
    for (key, limit) in [("parts", 3), ("semesters", 32)] {
        if let Json::Arr(items) = p.get(key) {
            if items.len() > limit {
                continue;
            }
            let mut list = Vec::<String>::new();
            for s in items
                .iter()
                .filter_map(Json::as_str)
                .filter(|s| safe_text(s, 100))
            {
                if (key != "parts" || matches!(s, "grades" | "attendance" | "twos"))
                    && !list.iter().any(|x| x == s)
                {
                    list.push(s.into());
                }
            }
            if !list.is_empty() {
                out.set(key, list);
            }
        }
    }
    out
}
pub(super) fn write(p: &Json) -> String {
    Json::obj()
        .with("version", 1)
        .with("settings", clean(p))
        .to_string()
}
pub(super) fn read(bytes: &[u8]) -> Option<Json> {
    let zip = ZipArchive::open(bytes).ok()?;
    let name = "docProps/custom.xml";
    if zip.raw(name)?.2 > 65536 {
        return None;
    }
    let xml = String::from_utf8(zip.read_exact(name)?).ok()?;
    let (mut owner, mut text, mut matched) = (false, false, None);
    for token in xml_iter(&xml) {
        match token {
            Tok::Tag(t) => match t.name.rsplit(':').next()? {
                "property" => {
                    owner = !t.closing
                        && t.attr("name").as_deref() == Some("Proverka.Journal.Presentation");
                    text = false;
                }
                "lpwstr" => {
                    text = owner && !t.closing;
                }
                _ => {}
            },
            Tok::Text(raw) if text && owner => {
                if matched.is_some() {
                    return None;
                }
                let obj = json::parse(&decode_entities(raw)).ok()?;
                if !matches!(obj.get("version"),Json::Num(v) if *v==1.)
                    || !matches!(obj.get("settings"), Json::Obj(_))
                {
                    return None;
                }
                let p = clean(obj.get("settings"));
                if p.as_obj().is_empty() {
                    return None;
                }
                matched = Some(p);
            }
            _ => {}
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::super::report::{xlsx_pages_with_preset, XPage};
    use super::*;
    fn book(raw: &str) -> Vec<u8> {
        xlsx_pages_with_preset(
            &[XPage {
                name: "Журнал".into(),
                widths: vec![10],
                frozen: 0,
                blocks: vec![],
            }],
            Some(raw),
        )
    }
    #[test]
    fn portable_workbook_property_is_optional_typed_and_scoped() {
        let p=json::parse(r#"{"format":"xlsx","group":"private","path":"private","who":{"имя":"private"},"settings":{"token":"private"},"sem_mode":"split","competencies":"yes","cols":{"num":true,"avg_tests":"no","password":"private"},"att_labels":{"н":"Н < & >","у":"У"},"parts":["grades","popups"],"semesters":["Весна"],"summary":false}"#).unwrap();
        let exported = write(&p);
        assert!(!exported.contains("private") && !exported.contains("popups"));
        let doc = book(&exported);
        let zip = ZipArchive::open(&doc).unwrap();
        assert_eq!(
            zip.names()
                .iter()
                .filter(|p| p.starts_with("xl/worksheets/"))
                .count(),
            1
        );
        assert!(zip
            .read_string("_rels/.rels")
            .unwrap()
            .contains("relationships/custom-properties"));
        let profile = read(&doc).unwrap();
        assert_eq!(profile.get("sem_mode").as_str(), Some("split"));
        assert!(
            profile.get("competencies").is_null() && profile.get("cols").get("avg_tests").is_null()
        );
        assert_eq!(profile.get("att_labels").get("н").as_str(), Some("Н < & >"));
        assert_eq!(profile.get("summary").as_bool(), Some(false));
        for v in [
            r#"{"version":2,"settings":{"summary":true}}"#,
            r#"{"version":"1","settings":{"summary":true}}"#,
            r#"{"version":1,"settings":{"summary":"1"}}"#,
            "bad",
        ] {
            assert!(read(&book(v)).is_none());
        }
    }
}
