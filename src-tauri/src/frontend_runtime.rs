#[tauri::command]
pub(crate) fn report_frontend_ready() {
    crate::logging::record("INFO", "frontend_ready", "local", "success", None);
}
