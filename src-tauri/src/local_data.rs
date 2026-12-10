use crate::cross_process_lock::{CrossProcessPermit, LockDomain};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};

static CLEANED_WORKSPACES: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn resolve_app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    #[cfg(feature = "wdio")]
    if let Some(path) = wdio_test_app_data_dir()? {
        return Ok(path);
    }

    app.path()
        .app_data_dir()
        .map_err(|_| "无法确定应用本地数据目录".to_string())
}

#[cfg(feature = "wdio")]
fn validate_wdio_test_app_data_dir(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    const MARKER_CONTENT: &str = "electronic-commerce-wdio-test-root-v1";

    let root = fs::canonicalize(root).map_err(|_| "无法解析 WDIO 测试运行根目录".to_string())?;
    let marker_content = fs::read_to_string(root.join(".wdio-test-root"))
        .map_err(|_| "WDIO 测试运行根目录标记不存在".to_string())?;
    if marker_content.trim() != MARKER_CONTENT {
        return Err("WDIO 测试运行根目录标记无效".to_string());
    }
    if !requested.is_absolute() {
        return Err("WDIO 测试数据目录必须是绝对路径".to_string());
    }

    let requested_parent = requested
        .parent()
        .ok_or_else(|| "WDIO 测试数据目录必须位于本次测试运行根目录之内".to_string())?;
    let canonical_parent = fs::canonicalize(requested_parent)
        .map_err(|_| "WDIO 测试数据目录的父目录不存在".to_string())?;
    if canonical_parent != root && !canonical_parent.starts_with(&root) {
        return Err("WDIO 测试数据目录必须位于本次测试运行根目录之内".to_string());
    }

    fs::create_dir_all(requested).map_err(|_| "无法创建 WDIO 隔离测试数据目录".to_string())?;
    let canonical =
        fs::canonicalize(requested).map_err(|_| "无法解析 WDIO 隔离测试数据目录".to_string())?;
    if canonical == root || !canonical.starts_with(&root) {
        return Err("WDIO 测试数据目录必须位于本次测试运行根目录之内".to_string());
    }

    Ok(canonical)
}

#[cfg(feature = "wdio")]
fn wdio_test_app_data_dir() -> Result<Option<PathBuf>, String> {
    let Some(raw_data_dir) = std::env::var_os("ELECTRONIC_COMMERCE_WDIO_APP_DATA_DIR") else {
        return Ok(None);
    };
    let raw_root = std::env::var_os("ELECTRONIC_COMMERCE_WDIO_RUN_ROOT")
        .ok_or_else(|| "WDIO 测试数据目录缺少运行根目录".to_string())?;

    validate_wdio_test_app_data_dir(&PathBuf::from(raw_root), &PathBuf::from(raw_data_dir))
        .map(Some)
}

fn cleanup_workspace_once_with<F>(workspace_dir: &Path, cleanup: F)
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    let cleaned_workspaces = CLEANED_WORKSPACES.get_or_init(|| Mutex::new(HashSet::new()));
    let Ok(mut cleaned) = cleaned_workspaces.lock() else {
        return;
    };
    if cleaned.contains(workspace_dir) {
        return;
    }
    if cleanup(workspace_dir).is_ok() {
        cleaned.insert(workspace_dir.to_path_buf());
    }
}

fn workspace_needs_temp_cleanup(workspace_dir: &Path) -> bool {
    let cleaned_workspaces = CLEANED_WORKSPACES.get_or_init(|| Mutex::new(HashSet::new()));
    let Ok(cleaned) = cleaned_workspaces.lock() else {
        return false;
    };
    !cleaned.contains(workspace_dir)
}

fn cleanup_stale_workspace_temps_once(app_data_dir: &Path, workspace_dir: &Path) {
    if !workspace_needs_temp_cleanup(workspace_dir) {
        return;
    }

    let Ok(_media_permit) = CrossProcessPermit::acquire(app_data_dir, LockDomain::MediaMutation)
    else {
        return;
    };

    cleanup_workspace_once_with(workspace_dir, |workspace| {
        crate::file_store::cleanup_stale_atomic_temps(
            workspace,
            std::time::Duration::from_secs(10 * 60),
        )
        .map(|_| ())
    });
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDataStatus {
    pub app_data_dir: String,
    pub workspace_dir: String,
    pub workspace_custom: bool,
    pub workspace_warning: Option<String>,
    pub database_ready: bool,
    pub schema_version: i64,
}

pub fn initialize(app: &AppHandle) -> Result<LocalDataStatus, String> {
    let app_data_dir = resolve_app_data_dir(app)?;
    initialize_at(&app_data_dir, true)
}

pub(crate) fn initialize_for_media_operation(app: &AppHandle) -> Result<LocalDataStatus, String> {
    let app_data_dir = resolve_app_data_dir(app)?;
    initialize_at(&app_data_dir, false)
}

pub fn set_workspace_directory(
    app: &AppHandle,
    selected_path: &str,
) -> Result<LocalDataStatus, String> {
    let app_data_dir = resolve_app_data_dir(app)?;
    set_workspace_directory_at(&app_data_dir, selected_path)
}

fn set_workspace_directory_at(
    app_data_dir: &Path,
    selected_path: &str,
) -> Result<LocalDataStatus, String> {
    let current = initialize_at(app_data_dir, true)?;
    let _media_permit =
        CrossProcessPermit::acquire(Path::new(&current.app_data_dir), LockDomain::MediaMutation)?;
    let app_data_dir =
        fs::canonicalize(&current.app_data_dir).map_err(|_| "无法解析应用数据目录".to_string())?;
    let default_workspace = fs::canonicalize(app_data_dir.join("workspace"))
        .map_err(|_| "无法解析默认素材目录".to_string())?;
    let selected = validate_workspace_directory(Path::new(selected_path))?;

    if selected != default_workspace
        && (selected.starts_with(&app_data_dir) || app_data_dir.starts_with(&selected))
    {
        return Err("自定义素材目录必须位于应用数据目录之外".to_string());
    }

    ensure_workspace_directories(&selected)?;
    // Workspace changes take MediaMutation first, then DatabaseInitialization.
    // Initialization always releases DatabaseInitialization before attempting
    // MediaMutation cleanup, so this order cannot form a lock cycle.
    let database_permit =
        CrossProcessPermit::acquire_wait(&app_data_dir, LockDomain::DatabaseInitialization)?;
    let database_path = app_data_dir.join("database/workbench.sqlite");
    let connection = Connection::open(&database_path)
        .map_err(|_| "无法打开本地数据库以保存素材目录设置".to_string())?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| "无法设置本地数据库等待策略".to_string())?;

    if selected == default_workspace {
        connection
            .execute("DELETE FROM app_settings WHERE key = 'workspace_dir'", [])
            .map_err(|_| "无法恢复默认素材目录设置".to_string())?;
    } else {
        connection
            .execute(
                "INSERT INTO app_settings(key, value)
                 VALUES ('workspace_dir', ?1)
                 ON CONFLICT(key) DO UPDATE SET
                   value = excluded.value,
                   updated_at = CURRENT_TIMESTAMP",
                [selected.to_string_lossy().into_owned()],
            )
            .map_err(|_| "无法保存素材目录设置".to_string())?;
    }

    drop(connection);
    drop(database_permit);
    initialize_at(&app_data_dir, false)
}

pub fn reset_workspace_directory(app: &AppHandle) -> Result<LocalDataStatus, String> {
    let app_data_dir = resolve_app_data_dir(app)?;
    reset_workspace_directory_at(&app_data_dir)
}

fn reset_workspace_directory_at(app_data_dir: &Path) -> Result<LocalDataStatus, String> {
    let current = initialize_at(app_data_dir, true)?;
    let _media_permit =
        CrossProcessPermit::acquire(Path::new(&current.app_data_dir), LockDomain::MediaMutation)?;
    let app_data_dir = Path::new(&current.app_data_dir);
    let database_permit =
        CrossProcessPermit::acquire_wait(app_data_dir, LockDomain::DatabaseInitialization)?;
    let database_path = app_data_dir.join("database/workbench.sqlite");
    let connection = Connection::open(&database_path)
        .map_err(|_| "无法打开本地数据库以恢复默认素材目录".to_string())?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| "无法设置本地数据库等待策略".to_string())?;
    connection
        .execute("DELETE FROM app_settings WHERE key = 'workspace_dir'", [])
        .map_err(|_| "无法恢复默认素材目录设置".to_string())?;
    drop(connection);
    drop(database_permit);
    initialize_at(app_data_dir, false)
}

fn initialize_at(
    app_data_dir: &Path,
    cleanup_stale_temps: bool,
) -> Result<LocalDataStatus, String> {
    create_private_dir(app_data_dir).map_err(|_| "无法创建应用数据目录".to_string())?;

    let database_dir = app_data_dir.join("database");
    let logs_dir = app_data_dir.join("logs");
    let plugins_dir = app_data_dir.join("plugins");
    let cache_dir = app_data_dir.join("cache");
    let default_workspace_dir = app_data_dir.join("workspace");

    for directory in [
        &database_dir,
        &logs_dir,
        &plugins_dir,
        &cache_dir,
        &default_workspace_dir,
    ] {
        create_private_dir(directory).map_err(|_| "无法初始化本地工作目录".to_string())?;
    }

    // Serialize startup and schema migrations across processes. This lock is
    // held only for local initialization and never spans network operations.
    let _database_permit =
        CrossProcessPermit::acquire_wait(app_data_dir, LockDomain::DatabaseInitialization)?;

    let database_path = database_dir.join("workbench.sqlite");
    let mut connection =
        Connection::open(&database_path).map_err(|_| "无法打开本地 SQLite 数据库".to_string())?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| "无法设置本地数据库等待策略".to_string())?;

    connection
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )
        .map_err(|_| "无法设置本地数据库安全参数".to_string())?;

    apply_migrations(&mut connection).map_err(|_| "本地数据库迁移失败".to_string())?;

    let (mut workspace_dir, mut workspace_custom, mut workspace_warning) =
        resolve_workspace_directory(&connection, &default_workspace_dir)?;
    if let Err(error) = ensure_workspace_directories(&workspace_dir) {
        if workspace_custom {
            workspace_dir = fs::canonicalize(&default_workspace_dir)
                .map_err(|_| "默认素材目录不可用".to_string())?;
            workspace_custom = false;
            workspace_warning = Some(
                "上次选择的素材目录不可写，当前暂用默认目录；请重新选择或恢复默认目录".to_string(),
            );
            ensure_workspace_directories(&workspace_dir)?;
        } else {
            return Err(error);
        }
    }

    let schema_version = connection
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| "无法读取本地数据库版本".to_string())?;

    drop(connection);
    set_private_file(&database_path).map_err(|_| "无法设置本地数据库文件权限".to_string())?;
    // Release the initialization lock before attempting the media lock. This
    // avoids lock-order inversion with workspace changes that already hold the
    // media lock while refreshing their local-data status.
    drop(_database_permit);

    // Cleanup is best-effort and only runs when the caller does not already hold
    // the media lock. Media operations re-read status without nested lock attempts.
    if cleanup_stale_temps {
        cleanup_stale_workspace_temps_once(app_data_dir, &workspace_dir);
    }

    Ok(LocalDataStatus {
        app_data_dir: app_data_dir.to_string_lossy().into_owned(),
        workspace_dir: workspace_dir.to_string_lossy().into_owned(),
        workspace_custom,
        workspace_warning,
        database_ready: true,
        schema_version,
    })
}

pub(crate) fn apply_migrations(connection: &mut Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )?;

    let mut current_version = connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get::<_, i64>(0),
    )?;

    if current_version < 1 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(include_str!("../migrations/0001_init.sql"))?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [1_i64],
        )?;
        transaction.commit()?;
        current_version = 1;
    }

    if current_version < 2 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(include_str!("../migrations/0002_app_settings.sql"))?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [2_i64],
        )?;
        transaction.commit()?;
        current_version = 2;
    }

    if current_version < 3 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(include_str!("../migrations/0003_taobao_review_history.sql"))?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [3_i64],
        )?;
        transaction.commit()?;
        current_version = 3;
    }

    if current_version < 4 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(include_str!("../migrations/0004_media_asset_integrity.sql"))?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [4_i64],
        )?;
        transaction.commit()?;
        current_version = 4;
    }

    if current_version < 5 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(include_str!(
            "../migrations/0005_review_media_rights_confirmation.sql"
        ))?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [5_i64],
        )?;
        transaction.commit()?;
        current_version = 5;
    }

    if current_version < 6 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(include_str!(
            "../migrations/0006_review_personal_data_minimization.sql"
        ))?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [6_i64],
        )?;
        transaction.commit()?;
    }

    if current_version < 7 {
        let transaction = connection.transaction()?;
        // SQLite has no built-in SHA-256 function. Rebuild the unique review
        // fingerprints in Rust from the already-sanitized review payloads.
        crate::review_store::backfill_review_fingerprints(&transaction)?;
        transaction.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [7_i64],
        )?;
        transaction.commit()?;
    }

    Ok(())
}

fn resolve_workspace_directory(
    connection: &Connection,
    default_workspace: &Path,
) -> Result<(PathBuf, bool, Option<String>), String> {
    let stored_path: Option<String> = connection
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'workspace_dir'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| "无法读取素材目录设置".to_string())?;

    let default_path =
        fs::canonicalize(default_workspace).map_err(|_| "默认素材目录不可用".to_string())?;

    match stored_path {
        Some(stored_path) => match validate_workspace_directory(Path::new(&stored_path)) {
            Ok(path) if path == default_path => Ok((default_path, false, None)),
            Ok(path) => Ok((path, true, None)),
            Err(_) => Ok((
                default_path,
                false,
                Some("上次选择的素材目录不可用，当前暂用默认目录；请重新选择保存位置".to_string()),
            )),
        },
        None => Ok((default_path, false, None)),
    }
}

fn validate_workspace_directory(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("素材目录必须是绝对路径".to_string());
    }

    let metadata =
        fs::symlink_metadata(path).map_err(|_| "所选素材目录不存在或无法访问".to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("所选素材目录必须是实际存在的普通目录，不能是符号链接".to_string());
    }

    fs::canonicalize(path).map_err(|_| "无法解析所选素材目录".to_string())
}

fn ensure_workspace_directories(workspace_dir: &Path) -> Result<(), String> {
    for name in ["assets", "exports", "temp"] {
        ensure_private_workspace_subdir(&workspace_dir.join(name))
            .map_err(|_| "无法创建素材目录下的必要子目录".to_string())?;
    }

    let probe = tempfile::NamedTempFile::new_in(workspace_dir.join("temp"))
        .map_err(|_| "素材目录不可写，请选择其他目录".to_string())?;
    drop(probe);
    Ok(())
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "private data directory must be a real directory",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
            let metadata = fs::symlink_metadata(path)?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "private data directory must be a real directory",
                ));
            }
        }
        Err(error) => return Err(error),
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn ensure_private_workspace_subdir(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "workspace child must be a real directory",
            ))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn set_private_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        apply_migrations, initialize_at, resolve_workspace_directory, set_workspace_directory_at,
    };
    use rusqlite::Connection;
    use std::fs;
    use std::time::{Duration, SystemTime};
    use tempfile::tempdir;

    #[test]
    fn workspace_switch_is_rejected_while_another_process_mutates_media() {
        const TEST_NAME: &str =
            "local_data::tests::workspace_switch_is_rejected_while_another_process_mutates_media";
        const CHILD_DIR: &str = "ECW_WORKSPACE_SWITCH_CHILD_DIR";
        const CHILD_SIGNAL: &str = "ECW_WORKSPACE_SWITCH_CHILD_SIGNAL";

        if let Some(path) = std::env::var_os(CHILD_DIR) {
            let directory = std::path::PathBuf::from(path);
            let _permit = crate::taobao_media::MediaMutationPermit::acquire(&directory)
                .expect("child process acquires media mutation permit");
            let signal = std::env::var_os(CHILD_SIGNAL).expect("child signal path");
            fs::write(signal, b"workspace-switch-blocked")
                .expect("signal held media mutation permit");
            std::thread::sleep(Duration::from_millis(900));
            return;
        }

        let app_data = tempdir().expect("temporary app data directory");
        let old_workspace = tempdir().expect("existing workspace directory");
        let new_workspace = tempdir().expect("new workspace directory");
        initialize_at(app_data.path(), false).expect("initialize test database");
        let initial = set_workspace_directory_at(
            app_data.path(),
            old_workspace.path().to_str().expect("UTF-8 workspace path"),
        )
        .expect("set initial custom workspace");
        assert_eq!(
            initial.workspace_dir,
            fs::canonicalize(old_workspace.path())
                .expect("canonical old workspace")
                .to_string_lossy()
                .into_owned()
        );

        let signal = app_data.path().join("workspace-switch-held");
        let executable = std::env::current_exe().expect("test executable");
        let mut child = std::process::Command::new(executable)
            .args(["--exact", TEST_NAME, "--nocapture"])
            .env(CHILD_DIR, app_data.path())
            .env(CHILD_SIGNAL, &signal)
            .spawn()
            .expect("spawn second process holding media mutation permit");

        let mut acquired = false;
        for _ in 0..300 {
            if signal.exists() {
                acquired = true;
                break;
            }
            if let Some(status) = child.try_wait().expect("poll child process") {
                panic!("child exited before acquiring media permit: {status}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(acquired, "child process did not acquire media permit");

        let error = set_workspace_directory_at(
            app_data.path(),
            new_workspace.path().to_str().expect("UTF-8 workspace path"),
        )
        .expect_err("workspace switch must be rejected while another process mutates media");
        assert!(
            error.contains("另一个应用进程正在处理媒体或素材目录"),
            "unexpected workspace lock conflict: {error}"
        );

        let connection = Connection::open(app_data.path().join("database/workbench.sqlite"))
            .expect("open workspace settings database");
        let stored_path: String = connection
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'workspace_dir'",
                [],
                |row| row.get(0),
            )
            .expect("read unchanged workspace setting");
        assert_eq!(
            stored_path,
            fs::canonicalize(old_workspace.path())
                .expect("canonical old workspace")
                .to_string_lossy()
        );

        let status = child.wait().expect("wait for media mutation process");
        assert!(status.success(), "media mutation holder failed: {status}");

        let switched = set_workspace_directory_at(
            app_data.path(),
            new_workspace.path().to_str().expect("UTF-8 workspace path"),
        )
        .expect("workspace switch succeeds after media lock is released");
        assert!(switched.workspace_custom);
        assert_eq!(
            switched.workspace_dir,
            fs::canonicalize(new_workspace.path())
                .expect("canonical new workspace")
                .to_string_lossy()
                .into_owned()
        );
    }

    #[cfg(unix)]
    #[test]
    fn initialization_rejects_symlinked_database_directory_without_chmod_target() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let directory = tempdir().expect("temporary app data directory");
        let target = tempdir().expect("external database target");
        fs::set_permissions(target.path(), fs::Permissions::from_mode(0o755))
            .expect("set external target permissions");
        symlink(target.path(), directory.path().join("database"))
            .expect("create database directory symlink");

        assert!(
            initialize_at(directory.path(), false).is_err(),
            "database symlink must be rejected before it is used"
        );
        let mode = fs::metadata(target.path())
            .expect("read external target permissions")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o755,
            "external directory permissions must not change"
        );
    }

    #[test]
    fn initializes_database_and_workspace_directories() {
        let directory = tempdir().expect("temporary app data directory");
        let status = initialize_at(directory.path(), true).expect("initialize local data");

        assert!(status.database_ready);
        assert_eq!(status.schema_version, 7);
        assert!(directory.path().join("database/workbench.sqlite").exists());
        assert!(directory.path().join("workspace/assets").is_dir());
        assert!(directory.path().join("workspace/exports").is_dir());
        assert!(directory.path().join("workspace/temp").is_dir());
    }

    #[test]
    fn migration_six_removes_buyer_nickname_and_avatar_from_existing_reviews() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("initial migrations");
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', '123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("source item");
        let source_item_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, raw_json)
                 VALUES (?1, 'legacy-fingerprint', '买家昵称',
                         '{\"user_nick\":\"买家昵称\",\"head_pic_url\":\"https://avatar.example/a.jpg\",\"review_word_content\":\"质量不错\"}')",
                [source_item_id],
            )
            .expect("legacy review");
        connection
            .execute("DELETE FROM schema_migrations WHERE version >= 6", [])
            .expect("reset schema version to 5");

        apply_migrations(&mut connection).expect("privacy migration");

        let (user_nick, raw_json): (Option<String>, String) = connection
            .query_row(
                "SELECT user_nick, raw_json FROM taobao_reviews WHERE source_item_id = ?1",
                [source_item_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read migrated review");
        assert!(user_nick.is_none());
        let value: serde_json::Value =
            serde_json::from_str(&raw_json).expect("valid sanitized JSON");
        assert!(value.get("user_nick").is_none());
        assert!(value.get("head_pic_url").is_none());
        assert_eq!(value["review_word_content"], "质量不错");
        let schema_version = connection
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("schema version");
        assert_eq!(schema_version, 7);
    }

    #[test]
    fn migration_seven_rebuilds_review_fingerprints_without_buyer_identity() {
        use crate::taobao_item::TaobaoItem;
        use crate::taobao_reviews::ReviewRecord;
        use sha2::{Digest, Sha256};

        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("initial migrations");

        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', '123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("source item");
        let source_item_id = connection.last_insert_rowid();
        let first_raw = r#"{"item_id":"123","sku_text":null,"review_word_content":"质量不错","user_nick":"买家甲","head_pic_url":"https://avatar.example/a.jpg","review_date":null,"review_pic_path_list":null,"append":null,"video_list":null}"#;
        let second_raw = r#"{"item_id":"123","sku_text":null,"review_word_content":"质量不错","review_date":null,"review_pic_path_list":null,"append":null,"video_list":null}"#;
        let second_fingerprint = Sha256::digest(second_raw.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        connection
            .execute(
                "INSERT INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, raw_json)
                 VALUES (?1, 'legacy-buyer-a', '买家甲', ?2)",
                rusqlite::params![source_item_id, first_raw],
            )
            .expect("first legacy review");
        let first_review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/a.jpg')",
                [first_review_id],
            )
            .expect("first media reference");
        connection
            .execute(
                "INSERT INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, raw_json)
                 VALUES (?1, ?2, NULL, ?3)",
                rusqlite::params![source_item_id, second_fingerprint, second_raw],
            )
            .expect("second legacy review");
        let second_review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/b.jpg')",
                [second_review_id],
            )
            .expect("second media reference");

        // Re-run only the v7 migration against a simulated v6 database.
        connection
            .execute("DELETE FROM schema_migrations WHERE version = 7", [])
            .expect("reset schema version to 6");
        apply_migrations(&mut connection).expect("fingerprint privacy migration");

        let migrated = {
            let mut statement = connection
                .prepare(
                    "SELECT review_fingerprint, user_nick, raw_json
                     FROM taobao_reviews ORDER BY id",
                )
                .expect("prepare migrated reviews");
            statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .expect("query migrated reviews")
                .collect::<Result<Vec<_>, _>>()
                .expect("collect migrated reviews")
        };
        assert_eq!(migrated.len(), 2);
        assert_eq!(migrated[0].0.len(), 64);
        assert!(
            migrated[0]
                .0
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        );
        assert!(migrated[1].0.starts_with("legacy-duplicate-"));
        for (fingerprint, user_nick, raw_json) in &migrated {
            assert!(user_nick.is_none());
            assert!(!fingerprint.contains("买家"));
            assert!(!raw_json.contains("买家"));
            assert!(!raw_json.contains("avatar.example"));
        }
        let media_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM taobao_review_media", [], |row| {
                row.get(0)
            })
            .expect("media reference count");
        assert_eq!(media_count, 2);
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        let incoming = ReviewRecord {
            item_id: Some("123".to_string()),
            sku_text: None,
            review_word_content: Some("质量不错".to_string()),
            user_nick: Some("新买家".to_string()),
            head_pic_url: Some("https://avatar.example/new.jpg".to_string()),
            review_date: None,
            review_pic_path_list: None,
            append: None,
            video_list: None,
        };
        let summary = crate::review_store::save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[incoming],
        )
        .expect("deduplicate against migrated fingerprint");
        assert_eq!(summary.inserted_count, 0);
        assert_eq!(summary.stored_count, 2);

        let connection = Connection::open(&db).expect("reopen database");
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM taobao_reviews", [], |row| row.get(0))
            .expect("review count");
        assert_eq!(count, 2);
        let pii_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM taobao_reviews
                 WHERE user_nick IS NOT NULL
                    OR raw_json LIKE '%新买家%'
                    OR raw_json LIKE '%avatar.example%'",
                [],
                |row| row.get(0),
            )
            .expect("privacy check");
        assert_eq!(pii_count, 0);
    }

    #[test]
    fn migration_seven_backfills_large_review_history_without_loading_all_rows() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("initial migrations");
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', '123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("source item");
        let source_item_id = connection.last_insert_rowid();

        for index in 0..257 {
            let raw_json = format!(
                r#"{{"item_id":"123","sku_text":null,"review_word_content":"review-{index}","user_nick":"buyer-{index}","head_pic_url":"https://avatar.example/{index}.jpg","review_date":null,"review_pic_path_list":null,"append":null,"video_list":null}}"#
            );
            connection
                .execute(
                    "INSERT INTO taobao_reviews
                     (source_item_id, review_fingerprint, user_nick, raw_json)
                     VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![
                        source_item_id,
                        format!("legacy-{index}"),
                        format!("buyer-{index}"),
                        raw_json
                    ],
                )
                .expect("legacy review");
        }

        connection
            .execute("DELETE FROM schema_migrations WHERE version = 7", [])
            .expect("reset schema version to 6");
        apply_migrations(&mut connection).expect("batched fingerprint migration");

        let (total, canonical, temporary, personal_data): (i64, i64, i64, i64) = connection
            .query_row(
                "SELECT
                    COUNT(*),
                    SUM(CASE WHEN length(review_fingerprint) = 64 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN review_fingerprint LIKE 'g7-migrating-%' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN user_nick IS NOT NULL
                               OR raw_json LIKE '%buyer-%'
                               OR raw_json LIKE '%avatar.example%'
                             THEN 1 ELSE 0 END)
                 FROM taobao_reviews",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("migration summary");
        assert_eq!(total, 257);
        assert_eq!(canonical, 257);
        assert_eq!(temporary, 0);
        assert_eq!(personal_data, 0);
    }

    #[test]
    fn stale_temp_cleanup_retries_after_a_failed_attempt() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let workspace = tempdir().expect("temporary workspace");
        let calls = AtomicUsize::new(0);

        super::cleanup_workspace_once_with(workspace.path(), |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Err("injected cleanup failure".to_string())
        });
        super::cleanup_workspace_once_with(workspace.path(), |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        super::cleanup_workspace_once_with(workspace.path(), |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });

        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "failed cleanup must be retried once, then marked complete"
        );
    }

    #[test]
    fn stale_temp_cleanup_runs_once_per_workspace_per_process() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let workspace = tempdir().expect("temporary workspace");
        let calls = AtomicUsize::new(0);

        for _ in 0..2 {
            super::cleanup_workspace_once_with(workspace.path(), |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            });
        }

        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn startup_removes_stale_app_owned_atomic_temp_files() {
        let directory = tempdir().expect("temporary app data directory");
        let stale_dir = directory.path().join("workspace/assets/taobao/123");
        fs::create_dir_all(&stale_dir).expect("create media archive directory");
        let stale = stale_dir.join(".ecom-workbench-atomic-crashed.tmp");
        fs::write(&stale, b"partial media archive").expect("write stale temp file");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&stale)
            .expect("open stale temp file for timestamp update");
        file.set_times(
            fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(3600)),
        )
        .expect("set stale timestamp");

        let status = initialize_at(directory.path(), true).expect("initialize after process crash");

        assert!(status.database_ready);
        assert!(
            !stale.exists(),
            "startup should remove stale app-owned temp file"
        );
    }

    #[test]
    fn migration_is_repeatable_and_creates_core_tables() {
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        apply_migrations(&mut connection).expect("first migration");
        apply_migrations(&mut connection).expect("repeat migration");

        let version = connection
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("schema version");
        assert_eq!(version, 7);

        let table_count = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table'
                   AND name IN (
                     'platform_accounts',
                     'source_items',
                     'media_assets',
                     'media_jobs',
                     'publish_jobs',
                     'plugin_registry',
                     'audit_events',
                     'app_settings',
                     'taobao_review_queries',
                     'taobao_reviews',
                     'taobao_review_media'
                   )",
                [],
                |row| row.get::<_, i64>(0),
            )
            .expect("table count");
        assert_eq!(table_count, 11);
    }

    #[test]
    fn v2_database_migrates_through_v7_without_losing_existing_data() {
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        connection
            .execute_batch(
                "CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY,
                    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                );",
            )
            .expect("migration table");
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .expect("v1 schema");
        connection
            .execute_batch(include_str!("../migrations/0002_app_settings.sql"))
            .expect("v2 schema");
        connection
            .execute("INSERT INTO schema_migrations(version) VALUES (1), (2)", [])
            .expect("v1/v2 migration records");
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', 'existing-123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("existing source item");
        connection
            .execute(
                "INSERT INTO app_settings(key, value) VALUES ('theme', 'light')",
                [],
            )
            .expect("existing app setting");

        apply_migrations(&mut connection).expect("latest upgrade");

        let existing_item: String = connection
            .query_row(
                "SELECT external_id FROM source_items WHERE external_id = 'existing-123'",
                [],
                |row| row.get(0),
            )
            .expect("existing row preserved");
        let existing_setting: String = connection
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'theme'",
                [],
                |row| row.get(0),
            )
            .expect("existing setting preserved");
        let version: i64 = connection
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("schema version");

        assert_eq!(existing_item, "existing-123");
        assert_eq!(existing_setting, "light");
        assert_eq!(version, 7);
    }

    #[test]
    fn v3_database_migrates_through_v7_without_changing_existing_assets() {
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        connection
            .execute_batch(
                "CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY,
                    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                );",
            )
            .expect("migration table");
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .expect("v1 schema");
        connection
            .execute_batch(include_str!("../migrations/0002_app_settings.sql"))
            .expect("v2 schema");
        connection
            .execute_batch(include_str!("../migrations/0003_taobao_review_history.sql"))
            .expect("v3 schema");
        connection
            .execute(
                "INSERT INTO schema_migrations(version) VALUES (1), (2), (3)",
                [],
            )
            .expect("v1-v3 migration records");
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', 'legacy-asset-123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("legacy source item");
        let source_item_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed, rights_confirmed_at)
                 VALUES (?1, 'taobao', 'image', 'assets/taobao/123/legacy.jpg',
                         'https://img.alicdn.com/legacy.jpg', 'image/jpeg', 42, ?2, 1,
                         '2026-12-01 12:00:00')",
                rusqlite::params![source_item_id, "a".repeat(64)],
            )
            .expect("legacy media asset");
        let asset_id = connection.last_insert_rowid();

        apply_migrations(&mut connection).expect("latest upgrade");

        let (
            relative_path,
            byte_size,
            sha256,
            rights_confirmed,
            rights_confirmed_at,
            integrity_status,
            integrity_checked_at,
        ): (String, i64, String, i64, String, String, Option<String>) = connection
            .query_row(
                "SELECT relative_path, byte_size, sha256, rights_confirmed,
                        rights_confirmed_at, integrity_status, integrity_checked_at
                 FROM media_assets WHERE id = ?1",
                [asset_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .expect("read migrated media asset");
        let version: i64 = connection
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("schema version");

        assert_eq!(relative_path, "assets/taobao/123/legacy.jpg");
        assert_eq!(byte_size, 42);
        assert_eq!(sha256, "a".repeat(64));
        assert_eq!(rights_confirmed, 1);
        assert_eq!(rights_confirmed_at, "2026-12-01 12:00:00");
        assert_eq!(integrity_status, "pending");
        assert_eq!(integrity_checked_at, None);
        assert_eq!(version, 7);
    }

    #[test]
    fn v4_database_migrates_through_v7_with_safe_rights_defaults() {
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        connection
            .execute_batch(
                "CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY,
                    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                );",
            )
            .expect("migration table");
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .expect("v1 schema");
        connection
            .execute_batch(include_str!("../migrations/0002_app_settings.sql"))
            .expect("v2 schema");
        connection
            .execute_batch(include_str!("../migrations/0003_taobao_review_history.sql"))
            .expect("v3 schema");
        connection
            .execute_batch(include_str!("../migrations/0004_media_asset_integrity.sql"))
            .expect("v4 schema");
        connection
            .execute(
                "INSERT INTO schema_migrations(version) VALUES (1), (2), (3), (4)",
                [],
            )
            .expect("v1-v4 migration records");
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', 'legacy-review-123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("source item");
        let source_item_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_reviews(source_item_id, review_fingerprint, raw_json)
                 VALUES (?1, 'legacy-review', '{}')",
                [source_item_id],
            )
            .expect("review");
        let review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media(review_id, media_role, media_kind, source_url)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/legacy.jpg')",
                [review_id],
            )
            .expect("legacy review media");

        apply_migrations(&mut connection).expect("v5 upgrade");

        let (confirmed, confirmed_at, version): (i64, Option<String>, i64) = connection
            .query_row(
                "SELECT m.rights_confirmed, m.rights_confirmed_at,
                        (SELECT MAX(version) FROM schema_migrations)
                 FROM taobao_review_media m WHERE m.review_id = ?1",
                [review_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read migrated rights state");
        assert_eq!(confirmed, 0);
        assert_eq!(confirmed_at, None);
        assert_eq!(version, 7);
    }

    #[cfg(unix)]
    #[test]
    fn custom_workspace_with_symlink_child_falls_back_to_default() {
        use std::os::unix::fs::symlink;

        let directory = tempdir().expect("temporary app data directory");
        let initial = initialize_at(directory.path(), true).expect("initial setup");
        let custom_workspace = directory.path().join("custom-workspace");
        let outside = tempdir().expect("outside directory");
        fs::create_dir_all(&custom_workspace).expect("custom workspace");
        symlink(outside.path(), custom_workspace.join("assets")).expect("symlink assets");

        let database_path =
            std::path::Path::new(&initial.app_data_dir).join("database/workbench.sqlite");
        let connection = Connection::open(database_path).expect("database");
        connection
            .execute(
                "INSERT INTO app_settings(key, value) VALUES ('workspace_dir', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [custom_workspace.to_string_lossy().into_owned()],
            )
            .expect("save custom path");
        drop(connection);

        let status = initialize_at(directory.path(), true).expect("fallback to default workspace");
        assert!(!status.workspace_custom);
        assert!(status.workspace_warning.is_some());
        assert_eq!(
            status.workspace_dir,
            fs::canonicalize(directory.path().join("workspace"))
                .expect("canonical default")
                .to_string_lossy()
        );
        assert!(!outside.path().join("exports").exists());
    }

    #[cfg(unix)]
    #[test]
    fn custom_workspace_setup_does_not_change_root_directory_permissions() {
        use super::ensure_workspace_directories;
        use std::os::unix::fs::PermissionsExt;

        let directory = tempdir().expect("custom workspace");
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o755))
            .expect("set root permissions");

        ensure_workspace_directories(directory.path()).expect("create workspace subdirectories");

        let mode = fs::metadata(directory.path())
            .expect("workspace metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn unavailable_custom_workspace_falls_back_without_losing_setting() {
        let directory = tempdir().expect("temporary app data directory");
        let default_workspace = directory.path().join("workspace");
        fs::create_dir_all(&default_workspace).expect("default workspace");

        let mut connection = Connection::open_in_memory().expect("in-memory database");
        apply_migrations(&mut connection).expect("migrations");
        connection
            .execute(
                "INSERT INTO app_settings(key, value) VALUES ('workspace_dir', ?1)",
                [directory
                    .path()
                    .join("missing")
                    .to_string_lossy()
                    .into_owned()],
            )
            .expect("save unavailable path");

        let (workspace, custom, warning) =
            resolve_workspace_directory(&connection, &default_workspace).expect("resolve path");

        assert_eq!(
            workspace,
            fs::canonicalize(default_workspace).expect("canonical default")
        );
        assert!(!custom);
        assert!(warning.is_some());
    }

    #[test]
    fn v6_full_user_data_fixture_migrates_atomically_and_preserves_archive_links() {
        use rusqlite::params;

        let app_data = tempdir().expect("app data directory");
        let custom_workspace = tempdir().expect("external custom workspace");
        let media_path = custom_workspace.path().join("assets/taobao/123/review.jpg");
        fs::create_dir_all(media_path.parent().expect("media parent"))
            .expect("create media directory");
        fs::write(&media_path, b"fixture-media-content").expect("write fixture media");

        let database_path = app_data.path().join("database/workbench.sqlite");
        fs::create_dir_all(database_path.parent().expect("database parent"))
            .expect("create database directory");
        let mut connection = Connection::open(&database_path).expect("open fixture database");
        connection
            .execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable foreign keys");
        apply_migrations(&mut connection).expect("create current schema");
        connection
            .execute("DELETE FROM schema_migrations WHERE version = 7", [])
            .expect("downgrade fixture marker to v6");

        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url, title)
                 VALUES ('taobao', '123', 'https://item.taobao.com/item.htm?id=123', '脱敏迁移夹具')",
                [],
            )
            .expect("insert source item");
        let source_item_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_queries
                 (source_item_id, status, returned_count, inserted_count)
                 VALUES (?1, 'success', 1, 1)",
                [source_item_id],
            )
            .expect("insert query history");
        connection
            .execute(
                "INSERT INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, sku_text,
                  review_word_content, raw_json)
                 VALUES (?1, 'legacy-v6-fingerprint', 'fixture-buyer',
                         'fixture-sku', 'fixture-review',
                         ?2)",
                params![
                    source_item_id,
                    r#"{"item_id":"123","sku_text":"fixture-sku","review_word_content":"fixture-review","user_nick":"fixture-buyer","head_pic_url":"https://avatar.invalid/fixture.jpg","review_date":null,"review_pic_path_list":null,"append":null,"video_list":null}"#
                ],
            )
            .expect("insert legacy v6 review");
        let review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, sku_text,
                  review_word_content, raw_json)
                 VALUES (?1, 'legacy-v6-duplicate-fingerprint', 'second-fixture-buyer',
                         'fixture-sku', 'fixture-review',
                         ?2)",
                params![
                    source_item_id,
                    r#"{"item_id":"123","sku_text":"fixture-sku","review_word_content":"fixture-review","user_nick":"second-fixture-buyer","head_pic_url":"https://avatar.invalid/second.jpg","review_date":null,"review_pic_path_list":null,"append":null,"video_list":null}"#
                ],
            )
            .expect("insert duplicate legacy v6 review");
        let duplicate_review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed, rights_confirmed_at,
                  integrity_status, integrity_checked_at)
                 VALUES (?1, 'taobao', 'image', 'assets/taobao/123/review.jpg',
                         'https://img.alicdn.com/fixture.jpg', 'image/jpeg', 21,
                         ?2, 1, '2026-12-05 00:00:00', 'verified', '2026-12-05 00:00:00')",
                params![source_item_id, "a".repeat(64)],
            )
            .expect("insert archived media asset");
        let media_asset_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status,
                  media_asset_id, rights_confirmed, rights_confirmed_at)
                 VALUES (?1, 'review_image', 'image',
                         'https://img.alicdn.com/fixture.jpg', 'saved', ?2, 1,
                         '2026-12-05 00:00:00')",
                params![review_id, media_asset_id],
            )
            .expect("link archived media to review");
        connection
            .execute(
                "INSERT INTO app_settings(key, value)
                 VALUES ('workspace_dir', ?1)",
                [custom_workspace.path().to_string_lossy().into_owned()],
            )
            .expect("persist custom workspace");
        connection
            .execute_batch(
                "CREATE TRIGGER inject_v7_migration_failure
                 BEFORE UPDATE ON taobao_reviews
                 BEGIN
                    SELECT RAISE(ABORT, 'injected v7 migration failure');
                 END;",
            )
            .expect("install failure injection trigger");
        drop(connection);

        // The v7 migration must roll back all of its writes and leave the
        // database at v6 so a later retry can safely complete.
        let failed = initialize_at(app_data.path(), false);
        assert!(failed.is_err(), "injected migration failure must surface");
        let connection = Connection::open(&database_path).expect("reopen failed fixture");
        let version: i64 = connection
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("read rolled-back schema version");
        let (legacy_fingerprint, legacy_nick): (String, Option<String>) = connection
            .query_row(
                "SELECT review_fingerprint, user_nick FROM taobao_reviews WHERE id = ?1",
                [review_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read rolled-back review");
        assert_eq!(version, 6);
        assert_eq!(legacy_fingerprint, "legacy-v6-fingerprint");
        assert_eq!(legacy_nick.as_deref(), Some("fixture-buyer"));
        connection
            .execute_batch("DROP TRIGGER inject_v7_migration_failure;")
            .expect("remove failure injection trigger");
        drop(connection);

        let status =
            initialize_at(app_data.path(), false).expect("retry migration after injected failure");
        assert_eq!(status.schema_version, 7);
        assert!(status.workspace_custom);
        assert_eq!(
            fs::canonicalize(&status.workspace_dir).expect("canonical workspace"),
            fs::canonicalize(custom_workspace.path()).expect("canonical custom workspace")
        );
        assert_eq!(
            fs::read(&media_path).expect("read archived media"),
            b"fixture-media-content"
        );

        let connection = Connection::open(&database_path).expect("open migrated database");
        let (review_count, query_count, media_link_count, asset_count, nick, raw_json, fingerprint):
            (i64, i64, i64, i64, Option<String>, String, String) = connection
            .query_row(
                "SELECT
                    (SELECT COUNT(*) FROM taobao_reviews),
                    (SELECT COUNT(*) FROM taobao_review_queries),
                    (SELECT COUNT(*) FROM taobao_review_media),
                    (SELECT COUNT(*) FROM media_assets),
                    r.user_nick, r.raw_json, r.review_fingerprint
                 FROM taobao_reviews r WHERE r.id = ?1",
                [review_id],
                |row| Ok((
                    row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?,
                    row.get(4)?, row.get(5)?, row.get(6)?
                )),
            )
            .expect("read migrated archive");
        assert_eq!(
            (review_count, query_count, media_link_count, asset_count),
            (2, 1, 1, 1)
        );
        assert!(nick.is_none());
        assert_eq!(fingerprint.len(), 64);
        assert!(fingerprint.chars().all(|ch| ch.is_ascii_hexdigit()));
        let duplicate_fingerprint: String = connection
            .query_row(
                "SELECT review_fingerprint FROM taobao_reviews WHERE id = ?1",
                [duplicate_review_id],
                |row| row.get(0),
            )
            .expect("read duplicate migrated fingerprint");
        assert!(duplicate_fingerprint.starts_with("legacy-duplicate-"));
        assert_ne!(fingerprint, duplicate_fingerprint);
        let sanitized: serde_json::Value =
            serde_json::from_str(&raw_json).expect("valid migrated review JSON");
        assert!(sanitized.get("user_nick").is_none());
        assert!(sanitized.get("head_pic_url").is_none());

        let (linked_asset, media_status, rights_confirmed): (Option<i64>, String, i64) = connection
            .query_row(
                "SELECT media_asset_id, status, rights_confirmed
                 FROM taobao_review_media WHERE review_id = ?1",
                [review_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read preserved media relation");
        assert_eq!(linked_asset, Some(media_asset_id));
        assert_eq!(media_status, "saved");
        assert_eq!(rights_confirmed, 1);

        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .expect("SQLite integrity check");
        assert_eq!(integrity, "ok");
        let foreign_key_violations: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .expect("foreign key check");
        assert_eq!(foreign_key_violations, 0);
    }

    #[test]
    fn concurrent_processes_initialize_the_same_v6_database_once() {
        const CHILD_APP_DATA: &str = "ECW_V6_CONCURRENT_INIT_APP_DATA";
        if let Some(path) = std::env::var_os(CHILD_APP_DATA) {
            initialize_at(std::path::Path::new(&path), false)
                .expect("child process initializes shared v6 database");
            return;
        }

        let app_data = tempdir().expect("shared app data directory");
        let database_dir = app_data.path().join("database");
        fs::create_dir_all(&database_dir).expect("database directory");
        let database_path = database_dir.join("workbench.sqlite");
        let mut connection = Connection::open(&database_path).expect("create v6 database");
        apply_migrations(&mut connection).expect("create schema");
        connection
            .execute("DELETE FROM schema_migrations WHERE version = 7", [])
            .expect("mark fixture as v6");
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', 'concurrent-123',
                         'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("insert source item");
        let source_item_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, raw_json)
                 VALUES (?1, 'legacy-concurrent', 'fixture-buyer',
                         '{\"item_id\":\"123\",\"review_word_content\":\"concurrent\",\"user_nick\":\"fixture-buyer\"}')",
                [source_item_id],
            )
            .expect("insert legacy review");
        drop(connection);

        let test_executable = std::env::current_exe().expect("test executable");
        let spawn_child = || {
            std::process::Command::new(&test_executable)
                .args([
                    "--exact",
                    "local_data::tests::concurrent_processes_initialize_the_same_v6_database_once",
                    "--nocapture",
                ])
                .env(CHILD_APP_DATA, app_data.path())
                .spawn()
                .expect("spawn independent initialization process")
        };
        let first = spawn_child();
        let second = spawn_child();
        let first_output = first.wait_with_output().expect("wait for first process");
        let second_output = second.wait_with_output().expect("wait for second process");
        assert!(
            first_output.status.success(),
            "first process failed: {}{}",
            String::from_utf8_lossy(&first_output.stdout),
            String::from_utf8_lossy(&first_output.stderr)
        );
        assert!(
            second_output.status.success(),
            "second process failed: {}{}",
            String::from_utf8_lossy(&second_output.stdout),
            String::from_utf8_lossy(&second_output.stderr)
        );

        let connection = Connection::open(&database_path).expect("open concurrently migrated DB");
        let version: i64 = connection
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("read final schema version");
        let (review_count, nick, fingerprint): (i64, Option<String>, String) = connection
            .query_row(
                "SELECT COUNT(*), MAX(user_nick), MAX(review_fingerprint)
                 FROM taobao_reviews",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read final review state");
        assert_eq!(version, 7);
        assert_eq!(review_count, 1);
        assert!(nick.is_none());
        assert_eq!(fingerprint.len(), 64);
        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .expect("integrity check");
        assert_eq!(integrity, "ok");
        let violations: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .expect("foreign key check");
        assert_eq!(violations, 0);
    }
}

#[cfg(all(test, feature = "wdio"))]
mod wdio_app_data_override_tests {
    use super::validate_wdio_test_app_data_dir;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn accepts_only_a_marked_child_directory() {
        let root = tempdir().expect("temporary WDIO root");
        fs::write(
            root.path().join(".wdio-test-root"),
            "electronic-commerce-wdio-test-root-v1\n",
        )
        .expect("write WDIO marker");
        let requested = root.path().join("app-data");

        let resolved =
            validate_wdio_test_app_data_dir(root.path(), &requested).expect("valid isolated path");

        let canonical_root = fs::canonicalize(root.path()).expect("canonical WDIO root");
        assert!(resolved.starts_with(&canonical_root));
        assert!(resolved.ends_with("app-data"));
    }

    #[test]
    fn rejects_a_root_without_the_runner_marker() {
        let root = tempdir().expect("temporary WDIO root");
        let requested = root.path().join("app-data");

        let error = validate_wdio_test_app_data_dir(root.path(), &requested)
            .expect_err("unmarked root must be rejected");

        assert!(error.contains("标记不存在"));
    }

    #[test]
    fn rejects_a_data_directory_outside_the_runner_root() {
        let root = tempdir().expect("temporary WDIO root");
        let outside = tempdir().expect("outside directory");
        fs::write(
            root.path().join(".wdio-test-root"),
            "electronic-commerce-wdio-test-root-v1\n",
        )
        .expect("write WDIO marker");

        let outside_requested = outside.path().join("must-not-be-created");
        let error = validate_wdio_test_app_data_dir(root.path(), &outside_requested)
            .expect_err("outside path must be rejected");

        assert!(error.contains("必须位于本次测试运行根目录之内"));
        assert!(
            !outside_requested.exists(),
            "reject the path before creating it"
        );
    }
}
