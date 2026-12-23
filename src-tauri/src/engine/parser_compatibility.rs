//! Known-answer tests of the teacher's preview and text extraction, not a document executor.
use super::{docview, docx};

#[test]
fn parser_compatibility_seed_documents_agree_with_their_previews() {
    type Example = (&'static str, &'static [u8], &'static str);
    let corpus: &[Example] = &[
        (
            "grade.csv",
            include_bytes!("../../../tools/fixtures/parser-compat/grade.csv"),
            "example, with comma",
        ),
        (
            "paragraph.rtf",
            include_bytes!("../../../tools/fixtures/parser-compat/paragraph.rtf"),
            "evidence",
        ),
        (
            "lesson.drawio",
            include_bytes!("../../../tools/fixtures/parser-compat/lesson.drawio"),
            "Evidence",
        ),
        (
            "notes.ipynb",
            include_bytes!("../../../tools/fixtures/parser-compat/notes.ipynb"),
            "Lesson evidence",
        ),
    ];
    for &(name, file, expected) in corpus {
        let text = docx::extract(name, file).visible();
        assert!(text.contains(expected), "{name}: {text}");
        let preview = docview::model(name, file).expect(name).to_string();
        assert!(preview.contains(expected), "{name}: preview");
    }
}

#[test]
fn parser_compatibility_partial_downloads_show_a_diagnostic_instead_of_grades() {
    for &(name, bytes) in &[
        ("unfinished.docx", &b"PK"[..]),
        ("unfinished.odp", &b"PK"[..]),
        ("unfinished.drawio", &b"<mxGraphModel><root>"[..]),
        ("unfinished.ipynb", &b"{\"nbformat\":4,"[..]),
    ] {
        let result = docx::extract(name, bytes);
        assert!(
            result.visible().is_empty(),
            "{name}: unexpected extracted content"
        );
        assert!(
            !result.notes.is_empty(),
            "{name}: read error must be visible"
        );
        assert!(
            docview::model(name, bytes).is_err(),
            "{name}: preview should report incomplete file"
        );
    }
}

#[test]
fn parser_compatibility_generated_delimited_fields() {
    let labels = [
        "ряд",
        "α",
        "«кавычки»",
        "one,two",
        "A;B",
        "a\"b",
        "two words",
        "42",
    ];
    for (extension, separator) in [("csv", ","), ("tsv", "\t")] {
        for eol in ["\n", "\r\n"] {
            for a in labels {
                for b in labels {
                    let quote = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
                    let data = format!(
                        "head{separator}value{eol}{}{separator}{}{eol}",
                        quote(a),
                        quote(b)
                    );
                    let name = format!("sample.{extension}");
                    let text = docx::extract(&name, data.as_bytes()).visible();
                    assert!(text.contains(&format!("A2: {a}")), "{name}: {text:?}");
                    assert!(text.contains(&format!("B2: {b}")), "{name}: {text:?}");
                    let preview = docview::model(&name, data.as_bytes()).unwrap();
                    let cells = preview.get("sheets").idx(0).get("cells");
                    assert_eq!(cells.get("A2").get("v").as_str(), Some(a));
                    assert_eq!(cells.get("B2").get("v").as_str(), Some(b));
                }
            }
        }
    }
}
