use rusqlite::Connection;
use serde::Serialize;
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDataStatus {
    pub app_data_dir: String,
    pub workspace_dir: String,
    pub database_ready: bool,
    pub schema_version: i64,
}

pub fn initialize(app: &AppHandle) -> Result<LocalDataStatus, String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| "无法确定应用本地数据目录".to_string())?;

    initialize_at(&app_data_dir)
}

fn initialize_at(app_data_dir: &Path) -> Result<LocalDataStatus, String> {
    create_private_dir(app_data_dir).map_err(|_| "无法创建应用数据目录".to_string())?;

    let database_dir = app_data_dir.join("database");
    let logs_dir = app_data_dir.join("logs");
    let plugins_dir = app_data_dir.join("plugins");
    let cache_dir = app_data_dir.join("cache");
    let workspace_dir = app_data_dir.join("workspace");
    let assets_dir = workspace_dir.join("assets");
    let exports_dir = workspace_dir.join("exports");
    let temp_dir = workspace_dir.join("temp");

    for directory in [
        &database_dir,
        &logs_dir,
        &plugins_dir,
        &cache_dir,
        &workspace_dir,
        &assets_dir,
        &exports_dir,
        &temp_dir,
    ] {
        create_private_dir(directory).map_err(|_| "无法初始化本地工作目录".to_string())?;
    }

    let database_path = database_dir.join("workbench.sqlite");
    let mut connection =
        Connection::open(&database_path).map_err(|_| "无法打开本地 SQLite 数据库".to_string())?;

    connection
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )
        .map_err(|_| "无法设置本地数据库安全参数".to_string())?;

    apply_migrations(&mut connection).map_err(|_| "本地数据库迁移失败".to_string())?;

    let schema_version = connection
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| "无法读取本地数据库版本".to_string())?;

    drop(connection);
    set_private_file(&database_path).map_err(|_| "无法设置本地数据库文件权限".to_string())?;

    Ok(LocalDataStatus {
        app_data_dir: app_data_dir.to_string_lossy().into_owned(),
        workspace_dir: workspace_dir.to_string_lossy().into_owned(),
        database_ready: true,
        schema_version,
    })
}

fn apply_migrations(connection: &mut Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )?;

    let current_version = connection.query_row(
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
    }

    Ok(())
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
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
    use super::apply_migrations;
    use rusqlite::Connection;

    #[test]
    fn initializes_database_and_workspace_directories() {
        let directory = tempfile::tempdir().expect("temporary app data directory");
        let status = super::initialize_at(directory.path()).expect("initialize local data");

        assert!(status.database_ready);
        assert_eq!(status.schema_version, 1);
        assert!(directory.path().join("database/workbench.sqlite").exists());
        assert!(directory.path().join("workspace/assets").is_dir());
        assert!(directory.path().join("workspace/exports").is_dir());
        assert!(directory.path().join("workspace/temp").is_dir());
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
        assert_eq!(version, 1);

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
                     'audit_events'
                   )",
                [],
                |row| row.get::<_, i64>(0),
            )
            .expect("table count");
        assert_eq!(table_count, 7);
    }
}
