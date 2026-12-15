//! Ядро приложения «Проверка заданий». Написано на чистом Rust без внешних
//! зависимостей, поэтому собирается и тестируется отдельно от оболочки Tauri
//! (см. tools/devserver).


pub mod api;
mod intake;
mod operations;
mod sounds;
mod agreement;
mod validation;
pub mod assign;
pub mod core;
pub mod detect;
mod evidence;
mod free_rubric;
mod excel;
pub(crate) mod subject_runtime;
mod subject;
mod access;
mod hub;
mod curriculum;
mod ctt;
#[cfg(windows)]
mod subject_windows;
pub mod docx;
pub mod docview;
pub mod extras;
pub mod grader;
mod privacy;
mod recovery;
pub mod history;
pub mod imgfit;
pub mod lessons;
pub mod meta;
pub mod crypto;
pub mod calc;
pub mod vault;
pub mod perf;
pub mod http;
pub mod journal;
pub mod json;
pub mod links;
pub mod llamacpp;
pub mod localsrv;
pub mod anon;
pub mod taskphoto;
pub mod notify;
pub mod transfer;
pub mod updater;
pub mod llm;
pub mod mcp;
pub mod moodle;
pub mod moodle_ws;
pub mod office;
pub mod report;
mod review;
mod research;
mod pedagogy;
mod feedback;
pub mod roster;
pub mod schedule;
pub mod jimport;
pub mod variants;
pub mod settings;
pub mod text;
pub mod zip;
