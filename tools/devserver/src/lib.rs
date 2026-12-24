//! Test-only adapter for the passive document parsers. No HTTP, storage or runtime.
#![cfg(feature = "parser-fuzz")]

#[allow(dead_code)]
#[path = "../../../src-tauri/src/engine/mod.rs"]
mod engine;
fn journal_storage_fault(_: &std::path::Path, _: &str) {}

fn journal_storage_full_fixture(_: &std::path::Path) -> bool {
    false
}
const NATIVE_DESKTOP_HOST: bool = false;

/// Select one known format and exercise its in-memory preview and text extraction.
/// The target cannot choose file paths or call raster import/execution APIs.
pub fn parser_fuzz_probe(input: &[u8]) {
    const FORMATS: [&str; 4] = [
        "example.csv",
        "example.rtf",
        "example.drawio",
        "example.ipynb",
    ];
    if let Some((selector, bytes)) = input.split_first() {
        if bytes.len() > 4096 {
            return;
        }
        let format = FORMATS[usize::from(*selector) % FORMATS.len()];
        // The coverage-guided runner sees crashes/timeouts, not ordinary parse errors.
        let _ = std::hint::black_box(engine::docview::model(format, bytes));
        let _ = std::hint::black_box(engine::docx::extract(format, bytes));
    }
}
