use crate::review_store::open_database;
use rusqlite::params;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchTask {
    pub id: String,
    pub kind: String,
    pub platform: String,
    pub item_id: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub returned_count: Option<i64>,
    pub inserted_count: Option<i64>,
    pub media_id: Option<i64>,
    pub review_id: Option<i64>,
    pub media_role: Option<String>,
    pub media_kind: Option<String>,
    pub relative_path: Option<String>,
    pub byte_size: Option<i64>,
    pub mime_type: Option<String>,
    pub source_host: Option<String>,
    pub rights_confirmed: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchTaskPage {
    pub tasks: Vec<WorkbenchTask>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}

struct RawWorkbenchTask {
    id: String,
    kind: String,
    platform: String,
    item_id: String,
    status: String,
    created_at: String,
    updated_at: String,
    error_code: Option<String>,
    error_message: Option<String>,
    returned_count: Option<i64>,
    inserted_count: Option<i64>,
    media_id: Option<i64>,
    review_id: Option<i64>,
    media_role: Option<String>,
    media_kind: Option<String>,
    relative_path: Option<String>,
    byte_size: Option<i64>,
    mime_type: Option<String>,
    source_url: Option<String>,
    rights_confirmed: Option<i64>,
}

const TASK_ROWS_CTE: &str = r#"
WITH task_rows AS (
    SELECT
        'review-query:' || q.id AS id,
        'review_query' AS kind,
        q.id AS sort_id,
        s.platform AS platform,
        COALESCE(s.external_id, '') AS item_id,
        q.status AS status,
        q.created_at AS created_at,
        q.created_at AS updated_at,
        CASE WHEN q.status = 'failed' THEN 'review_query_failed' END AS error_code,
        CASE
            WHEN q.status = 'failed'
            THEN '评价查询失败。可打开淘宝评价页重新发起查询。'
        END AS error_message,
        q.returned_count AS returned_count,
        q.inserted_count AS inserted_count,
        NULL AS media_id,
        NULL AS review_id,
        NULL AS media_role,
        NULL AS media_kind,
        NULL AS relative_path,
        NULL AS byte_size,
        NULL AS mime_type,
        NULL AS source_url,
        NULL AS rights_confirmed
    FROM taobao_review_queries q
    JOIN source_items s ON s.id = q.source_item_id

    UNION ALL

    SELECT
        'media:' || m.id AS id,
        'media_download' AS kind,
        m.id AS sort_id,
        s.platform AS platform,
        COALESCE(s.external_id, '') AS item_id,
        m.status AS status,
        m.created_at AS created_at,
        m.updated_at AS updated_at,
        CASE
            WHEN m.status = 'failed' THEN 'media_download_failed'
            WHEN m.status = 'blocked' THEN 'media_download_blocked'
        END AS error_code,
        CASE
            WHEN m.status = 'failed'
            THEN '媒体下载失败。请核实保存权限后重试。'
            WHEN m.status = 'blocked'
            THEN '下载被安全策略拦截，当前不可直接重试。'
        END AS error_message,
        NULL AS returned_count,
        NULL AS inserted_count,
        m.id AS media_id,
        m.review_id AS review_id,
        m.media_role AS media_role,
        m.media_kind AS media_kind,
        a.relative_path AS relative_path,
        a.byte_size AS byte_size,
        a.mime_type AS mime_type,
        m.source_url AS source_url,
        m.rights_confirmed AS rights_confirmed
    FROM taobao_review_media m
    JOIN taobao_reviews r ON r.id = m.review_id
    JOIN source_items s ON s.id = r.source_item_id
    LEFT JOIN media_assets a ON a.id = m.media_asset_id
)
"#;

const TASK_FILTER: &str = r#"
WHERE
    (?1 = 'all'
        OR (?1 = 'running' AND status = 'downloading')
        OR (?1 = 'failed' AND status = 'failed')
        OR (?1 = 'completed' AND status IN ('success', 'empty', 'saved'))
        OR (?1 = 'pending' AND status = 'pending')
        OR (?1 = 'blocked' AND status = 'blocked'))
    AND (?2 = 'all' OR platform = ?2)
    AND (?3 = '' OR instr(item_id, ?3) > 0)
"#;

fn normalize_status_filter(value: Option<&str>) -> Result<&str, String> {
    match value.unwrap_or("all") {
        "all" | "running" | "failed" | "completed" | "pending" | "blocked" => {
            Ok(value.unwrap_or("all"))
        }
        _ => Err("任务状态筛选条件无效".to_string()),
    }
}

fn normalize_platform_filter(value: Option<&str>) -> Result<&str, String> {
    match value.unwrap_or("all") {
        "all" | "taobao" | "tmall" => Ok(value.unwrap_or("all")),
        _ => Err("任务平台筛选条件无效".to_string()),
    }
}

pub fn list_tasks(
    app_data_dir: &Path,
    status_filter: Option<&str>,
    platform_filter: Option<&str>,
    search: Option<&str>,
    requested_limit: usize,
    requested_offset: usize,
) -> Result<WorkbenchTaskPage, String> {
    let status_filter = normalize_status_filter(status_filter)?;
    let platform_filter = normalize_platform_filter(platform_filter)?;
    let search = search.unwrap_or("").trim();
    if search.chars().count() > 128 || search.chars().any(char::is_control) {
        return Err("商品编号搜索条件无效".to_string());
    }

    let limit = requested_limit.clamp(1, 100);
    let offset = requested_offset.min(1_000_000);
    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction()
        .map_err(|_| "无法开始任务列表读取事务".to_string())?;

    let count_sql = format!("{TASK_ROWS_CTE} SELECT COUNT(*) FROM task_rows {TASK_FILTER}");
    let total: i64 = transaction
        .query_row(
            &count_sql,
            params![status_filter, platform_filter, search],
            |row| row.get(0),
        )
        .map_err(|_| "无法统计本地任务数量".to_string())?;

    let list_sql = format!(
        "{TASK_ROWS_CTE}
         SELECT id, kind, platform, item_id, status, created_at, updated_at,
                error_code, error_message, returned_count, inserted_count, media_id,
                review_id, media_role, media_kind, relative_path, byte_size, mime_type,
                source_url, rights_confirmed
         FROM task_rows
         {TASK_FILTER}
         ORDER BY created_at DESC, updated_at DESC, sort_id DESC, kind ASC
         LIMIT ?4 OFFSET ?5"
    );
    let raw_tasks = {
        let mut statement = transaction
            .prepare(&list_sql)
            .map_err(|_| "无法准备本地任务列表".to_string())?;
        let rows = statement
            .query_map(
                params![
                    status_filter,
                    platform_filter,
                    search,
                    limit as i64,
                    offset as i64
                ],
                |row| {
                    Ok(RawWorkbenchTask {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        platform: row.get(2)?,
                        item_id: row.get(3)?,
                        status: row.get(4)?,
                        created_at: row.get(5)?,
                        updated_at: row.get(6)?,
                        error_code: row.get(7)?,
                        error_message: row.get(8)?,
                        returned_count: row.get(9)?,
                        inserted_count: row.get(10)?,
                        media_id: row.get(11)?,
                        review_id: row.get(12)?,
                        media_role: row.get(13)?,
                        media_kind: row.get(14)?,
                        relative_path: row.get(15)?,
                        byte_size: row.get(16)?,
                        mime_type: row.get(17)?,
                        source_url: row.get(18)?,
                        rights_confirmed: row.get(19)?,
                    })
                },
            )
            .map_err(|_| "无法读取本地任务列表".to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| "无法读取本地任务记录".to_string())?
    };
    transaction
        .commit()
        .map_err(|_| "无法结束任务列表读取事务".to_string())?;
    let tasks = raw_tasks
        .into_iter()
        .map(|task| {
            let source_host = task
                .source_url
                .as_deref()
                .and_then(|source| reqwest::Url::parse(source).ok())
                .and_then(|url| url.host_str().map(str::to_string));
            WorkbenchTask {
                id: task.id,
                kind: task.kind,
                platform: task.platform,
                item_id: task.item_id,
                status: task.status,
                created_at: task.created_at,
                updated_at: task.updated_at,
                error_code: task.error_code,
                error_message: task.error_message,
                returned_count: task.returned_count,
                inserted_count: task.inserted_count,
                media_id: task.media_id,
                review_id: task.review_id,
                media_role: task.media_role,
                media_kind: task.media_kind,
                relative_path: task.relative_path,
                byte_size: task.byte_size,
                mime_type: task.mime_type,
                source_host,
                rights_confirmed: task.rights_confirmed.map(|value| value == 1),
            }
        })
        .collect();

    Ok(WorkbenchTaskPage {
        tasks,
        total: total.max(0) as usize,
        limit,
        offset,
    })
}

#[cfg(test)]
mod tests {
    use super::list_tasks;
    use crate::local_data::apply_migrations;
    use rusqlite::{Connection, params};
    use std::fs;
    use tempfile::tempdir;

    fn test_database() -> (tempfile::TempDir, i64, i64) {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database directory");
        let db_path = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(db_path).expect("database");
        apply_migrations(&mut connection).expect("migrations");

        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', '1001', 'https://item.taobao.com/item.htm?id=1001')",
                [],
            )
            .expect("taobao source item");
        let taobao_source_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('tmall', '2002', 'https://detail.tmall.com/item.htm?id=2002')",
                [],
            )
            .expect("tmall source item");
        let tmall_source_id = connection.last_insert_rowid();

        connection
            .execute(
                "INSERT INTO taobao_review_queries
                 (source_item_id, status, returned_count, inserted_count, error_message)
                 VALUES (?1, 'failed', 0, 0, 'AppSecret=must-not-be-exposed')",
                [taobao_source_id],
            )
            .expect("failed query");
        connection
            .execute(
                "INSERT INTO taobao_review_queries
                 (source_item_id, status, returned_count, inserted_count)
                 VALUES (?1, 'success', 12, 4)",
                [tmall_source_id],
            )
            .expect("successful query");

        connection
            .execute(
                "INSERT INTO taobao_reviews(source_item_id, review_fingerprint, raw_json)
                 VALUES (?1, 'taobao-review-1', '{}')",
                [taobao_source_id],
            )
            .expect("taobao review");
        let taobao_review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_reviews(source_item_id, review_fingerprint, raw_json)
                 VALUES (?1, 'tmall-review-1', '{}')",
                [tmall_source_id],
            )
            .expect("tmall review");
        let tmall_review_id = connection.last_insert_rowid();

        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status, error_code)
                 VALUES (?1, 'review_image', 'image',
                         'https://img.alicdn.com/taobao-review.jpg', 'failed',
                         'media_download_interrupted')",
                [taobao_review_id],
            )
            .expect("failed media");
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status)
                 VALUES (?1, 'review_video', 'video',
                         'https://video.alicdn.com/tmall-review.mp4', 'pending')",
                [tmall_review_id],
            )
            .expect("pending media");
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status, error_code)
                 VALUES (?1, 'append_image', 'image',
                         'https://img.alicdn.com/blocked-review.jpg', 'blocked',
                         'media_source_blocked')",
                [taobao_review_id],
            )
            .expect("blocked media");

        (directory, taobao_source_id, tmall_source_id)
    }

    #[test]
    fn lists_real_review_and_media_tasks_with_safe_error_messages() {
        let (directory, _, _) = test_database();
        let page = list_tasks(directory.path(), None, None, None, 50, 0).expect("task page");

        assert_eq!(page.total, 5);
        assert_eq!(page.tasks.len(), 5);
        assert!(page.tasks.iter().any(|task| {
            task.kind == "review_query"
                && task.status == "failed"
                && task.error_message.as_deref()
                    == Some("评价查询失败。可打开淘宝评价页重新发起查询。")
        }));
        assert!(page.tasks.iter().any(|task| {
            task.kind == "media_download"
                && task.status == "failed"
                && task.error_code.as_deref() == Some("media_download_failed")
                && task.source_host.as_deref() == Some("img.alicdn.com")
                && task.rights_confirmed == Some(false)
        }));
        assert!(page.tasks.iter().any(|task| {
            task.kind == "media_download"
                && task.status == "pending"
                && task.source_host.as_deref() == Some("video.alicdn.com")
        }));
        assert!(page.tasks.iter().any(|task| {
            task.kind == "media_download"
                && task.status == "blocked"
                && task.error_code.as_deref() == Some("media_download_blocked")
                && task
                    .error_message
                    .as_deref()
                    .is_some_and(|message| message.contains("安全策略"))
        }));
        assert!(page.tasks.iter().all(|task| {
            !task
                .error_message
                .as_deref()
                .unwrap_or("")
                .contains("AppSecret")
        }));
    }

    #[test]
    fn filters_tasks_by_status_platform_and_item_id() {
        let (directory, _, _) = test_database();

        let failed =
            list_tasks(directory.path(), Some("failed"), None, None, 50, 0).expect("failed tasks");
        assert_eq!(failed.total, 2);

        let blocked = list_tasks(directory.path(), Some("blocked"), None, None, 50, 0)
            .expect("blocked tasks");
        assert_eq!(blocked.total, 1);

        let completed = list_tasks(directory.path(), Some("completed"), None, None, 50, 0)
            .expect("completed tasks");
        assert_eq!(completed.total, 1);

        let tmall =
            list_tasks(directory.path(), None, Some("tmall"), None, 50, 0).expect("tmall tasks");
        assert_eq!(tmall.total, 2);
        assert!(tmall.tasks.iter().all(|task| task.platform == "tmall"));

        let item =
            list_tasks(directory.path(), None, None, Some("1001"), 50, 0).expect("item tasks");
        assert_eq!(item.total, 3);
        assert!(item.tasks.iter().all(|task| task.item_id == "1001"));
    }

    #[test]
    fn paginates_with_a_bounded_page_size_and_validates_filters() {
        let (directory, _, _) = test_database();

        let first = list_tasks(directory.path(), None, None, None, 2, 0).expect("first page");
        let second = list_tasks(directory.path(), None, None, None, 2, 2).expect("second page");
        assert_eq!(first.total, 5);
        assert_eq!(first.limit, 2);
        assert_eq!(first.offset, 0);
        assert_eq!(second.tasks.len(), 2);
        let third = list_tasks(directory.path(), None, None, None, 2, 4).expect("third page");
        assert_eq!(third.tasks.len(), 1);
        assert_ne!(first.tasks[0].id, second.tasks[0].id);

        let capped =
            list_tasks(directory.path(), None, None, None, 10_000, 0).expect("capped page");
        assert_eq!(capped.limit, 100);

        assert!(list_tasks(directory.path(), Some("unknown"), None, None, 50, 0).is_err());
        assert!(list_tasks(directory.path(), None, Some("douyin"), None, 50, 0).is_err());
        assert!(list_tasks(directory.path(), None, None, Some(&"x".repeat(129)), 50, 0).is_err());
    }
}
