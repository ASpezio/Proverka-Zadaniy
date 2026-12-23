//! Local-only opt-in for skipping the send preview. Never an action or microphone grant.
//! Only scope and history fingerprints are saved, not the prompt, selected names or keys.
use super::super::crypto;
use super::{core, json, vault, Core, Json, Plan};
use std::fs;

fn path(core: &Core) -> std::path::PathBuf {
    core.data_dir.join(core::CHAT_SEND_CONSENT_FILE)
}
fn read(core: &Core) -> Option<Json> {
    let path = path(core);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 8192 {
        return None;
    }
    // A copy of the profile folder on another Windows account/machine is not a grant.
    let bytes = crypto::unprotect_key(&fs::read(path).ok()?)?;
    let grant = json::parse(std::str::from_utf8(&bytes).ok()?).ok()?;
    (grant.get("version").as_f64() == Some(1.)).then_some(grant)
}
pub(super) fn allowed(core: &Core, plan: &Plan) -> bool {
    let Some(grant) = read(core) else {
        return false;
    };
    if grant.get("scope").as_str() != Some(plan.consent_scope.as_str()) {
        return false;
    }
    let reviewed = grant.get("history").str_list();
    plan.foreign_history.iter().all(|id| reviewed.contains(id))
}
pub(super) fn remember(core: &Core, plan: &Plan) -> Result<(), String> {
    let grant = Json::obj()
        .with("version", 1)
        .with("scope", &plan.consent_scope)
        .with("history", plan.foreign_history.clone());
    let blob = crypto::protect_key(grant.to_string().as_bytes())
        .ok_or("Windows не удалось сохранить разрешение для вашей учётной записи")?;
    vault::write_import_file(&path(core), &blob, false)
        .map_err(|e| format!("Не удалось сохранить выбор: {e}"))
}
pub(super) fn forget(core: &Core) -> Result<(), String> {
    core.forget_chat_send_consent()
}
