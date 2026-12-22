//! Read-only legacy Office imports. Actual OLE binaries are parsed locally;
//! no Office application, macros, scripts, or external resources are launched.
mod cfb;
mod doc;
mod ppt;
mod xls;

use super::{docview, docx::{self, Extracted}, json::Json};

pub(super) fn is_legacy(path: &str) -> bool {
    matches!(super::core::ext_of(path).as_str(), "doc" | "xls" | "ppt")
}

pub(super) fn work_has_legacy(w: &super::core::Work) -> bool {
    std::iter::once(&w.path).chain(w.sources.iter()).any(|p| is_legacy(p))
}

/// Identify an OLE Office file with no reliable extension (e.g. a downloaded
/// attachment). These checks use only the root storage, never embedded objects.
pub(super) fn detect_cfb(bytes: &[u8]) -> Result<&'static str, String> {
    let c = cfb::Cfb::open(bytes)?;
    let candidates = [
        (c.has_stream("WordDocument"), "doc"),
        (c.has_stream("Workbook") || c.has_stream("Book"), "xls"),
        (c.has_stream("PowerPoint Document"), "ppt"),
    ];
    let mut found = candidates.iter().filter(|(yes, _)| *yes);
    let kind = found.next().map(|(_, kind)| *kind).ok_or("Не найден поддерживаемый документ Office в OLE")?;
    if found.next().is_some() { return Err("Неоднозначный тип документа Office".into()); }
    Ok(kind)
}

/// The same dispatch is used by grading and preview. Preserve support for
/// an RTF document or a real OOXML file saved with an old extension.
pub(super) fn extract(path: &str, bytes: &[u8]) -> Result<Extracted, String> {
    let ext = super::core::ext_of(path);
    let result = match ext.as_str() {
        "doc" if bytes.starts_with(b"{\\rtf") => Ok(docx::from_rtf(bytes)),
        "doc" if bytes.starts_with(b"PK") => Ok(docx::from_docx(bytes)),
        "xls" if bytes.starts_with(b"PK") => Ok(super::office::from_xlsx(bytes)),
        "ppt" if bytes.starts_with(b"PK") => Ok(super::office::from_pptx(bytes)),
        "doc" => doc::extract(bytes),
        "xls" => xls::extract(bytes),
        "ppt" => ppt::extract(bytes),
        _ => Err("Ожидался файл DOC, XLS или PPT".into()),
    };
    result.map_err(|e| format!("{}: {e}", ext.to_uppercase()))
}

pub(super) fn model(path: &str, bytes: &[u8]) -> Result<Json, String> {
    let ext = super::core::ext_of(path);
    let mut m = match ext.as_str() {
        "doc" if bytes.starts_with(b"{\\rtf") => {
            let ex = docx::from_rtf(bytes);
            let text = ex.visible();
            Json::obj().with("kind", "legacy-doc").with("text", &text)
                .with("paragraphs", text.lines().map(str::to_owned).collect::<Vec<_>>())
                .with("note", "Документ RTF с расширением DOC. Показан текст без исходной вёрстки.")
        }
        "doc" if bytes.starts_with(b"PK") => docview::docx_model(bytes)?,
        "xls" if bytes.starts_with(b"PK") => docview::xlsx_model(bytes)?,
        "ppt" if bytes.starts_with(b"PK") => docview::pptx_model(bytes)?,
        "doc" => doc::model(bytes)?,
        "xls" => xls::model(bytes)?,
        "ppt" => ppt::model(bytes)?,
        _ => return Err("Ожидался файл DOC, XLS или PPT".into()),
    };
    m.set("legacy", true);
    m.set("editable", false);
    Ok(m)
}
