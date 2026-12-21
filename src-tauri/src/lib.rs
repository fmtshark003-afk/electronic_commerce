mod adapter_sessions;
mod credential_store;
mod cross_process_lock;
mod file_store;
mod local_data;
mod logging;
mod review_store;
mod sidecar;
mod taobao_item;
mod taobao_media;
mod taobao_reviews;
mod top_signing;

use serde::Serialize;
#[cfg(feature = "wdio")]
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
#[cfg(feature = "wdio")]
use std::sync::Mutex;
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
fn report_frontend_ready() {
    // Record to both the operational log and the startup diagnostic stream so
    // installed-package smoke tests can distinguish a live Rust process from
    // a WebView that actually loaded and mounted the packaged Vue application.
    logging::record("INFO", "frontend_ready", "local", "success", None);
    startup_diagnostic("frontend_ready", None);
}

#[tauri::command]
fn get_local_data_status(app: tauri::AppHandle) -> Result<local_data::LocalDataStatus, String> {
    local_data::initialize(&app)
}

#[tauri::command]
fn get_douyin_runtime_status(app: tauri::AppHandle) -> sidecar::RuntimeStatus {
    match app.path().resource_dir() {
        Ok(resource_dir) => sidecar::runtime_status(&resource_dir),
        Err(_) => sidecar::RuntimeStatus::unavailable("无法定位应用资源目录。"),
    }
}

#[tauri::command]
fn start_douyin_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, sidecar::SidecarSupervisor>,
    account_alias: String,
) -> Result<sidecar::SidecarTaskSnapshot, String> {
    let local = local_data::initialize(&app)?;
    let resource_dir = app
        .path()
        .resource_dir()
        .map_err(|_| "无法定位应用资源目录。".to_string())?;
    state.start_douyin_login(
        &resource_dir,
        Path::new(&local.app_data_dir),
        &account_alias,
    )
}

#[tauri::command]
fn check_douyin_login(
    app: tauri::AppHandle,
    state: tauri::State<'_, sidecar::SidecarSupervisor>,
    account_alias: String,
) -> Result<sidecar::SidecarTaskSnapshot, String> {
    let local = local_data::initialize(&app)?;
    let resource_dir = app
        .path()
        .resource_dir()
        .map_err(|_| "无法定位应用资源目录。".to_string())?;
    state.start_douyin_check(
        &resource_dir,
        Path::new(&local.app_data_dir),
        &account_alias,
    )
}

#[tauri::command]
fn get_douyin_sidecar_task_status(
    state: tauri::State<'_, sidecar::SidecarSupervisor>,
) -> Option<sidecar::SidecarTaskSnapshot> {
    state.snapshot()
}

#[tauri::command]
fn cancel_douyin_sidecar_task(
    state: tauri::State<'_, sidecar::SidecarSupervisor>,
    task_id: String,
) -> Result<sidecar::SidecarTaskSnapshot, String> {
    state.cancel(&task_id)
}

#[cfg(feature = "wdio")]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WdioRuntimeInfo {
    pid: u32,
    app_data_dir: String,
    schema_version: i64,
    webdriver_port: Option<String>,
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_test_runtime_info(app: tauri::AppHandle) -> Result<WdioRuntimeInfo, String> {
    let status = local_data::initialize(&app)?;
    Ok(WdioRuntimeInfo {
        pid: std::process::id(),
        app_data_dir: status.app_data_dir,
        schema_version: status.schema_version,
        webdriver_port: std::env::var("TAURI_WEBDRIVER_PORT").ok(),
    })
}

#[cfg(feature = "wdio")]
#[derive(Default)]
struct WdioTestState {
    held_permits: Mutex<HashMap<String, WdioHeldPermit>>,
}

#[cfg(feature = "wdio")]
enum WdioHeldPermit {
    TopQuery {
        _permit: taobao_reviews::TopQueryPermit,
    },
    MediaMutation {
        _permit: taobao_media::MediaMutationPermit,
    },
}

#[cfg(feature = "wdio")]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WdioTestFixture {
    item_id: String,
    item_input: String,
    media_id: i64,
    initial_workspace_dir: String,
}

#[cfg(feature = "wdio")]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WdioDatabaseReport {
    integrity_check: String,
    foreign_key_violations: i64,
    review_count: i64,
    query_count: i64,
    media_count: i64,
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_test_seed_fixtures(app: tauri::AppHandle) -> Result<WdioTestFixture, String> {
    let status = local_data::initialize(&app)?;
    let app_data_dir = Path::new(&status.app_data_dir);
    let _query_permit = taobao_reviews::TopQueryPermit::acquire(app_data_dir)?;
    let _media_permit = taobao_media::MediaMutationPermit::acquire(app_data_dir)?;

    let item_id = "987654321".to_string();
    let item_input = format!("https://item.taobao.com/item.htm?id={item_id}");
    let item = taobao_item::TaobaoItem {
        item_id: item_id.clone(),
        platform: "taobao",
    };
    let review = taobao_reviews::ReviewRecord {
        item_id: Some(item_id.clone()),
        sku_text: Some("G7.2-B synthetic fixture".to_string()),
        review_word_content: Some("synthetic concurrent IPC fixture".to_string()),
        user_nick: None,
        head_pic_url: None,
        review_date: Some("2026-12-06".to_string()),
        review_pic_path_list: Some(vec!["https://img.alicdn.com/fixture.jpg".to_string()]),
        append: None,
        video_list: None,
    };

    review_store::save_success(app_data_dir, &item, &item_input, &[review])?;
    let snapshot = review_store::snapshot(app_data_dir, &item)?;
    let media_id = snapshot
        .media
        .first()
        .map(|media| media.id)
        .ok_or_else(|| "WDIO fixture did not create a media row".to_string())?;
    review_store::confirm_media_rights(app_data_dir, media_id)?;
    let _download_source = review_store::claim_media_download(app_data_dir, media_id)?;

    Ok(WdioTestFixture {
        item_id,
        item_input,
        media_id,
        initial_workspace_dir: status.workspace_dir,
    })
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_test_acquire_permit(
    app: tauri::AppHandle,
    state: tauri::State<'_, WdioTestState>,
    domain: String,
) -> Result<(), String> {
    let status = local_data::initialize(&app)?;
    let mut held = state
        .held_permits
        .lock()
        .map_err(|_| "WDIO permit state is unavailable".to_string())?;
    if held.contains_key(&domain) {
        return Err("WDIO test process already holds this permit".to_string());
    }

    let permit = match domain.as_str() {
        "top-query" => WdioHeldPermit::TopQuery {
            _permit: taobao_reviews::TopQueryPermit::acquire(Path::new(&status.app_data_dir))?,
        },
        "media-mutation" => WdioHeldPermit::MediaMutation {
            _permit: taobao_media::MediaMutationPermit::acquire(Path::new(&status.app_data_dir))?,
        },
        _ => return Err("Unknown WDIO permit domain".to_string()),
    };
    held.insert(domain, permit);
    Ok(())
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_test_release_permit(
    state: tauri::State<'_, WdioTestState>,
    domain: String,
) -> Result<(), String> {
    let mut held = state
        .held_permits
        .lock()
        .map_err(|_| "WDIO permit state is unavailable".to_string())?;
    if held.remove(&domain).is_some() {
        Ok(())
    } else {
        Err("WDIO test process does not hold this permit".to_string())
    }
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_test_database_report(app: tauri::AppHandle) -> Result<WdioDatabaseReport, String> {
    let status = local_data::initialize(&app)?;
    let database_path = Path::new(&status.app_data_dir)
        .join("database")
        .join("workbench.sqlite");
    let connection = rusqlite::Connection::open(database_path)
        .map_err(|_| "无法打开 WDIO 测试数据库".to_string())?;
    let integrity_check: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|_| "无法执行 WDIO SQLite 完整性检查".to_string())?;
    let foreign_key_violations: i64 = connection
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .map_err(|_| "无法执行 WDIO SQLite 外键检查".to_string())?;
    let review_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM taobao_reviews", [], |row| row.get(0))
        .map_err(|_| "无法统计 WDIO 评价夹具".to_string())?;
    let query_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM taobao_review_queries", [], |row| {
            row.get(0)
        })
        .map_err(|_| "无法统计 WDIO 查询历史".to_string())?;
    let media_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM taobao_review_media", [], |row| {
            row.get(0)
        })
        .map_err(|_| "无法统计 WDIO 媒体夹具".to_string())?;

    Ok(WdioDatabaseReport {
        integrity_check,
        foreign_key_violations,
        review_count,
        query_count,
        media_count,
    })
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
fn prepare_social_auto_upload_session(
    app: tauri::AppHandle,
    platform: String,
    account_alias: String,
) -> Result<adapter_sessions::AdapterSessionStatus, String> {
    let local = local_data::initialize(&app)?;
    let layout = match adapter_sessions::prepare_social_auto_upload_session(
        Path::new(&local.app_data_dir),
        &platform,
        &account_alias,
    ) {
        Ok(layout) => layout,
        Err(error) => {
            logging::record(
                "WARN",
                "adapter_session_prepare",
                "social-auto-upload",
                "failed",
                Some("adapter_session_error"),
            );
            return Err(error);
        }
    };

    let ready = layout.session_dir.is_dir()
        && layout.config_dir.join("conf.py").is_file()
        && layout.cookie_dir.is_dir()
        && layout.upstream_account_id == "default";
    if !ready {
        logging::record(
            "WARN",
            "adapter_session_prepare",
            "social-auto-upload",
            "failed",
            Some("adapter_session_incomplete"),
        );
        return Err("账号隔离会话初始化未完成".to_string());
    }

    logging::record(
        "INFO",
        "adapter_session_prepare",
        "social-auto-upload",
        "success",
        None,
    );
    Ok(adapter_sessions::AdapterSessionStatus {
        adapter: "social-auto-upload",
        platform,
        account_alias,
        ready: true,
    })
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());

    #[cfg(feature = "wdio")]
    let builder = builder
        .plugin(tauri_plugin_wdio::init())
        .plugin(tauri_plugin_wdio_webdriver::init());

    let builder = builder.manage(sidecar::SidecarSupervisor::default());

    #[cfg(feature = "wdio")]
    let builder = builder.manage(WdioTestState::default());

    let builder = builder.setup(|app| {
        startup_diagnostic("setup_started", None);
        let status = local_data::initialize(app.handle()).map_err(|error| {
            startup_diagnostic("local_data_initialization_failed", Some(&error));
            std::io::Error::other(error)
        })?;
        startup_diagnostic("local_data_initialized", Some(&status.app_data_dir));
        if let Some(window) = app.get_webview_window("main") {
            match window.url() {
                Ok(url) => startup_diagnostic("webview_url", Some(url.as_str())),
                Err(error) => startup_diagnostic("webview_url_error", Some(&error.to_string())),
            }
        } else {
            startup_diagnostic("webview_window_missing", None);
        }
        let logs_dir = Path::new(&status.app_data_dir).join("logs");
        logging::initialize(&logs_dir).map_err(|error| {
            startup_diagnostic("logging_initialization_failed", Some(&error));
            std::io::Error::other(error)
        })?;
        logging::record("INFO", "application_started", "local", "success", None);
        startup_diagnostic("application_started", Some(&status.app_data_dir));
        Ok(())
    });

    #[cfg(feature = "wdio")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        get_app_status,
        report_frontend_ready,
        get_local_data_status,
        get_douyin_runtime_status,
        start_douyin_login,
        check_douyin_login,
        get_douyin_sidecar_task_status,
        cancel_douyin_sidecar_task,
        set_workspace_directory,
        reset_workspace_directory,
        set_platform_credential,
        prepare_social_auto_upload_session,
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
        wdio_test_runtime_info,
        wdio_test_seed_fixtures,
        wdio_test_acquire_permit,
        wdio_test_release_permit,
        wdio_test_database_report
    ]);

    #[cfg(not(feature = "wdio"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        get_app_status,
        report_frontend_ready,
        get_local_data_status,
        cancel_douyin_sidecar_task,
        get_douyin_sidecar_task_status,
        check_douyin_login,
        start_douyin_login,
        get_douyin_runtime_status,
        set_workspace_directory,
        reset_workspace_directory,
        set_platform_credential,
        prepare_social_auto_upload_session,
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
    ]);

    builder
        .run(tauri::generate_context!())
        .expect("failed to run the desktop application");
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
