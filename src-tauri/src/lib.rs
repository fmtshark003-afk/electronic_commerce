mod credential_store;
mod file_store;
mod local_data;
mod logging;
mod taobao_item;
mod top_signing;
mod taobao_reviews;

use serde::Serialize;
use std::path::Path;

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
fn set_workspace_directory(
    app: tauri::AppHandle,
    selected_path: String,
) -> Result<local_data::LocalDataStatus, String> {
    let result = local_data::set_workspace_directory(&app, &selected_path);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "workspace_directory_set",
        "local",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("workspace_directory_error")
        } else {
            None
        },
    );
    result
}

#[tauri::command]
fn reset_workspace_directory(app: tauri::AppHandle) -> Result<local_data::LocalDataStatus, String> {
    let result = local_data::reset_workspace_directory(&app);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "workspace_directory_reset",
        "local",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("workspace_directory_error")
        } else {
            None
        },
    );
    result
}

#[tauri::command]
fn set_platform_credential(
    platform: String,
    credential_name: String,
    mut secret: String,
) -> Result<(), String> {
    let result = credential_store::set(&platform, &credential_name, &mut secret);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "credential_store_write",
        "local",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("credential_store_error")
        } else {
            None
        },
    );
    result
}

#[tauri::command]
fn platform_credential_exists(platform: String, credential_name: String) -> Result<bool, String> {
    credential_store::exists(&platform, &credential_name)
}

#[tauri::command]
fn delete_platform_credential(platform: String, credential_name: String) -> Result<bool, String> {
    let result = credential_store::delete(&platform, &credential_name);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "credential_store_delete",
        "local",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("credential_store_error")
        } else {
            None
        },
    );
    result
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
    if status.workspace_warning.is_some() {
        return Err("当前素材目录不可用，请重新选择或恢复默认目录".to_string());
    }
    let workspace = Path::new(&status.workspace_dir);
    let saved_path = file_store::atomic_write(workspace, &relative_path, content.as_bytes())?;
    logging::record("INFO", "workspace_text_write", "local", "success", None);

    Ok(saved_path.to_string_lossy().into_owned())
}

#[tauri::command]
fn validate_taobao_item_input(input: String) -> Result<taobao_item::TaobaoItem, String> {
    taobao_item::parse(&input)
}


#[tauri::command]
async fn fetch_taobao_reviews(
    item_input: String,
) -> Result<Vec<taobao_reviews::ReviewRecord>, String> {
    let result = taobao_reviews::fetch_reviews(&item_input).await;
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "taobao_review_query",
        "taobao",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("taobao_review_query_error")
        } else {
            None
        },
    );
    result
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let status = local_data::initialize(app.handle())
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            let logs_dir = Path::new(&status.app_data_dir).join("logs");
            logging::initialize(&logs_dir)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            logging::record("INFO", "application_started", "local", "success", None);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_status,
            get_local_data_status,
            set_workspace_directory,
            reset_workspace_directory,
            set_platform_credential,
            platform_credential_exists,
            delete_platform_credential,
            write_workspace_text,
            validate_taobao_item_input,
            fetch_taobao_reviews
        ])
        .run(tauri::generate_context!())
        .expect("failed to run the desktop application");
}
