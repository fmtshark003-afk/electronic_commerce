mod credential_store;
mod cross_process_lock;
mod file_store;
mod local_data;
mod logging;
mod review_store;
mod taobao_item;
mod taobao_media;
mod taobao_reviews;
mod top_signing;

use serde::Serialize;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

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
#[tauri::command]
fn wdio_seed_collection_tasks(app: tauri::AppHandle) -> Result<usize, String> {
    let status = local_data::initialize(&app)?;
    let database_path = Path::new(&status.app_data_dir).join("database/workbench.sqlite");
    let mut connection = rusqlite::Connection::open(database_path)
        .map_err(|_| "无法打开 WDIO 测试数据库".to_string())?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(|_| "无法启用 WDIO 测试数据库外键约束".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|_| "无法开始 WDIO 测试数据事务".to_string())?;
    let existing: i64 = transaction
        .query_row("SELECT COUNT(*) FROM taobao_review_queries", [], |row| {
            row.get(0)
        })
        .map_err(|_| "无法检查 WDIO 测试数据是否为空".to_string())?;
    if existing != 0 {
        return Err("WDIO 测试数据库不是空数据库，拒绝重复写入测试数据".to_string());
    }

    let fixtures = [
        ("990000000001", 2_i64, 2_i64),
        ("990000000002", 1_i64, 1_i64),
    ];
    for (external_id, returned_count, inserted_count) in fixtures {
        transaction
            .execute(
                "INSERT INTO source_items (platform, external_id, source_url, title, raw_metadata_json)
                 VALUES ('taobao', ?1, ?2, ?3, '{}')",
                rusqlite::params![
                    external_id,
                    format!("https://item.taobao.com/item.htm?id={external_id}"),
                    format!("WDIO synthetic fixture {external_id}")
                ],
            )
            .map_err(|_| "无法写入 WDIO 测试商品".to_string())?;
        let source_item_id = transaction.last_insert_rowid();
        transaction
            .execute(
                "INSERT INTO taobao_review_queries (source_item_id, status, returned_count, inserted_count)
                 VALUES (?1, 'success', ?2, ?3)",
                rusqlite::params![source_item_id, returned_count, inserted_count],
            )
            .map_err(|_| "无法写入 WDIO 测试评价任务".to_string())?;
    }

    transaction
        .commit()
        .map_err(|_| "无法提交 WDIO 测试数据事务".to_string())?;
    Ok(fixtures.len())
}

#[cfg(feature = "wdio")]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WdioDatabaseIntegrity {
    integrity_check: String,
    foreign_key_violations: usize,
    schema_version: i64,
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_database_integrity_check(app: tauri::AppHandle) -> Result<WdioDatabaseIntegrity, String> {
    let status = local_data::initialize(&app)?;
    let database_path = Path::new(&status.app_data_dir).join("database/workbench.sqlite");
    let connection = rusqlite::Connection::open(database_path)
        .map_err(|_| "无法打开 WDIO 数据库完整性检查连接".to_string())?;
    let integrity_check = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
        .map_err(|_| "无法执行 WDIO 数据库完整性检查".to_string())?;
    let mut statement = connection
        .prepare("PRAGMA foreign_key_check")
        .map_err(|_| "无法执行 WDIO 外键完整性检查".to_string())?;
    let foreign_key_violations = statement
        .query_map([], |_| Ok(()))
        .map_err(|_| "无法读取 WDIO 外键完整性结果".to_string())?
        .collect::<rusqlite::Result<Vec<()>>>()
        .map_err(|_| "WDIO 外键完整性检查结果读取失败".to_string())?
        .len();

    Ok(WdioDatabaseIntegrity {
        integrity_check,
        foreign_key_violations,
        schema_version: status.schema_version,
    })
}

#[cfg(feature = "wdio")]
#[derive(Default)]
struct WdioLockState {
    top_query: std::sync::Mutex<Option<taobao_reviews::TopQueryPermit>>,
    media_mutation: std::sync::Mutex<Option<taobao_media::MediaMutationPermit>>,
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_hold_top_query_lock(
    app: tauri::AppHandle,
    state: tauri::State<'_, WdioLockState>,
) -> Result<(), String> {
    let mut slot = state
        .top_query
        .lock()
        .map_err(|_| "WDIO TOP 锁状态不可用".to_string())?;
    if slot.is_some() {
        return Err("WDIO TOP 测试锁已经持有".to_string());
    }
    let local = local_data::initialize(&app)?;
    *slot = Some(taobao_reviews::TopQueryPermit::acquire(Path::new(
        &local.app_data_dir,
    ))?);
    Ok(())
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_release_top_query_lock(state: tauri::State<'_, WdioLockState>) -> Result<(), String> {
    let mut slot = state
        .top_query
        .lock()
        .map_err(|_| "WDIO TOP 锁状态不可用".to_string())?;
    if slot.take().is_none() {
        return Err("WDIO TOP 测试锁当前未持有".to_string());
    }
    Ok(())
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_hold_media_mutation_lock(
    app: tauri::AppHandle,
    state: tauri::State<'_, WdioLockState>,
) -> Result<(), String> {
    let mut slot = state
        .media_mutation
        .lock()
        .map_err(|_| "WDIO 媒体锁状态不可用".to_string())?;
    if slot.is_some() {
        return Err("WDIO 媒体测试锁已经持有".to_string());
    }
    let local = local_data::initialize(&app)?;
    *slot = Some(taobao_media::MediaMutationPermit::acquire(Path::new(
        &local.app_data_dir,
    ))?);
    Ok(())
}

#[cfg(feature = "wdio")]
#[tauri::command]
fn wdio_release_media_mutation_lock(state: tauri::State<'_, WdioLockState>) -> Result<(), String> {
    let mut slot = state
        .media_mutation
        .lock()
        .map_err(|_| "WDIO 媒体锁状态不可用".to_string())?;
    if slot.take().is_none() {
        return Err("WDIO 媒体测试锁当前未持有".to_string());
    }
    Ok(())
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());

    #[cfg(feature = "wdio")]
    let builder = builder
        .plugin(tauri_plugin_wdio::init())
        .plugin(tauri_plugin_wdio_webdriver::init());

    #[cfg(feature = "wdio")]
    let builder = builder.manage(WdioLockState::default());

    let builder = builder.setup(|app| {
        startup_diagnostic("setup_started", None);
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
    });

    #[cfg(feature = "wdio")]
    let builder = builder.invoke_handler(tauri::generate_handler![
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
        wdio_test_runtime_info,
        wdio_seed_collection_tasks,
        wdio_database_integrity_check,
        wdio_hold_top_query_lock,
        wdio_release_top_query_lock,
        wdio_hold_media_mutation_lock,
        wdio_release_media_mutation_lock
    ]);

    #[cfg(not(feature = "wdio"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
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
