mod credential_store;
mod cross_process_lock;
mod file_store;
mod local_data;
mod logging;
#[cfg(feature = "ipc-test")]
mod ipc_test;
mod review_store;
mod taobao_item;
mod taobao_media;
mod taobao_reviews;
mod top_signing;

use serde::Serialize;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
#[cfg(feature = "ipc-test")]
use tauri::Manager;

fn write_startup_diagnostic_to(path: &Path, stage: &str, detail: Option<&str>) {
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let entry = serde_json::json!({ "stage": stage, "detail": detail });
    if serde_json::to_writer(&mut file, &entry).is_ok() {
        let _ = file.write_all(b"\n");
        let _ = file.flush();
    }
}

fn startup_diagnostic(stage: &str, detail: Option<&str>) {
    let Some(path) = std::env::var_os("ELECTRONIC_COMMERCE_STARTUP_DIAGNOSTICS") else {
        return;
    };
    write_startup_diagnostic_to(Path::new(&path), stage, detail);
}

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

    let initial = local_data::initialize(&app)?;
    let _workspace_permit = cross_process_lock::CrossProcessPermit::acquire(
        Path::new(&initial.app_data_dir),
        cross_process_lock::LockDomain::MediaMutation,
    )?;
    let status = local_data::initialize_for_media_operation(&app)?;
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

fn normalize_taobao_platform(item: &mut taobao_item::TaobaoItem) {
    if item.platform == "unknown" {
        item.platform = "taobao";
    }
}

fn canonical_taobao_item_url(item: &taobao_item::TaobaoItem) -> String {
    let host = if item.platform == "tmall" {
        "detail.tmall.com"
    } else {
        "item.taobao.com"
    };
    format!("https://{host}/item.htm?id={}", item.item_id)
}

#[tauri::command]
async fn fetch_taobao_reviews(
    app: tauri::AppHandle,
    item_input: String,
) -> Result<review_store::ReviewQuerySummary, String> {
    let mut item = taobao_item::parse(&item_input)?;
    normalize_taobao_platform(&mut item);
    let source_url = canonical_taobao_item_url(&item);
    let local = local_data::initialize(&app)?;
    // Keep the permit until the query result has been persisted (or its failure
    // history recorded), so deletion cannot race the network/SQLite boundary.
    let query_permit = taobao_reviews::TopQueryPermit::acquire(Path::new(&local.app_data_dir))?;
    let result = taobao_reviews::fetch_reviews_with_permit(&item_input, &query_permit).await;

    match result {
        Ok(reviews) => {
            let saved = review_store::save_success(
                Path::new(&local.app_data_dir),
                &item,
                &source_url,
                &reviews,
            )?;
            logging::record("INFO", "taobao_review_query", "taobao", "success", None);
            Ok(saved)
        }
        Err(error) => {
            let _ = review_store::record_failure(
                Path::new(&local.app_data_dir),
                &item,
                &source_url,
                &error,
            );
            logging::record(
                "WARN",
                "taobao_review_query",
                "taobao",
                "failed",
                Some("taobao_review_query_error"),
            );
            Err(error)
        }
    }
}

#[tauri::command]
fn list_taobao_media_assets(
    app: tauri::AppHandle,
) -> Result<Vec<review_store::ArchivedMediaAsset>, String> {
    let initial = local_data::initialize(&app)?;
    let media_permit =
        taobao_media::MediaMutationPermit::acquire(Path::new(&initial.app_data_dir))?;
    let local = local_data::initialize_for_media_operation(&app)?;
    taobao_media::reconcile_archived_media(
        Path::new(&local.app_data_dir),
        Path::new(&local.workspace_dir),
        None,
        None,
        &media_permit,
    )?;
    review_store::list_archived_assets(Path::new(&local.app_data_dir), 500)
}

#[tauri::command]
fn list_collection_tasks(
    app: tauri::AppHandle,
    status_filter: Option<String>,
    platform_filter: Option<String>,
    search: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<review_store::CollectionTaskPage, String> {
    let local = local_data::initialize(&app)?;
    // Task listing is read-only and remains available during a live download.
    // Recover stale rows opportunistically only when the exclusive media permit
    // is available; otherwise preserve the current running state for this read.
    let recovery_permit =
        taobao_media::MediaMutationPermit::try_acquire(Path::new(&local.app_data_dir))?;
    if recovery_permit.is_some() {
        review_store::recover_stale_media_downloads(Path::new(&local.app_data_dir))?;
    }
    review_store::list_collection_tasks(
        Path::new(&local.app_data_dir),
        status_filter.as_deref().unwrap_or("all"),
        platform_filter.as_deref(),
        search.as_deref(),
        limit.unwrap_or(50),
        offset.unwrap_or(0),
    )
}

#[tauri::command]
fn get_taobao_review_snapshot(
    app: tauri::AppHandle,
    item_input: String,
) -> Result<review_store::ReviewSnapshot, String> {
    let mut item = taobao_item::parse(&item_input)?;
    normalize_taobao_platform(&mut item);
    let initial = local_data::initialize(&app)?;
    let media_permit =
        taobao_media::MediaMutationPermit::acquire(Path::new(&initial.app_data_dir))?;
    let local = local_data::initialize_for_media_operation(&app)?;
    taobao_media::reconcile_archived_media(
        Path::new(&local.app_data_dir),
        Path::new(&local.workspace_dir),
        Some(&item.item_id),
        Some(item.platform),
        &media_permit,
    )?;
    review_store::snapshot(Path::new(&local.app_data_dir), &item)
}

#[tauri::command]
fn delete_taobao_review_history(
    app: tauri::AppHandle,
    item_input: String,
) -> Result<review_store::ReviewHistoryDeletionSummary, String> {
    let mut item = taobao_item::parse(&item_input)?;
    normalize_taobao_platform(&mut item);
    let local = local_data::initialize(&app)?;
    let result = taobao_media::delete_review_history(Path::new(&local.app_data_dir), &item);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "taobao_review_history_delete",
        "taobao",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("taobao_review_history_delete_error")
        } else {
            None
        },
    );
    result
}

#[tauri::command]
async fn download_taobao_review_media(
    app: tauri::AppHandle,
    media_id: i64,
) -> Result<taobao_media::MediaDownloadResult, String> {
    if media_id <= 0 {
        return Err("媒体记录编号无效".to_string());
    }
    let initial = local_data::initialize(&app)?;
    let media_permit =
        taobao_media::MediaMutationPermit::acquire(Path::new(&initial.app_data_dir))?;
    let local = local_data::initialize_for_media_operation(&app)?;
    let result = taobao_media::download_review_media(
        Path::new(&local.app_data_dir),
        Path::new(&local.workspace_dir),
        media_id,
        &media_permit,
    )
    .await;
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "taobao_review_media_download",
        "taobao",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("taobao_review_media_error")
        } else {
            None
        },
    );
    result
}

#[tauri::command]
fn confirm_taobao_review_media_rights(app: tauri::AppHandle, media_id: i64) -> Result<(), String> {
    if media_id <= 0 {
        return Err("媒体记录编号无效".to_string());
    }
    let local = local_data::initialize(&app)?;
    let result =
        taobao_media::confirm_review_media_rights(Path::new(&local.app_data_dir), media_id);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "taobao_review_media_rights_confirmation",
        "taobao",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("taobao_media_rights_confirmation_error")
        } else {
            None
        },
    );
    result
}

#[tauri::command]
fn confirm_taobao_archived_asset_rights(
    app: tauri::AppHandle,
    asset_id: i64,
) -> Result<(), String> {
    if asset_id <= 0 {
        return Err("素材记录编号无效".to_string());
    }
    let local = local_data::initialize(&app)?;
    let result =
        taobao_media::confirm_archived_asset_rights(Path::new(&local.app_data_dir), asset_id);
    logging::record(
        if result.is_ok() { "INFO" } else { "WARN" },
        "taobao_archived_asset_rights_confirmation",
        "taobao",
        if result.is_ok() { "success" } else { "failed" },
        if result.is_err() {
            Some("taobao_asset_rights_confirmation_error")
        } else {
            None
        },
    );
    result
}

fn setup_application<R: tauri::Runtime>(
    app: &mut tauri::App<R>,
) -> Result<(), Box<dyn std::error::Error>> {
    startup_diagnostic("setup_started", None);

    #[cfg(feature = "ipc-test")]
    if std::env::var("ECW_IPC_TEST_ROLE").as_deref() == Ok("controller") {
        // This bundle identifier is reserved exclusively for disposable IPC
        // test data. The normal desktop application uses a different identity.
        let test_data_dir = app.path().app_data_dir()?;
        if test_data_dir.exists() {
            std::fs::remove_dir_all(&test_data_dir)?;
        }
    }

    let status = local_data::initialize(app.handle()).map_err(|error| {
        startup_diagnostic("local_data_initialization_failed", Some(&error));
        std::io::Error::other(error)
    })?;
    startup_diagnostic("local_data_initialized", Some(&status.app_data_dir));
    let logs_dir = Path::new(&status.app_data_dir).join("logs");
    logging::initialize(&logs_dir).map_err(|error| {
        startup_diagnostic("logging_initialization_failed", Some(&error));
        std::io::Error::other(error)
    })?;
    logging::record("INFO", "application_started", "local", "success", None);
    startup_diagnostic("application_started", Some(&status.app_data_dir));
    Ok(())
}

#[cfg(not(feature = "ipc-test"))]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(setup_application)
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
            fetch_taobao_reviews,
            list_taobao_media_assets,
            get_taobao_review_snapshot,
            list_collection_tasks,
            delete_taobao_review_history,
            confirm_taobao_review_media_rights,
            confirm_taobao_archived_asset_rights,
            download_taobao_review_media
        ])
        .run(tauri::generate_context!())
        .expect("failed to run the desktop application");
}

#[cfg(feature = "ipc-test")]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(setup_application)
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
            fetch_taobao_reviews,
            list_taobao_media_assets,
            get_taobao_review_snapshot,
            list_collection_tasks,
            delete_taobao_review_history,
            confirm_taobao_review_media_rights,
            confirm_taobao_archived_asset_rights,
            download_taobao_review_media,
            ipc_test::ipc_test_bootstrap,
            ipc_test::ipc_test_prepare,
            ipc_test::ipc_test_get_fixture,
            ipc_test::ipc_test_signal,
            ipc_test::ipc_test_wait_for_marker,
            ipc_test::ipc_test_hold_lock,
            ipc_test::ipc_test_release_lock,
            ipc_test::ipc_test_checkpoint,
            ipc_test::ipc_test_finish
        ])
        .run(tauri::generate_context!("tauri.ipc-test.conf.json"))
        .expect("failed to run the Tauri IPC integration test application");
}

#[cfg(test)]
mod startup_diagnostic_tests {
    use super::write_startup_diagnostic_to;
    use std::fs;
    use std::path::Path;
    use tempfile::tempdir;

    #[test]
    fn startup_diagnostics_record_each_stage_without_blocking_runtime() {
        let directory = tempdir().expect("temporary diagnostics directory");
        let path = directory.path().join("startup.jsonl");
        write_startup_diagnostic_to(&path, "setup_started", None);
        write_startup_diagnostic_to(
            &path,
            "local_data_initialization_failed",
            Some("无法创建应用数据目录"),
        );

        let contents = fs::read_to_string(&path).expect("read startup diagnostics");
        let records = contents
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("valid JSON line"))
            .collect::<Vec<_>>();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["stage"], "setup_started");
        assert_eq!(records[1]["stage"], "local_data_initialization_failed");
        assert_eq!(records[1]["detail"], "无法创建应用数据目录");
    }

    #[test]
    fn unavailable_diagnostics_path_does_not_panic() {
        write_startup_diagnostic_to(Path::new(""), "setup_started", None);
    }
}
