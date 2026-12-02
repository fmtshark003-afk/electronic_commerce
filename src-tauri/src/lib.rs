mod credential_store;
mod file_store;
mod local_data;

use serde::Serialize;
use std::path::Path;
use tauri::Manager;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppStatus {
    app_name: &'static str,
    version: &'static str,
    runtime: &'static str,
}

#[tauri::command]
fn get_app_status() -> AppStatus {
    AppStatus {
        app_name: "电商工作台",
        version: env!("CARGO_PKG_VERSION"),
        runtime: "tauri",
    }
}

#[tauri::command]
fn get_local_data_status(app: tauri::AppHandle) -> Result<local_data::LocalDataStatus, String> {
    local_data::initialize(&app)
}

#[tauri::command]
fn set_platform_credential(
    platform: String,
    credential_name: String,
    secret: String,
) -> Result<(), String> {
    credential_store::set(&platform, &credential_name, &secret)
}

#[tauri::command]
fn platform_credential_exists(
    platform: String,
    credential_name: String,
) -> Result<bool, String> {
    credential_store::exists(&platform, &credential_name)
}

#[tauri::command]
fn delete_platform_credential(
    platform: String,
    credential_name: String,
) -> Result<bool, String> {
    credential_store::delete(&platform, &credential_name)
}

#[tauri::command]
fn write_workspace_text(
    app: tauri::AppHandle,
    relative_path: String,
    content: String,
) -> Result<String, String> {
    const MAX_TEXT_BYTES: usize = 1024 * 1024;

    if content.len() > MAX_TEXT_BYTES {
        return Err("文本文件超过 1 MiB 限制".to_string());
    }

    let extension = Path::new(&relative_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "仅允许写入 txt、md、json 或 csv 文件".to_string())?;

    if !matches!(extension.as_str(), "txt" | "md" | "json" | "csv") {
        return Err("仅允许写入 txt、md、json 或 csv 文件".to_string());
    }

    let status = local_data::initialize(&app)?;
    let workspace = Path::new(&status.workspace_dir);
    let saved_path = file_store::atomic_write(workspace, &relative_path, content.as_bytes())?;

    Ok(saved_path.to_string_lossy().into_owned())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            local_data::initialize(app.handle()).map_err(|error| {
                std::io::Error::new(std::io::ErrorKind::Other, error)
            })?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_status,
            get_local_data_status,
            set_platform_credential,
            platform_credential_exists,
            delete_platform_credential,
            write_workspace_text
        ])
        .run(tauri::generate_context!())
        .expect("failed to run the desktop application");
}
