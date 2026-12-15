//! Для автономных сборок Tauri получает другой набор ресурсов. Меняем
//! конфигурацию и для tauri-build (ресурсы PE), и для generate_context!
//! (WebView); исходный ui/ и пользовательские параметры CLI не трогаем.
#[allow(dead_code)]
#[path = "src/engine/json.rs"]
mod json;

use json::Json;
use std::{env, path::PathBuf, process::Command};

fn edition_assets(edition: &str) {
    println!("cargo:rerun-if-changed=../ui");
    println!("cargo:rerun-if-changed=../tools/prepare_edition_ui.js");
    println!("cargo:rerun-if-changed=icons/{edition}");
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    // FrontendDist десериализует URL раньше, чем каталог. Абсолютный
    // путь с буквой диска был бы принят за URL и EXE остался бы без WebView.
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let target = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let relative = target.strip_prefix(&manifest).map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("target").join("edition-ui"))
        .join(edition);
    let out = manifest.join(&relative);
    let status = Command::new("node")
        .current_dir("..")
        .arg("tools/prepare_edition_ui.js")
        .arg(edition)
        .arg(&out)
        .status()
        .expect("Для сборки отдельного модуля нужен Node.js");
    assert!(status.success() && out.join("index.html").is_file(), "Ошибка сборки интерфейса {edition}");
    let mut config = env::var("TAURI_CONFIG")
        .map(|s| json::parse(&s).expect("Некорректный TAURI_CONFIG"))
        .unwrap_or_else(|_| Json::obj());
    for (section, key, value) in [
        ("build", "frontendDist", Json::from(relative.to_str().expect("Путь к WebView не в UTF-8"))),
        ("bundle", "icon", Json::from(vec![format!("icons/{edition}/icon.ico"), format!("icons/{edition}/icon.png")])),
    ] {
        let mut data = config.get(section).clone();
        if data.is_null() { data = Json::obj(); }
        data.set(key, value);
        config.set(section, data);
    }
    let overlay = config.to_string();
    env::set_var("TAURI_CONFIG", &overlay);
    println!("cargo:rustc-env=TAURI_CONFIG={overlay}");
}

fn main() {
    match (cfg!(feature = "journal-only"), cfg!(feature = "checking-only")) {
        (true, true) => panic!("Выберите только один модуль. Для полной сборки не указывайте ни один."),
        (true, false) => edition_assets("journal"),
        (false, true) => edition_assets("checking"),
        _ => {}
    }
    // номер и дата сборки: tools/build.ps1 пишет их в build_info.txt перед сборкой
    println!("cargo:rerun-if-changed=build_info.txt");
    if let Ok(s) = std::fs::read_to_string("build_info.txt") {
        let info = s.trim_start_matches('\u{feff}').trim().replace(['\r', '\n'], " ");
        if !info.is_empty() {
            println!("cargo:rustc-env=PROVERKA_BUILD={}", info);
        }
    }
    tauri_build::build()
}
