use crate::taobao_item::TaobaoItem;
use crate::taobao_reviews::{ReviewRecord, ReviewVideoList};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewQuerySummary {
    pub query_id: i64,
    pub returned_count: usize,
    pub inserted_count: usize,
    pub stored_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewQueryHistory {
    pub id: i64,
    pub status: String,
    pub returned_count: usize,
    pub inserted_count: usize,
    pub error_message: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewMediaRecord {
    pub id: i64,
    pub review_id: i64,
    pub media_role: String,
    pub media_kind: String,
    pub status: String,
    pub relative_path: Option<String>,
    pub byte_size: Option<i64>,
    pub mime_type: Option<String>,
    pub error_code: Option<String>,
    pub source_host: String,
    pub rights_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSnapshot {
    pub reviews: Vec<ReviewRecord>,
    pub history: Vec<ReviewQueryHistory>,
    pub media: Vec<ReviewMediaRecord>,
    pub stored_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewHistoryDeletionSummary {
    pub source_item_found: bool,
    pub deleted_reviews: usize,
    pub deleted_queries: usize,
    pub deleted_media_references: usize,
    pub preserved_assets: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedMediaAsset {
    pub id: i64,
    pub item_id: String,
    pub platform: String,
    pub media_type: String,
    pub relative_path: String,
    pub mime_type: Option<String>,
    pub byte_size: i64,
    pub sha256: String,
    pub rights_confirmed: bool,
    pub integrity_status: String,
    pub created_at: String,
    pub media_role: String,
    pub source_host: String,
}

#[derive(Debug, Clone)]
pub struct MediaDownloadSource {
    pub item_id: String,
    pub source_url: String,
    pub media_kind: String,
    pub status: String,
    pub relative_path: Option<String>,
    pub rights_confirmed: bool,
}

fn database_path(app_data_dir: &Path) -> std::path::PathBuf {
    app_data_dir.join("database").join("workbench.sqlite")
}

fn open_database(app_data_dir: &Path) -> Result<Connection, String> {
    let connection = Connection::open(database_path(app_data_dir))
        .map_err(|_| "无法打开本地评价数据库".to_string())?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| "无法设置本地评价数据库等待策略".to_string())?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(|_| "无法启用本地数据库外键约束".to_string())?;
    Ok(connection)
}

fn ensure_source_item(
    transaction: &Transaction<'_>,
    item: &TaobaoItem,
    source_url: &str,
) -> Result<i64, String> {
    let existing: Option<i64> = transaction
        .query_row(
            "SELECT id FROM source_items
             WHERE platform = ?1 AND external_id = ?2
             ORDER BY id LIMIT 1",
            params![item.platform, item.item_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| "无法读取商品本地记录".to_string())?;

    if let Some(id) = existing {
        transaction
            .execute(
                "UPDATE source_items
                 SET source_url = ?1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2",
                params![source_url, id],
            )
            .map_err(|_| "无法更新商品本地记录".to_string())?;
        return Ok(id);
    }

    transaction
        .execute(
            "INSERT INTO source_items(platform, external_id, source_url)
             VALUES (?1, ?2, ?3)",
            params![item.platform, item.item_id, source_url],
        )
        .map_err(|_| "无法创建商品本地记录".to_string())?;
    Ok(transaction.last_insert_rowid())
}

fn fingerprint(raw_json: &str) -> String {
    let digest = Sha256::digest(raw_json.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sanitized_review_json(review: &ReviewRecord) -> serde_json::Result<String> {
    let mut stored_review = review.clone();
    stored_review.user_nick = None;
    stored_review.head_pic_url = None;
    serde_json::to_string(&stored_review)
}

fn sanitize_string_field(object: &mut serde_json::Map<String, serde_json::Value>, key: &str) {
    if let Some(value) = object.get_mut(key)
        && !value.is_string()
        && !value.is_null()
    {
        *value = serde_json::Value::Null;
    }
}

fn sanitize_string_array_field(object: &mut serde_json::Map<String, serde_json::Value>, key: &str) {
    if let Some(value) = object.get_mut(key) {
        if let Some(values) = value.as_array_mut() {
            values.retain(serde_json::Value::is_string);
        } else if !value.is_null() {
            *value = serde_json::Value::Null;
        }
    }
}

fn sanitize_video_list_value(value: &mut serde_json::Value) {
    if !value.is_object() {
        *value = serde_json::Value::Null;
        return;
    }
    let object = value.as_object_mut().expect("object checked above");
    object.retain(|key, _| key == "video");
    if let Some(video_value) = object.get_mut("video") {
        if let Some(videos) = video_value.as_array_mut() {
            for video in videos {
                if let Some(video_object) = video.as_object_mut() {
                    video_object.retain(|key, _| {
                        ["url", "conver_url", "height", "width"].contains(&key.as_str())
                    });
                    for key in ["url", "conver_url", "height", "width"] {
                        sanitize_string_field(video_object, key);
                    }
                } else {
                    *video = serde_json::Value::Null;
                }
            }
        } else if !video_value.is_null() {
            *video_value = serde_json::Value::Null;
        }
    }
}

fn sanitize_append_value(value: &mut serde_json::Value) {
    if !value.is_object() {
        *value = serde_json::Value::Null;
        return;
    }
    let object = value.as_object_mut().expect("object checked above");
    object.retain(|key, _| {
        [
            "appended_word_content",
            "interval_day",
            "review_pic_path_list",
            "video_list",
        ]
        .contains(&key.as_str())
    });
    for key in ["appended_word_content", "interval_day"] {
        sanitize_string_field(object, key);
    }
    sanitize_string_array_field(object, "review_pic_path_list");
    if let Some(video_list) = object.get_mut("video_list") {
        sanitize_video_list_value(video_list);
    }
}

fn sanitized_stored_review_json(raw_json: &str) -> serde_json::Result<String> {
    match serde_json::from_str::<ReviewRecord>(raw_json) {
        Ok(review) => sanitized_review_json(&review),
        Err(_) => {
            // If a legacy field has an unexpected type, retain only the known
            // review schema and validate each nested shape before persistence.
            let mut value: serde_json::Value = serde_json::from_str(raw_json)?;
            let Some(object) = value.as_object_mut() else {
                return Ok("{}".to_string());
            };
            object.retain(|key, _| {
                [
                    "item_id",
                    "sku_text",
                    "review_word_content",
                    "review_date",
                    "review_pic_path_list",
                    "append",
                    "video_list",
                ]
                .contains(&key.as_str())
            });
            for key in ["item_id", "sku_text", "review_word_content", "review_date"] {
                sanitize_string_field(object, key);
            }
            sanitize_string_array_field(object, "review_pic_path_list");
            if let Some(append) = object.get_mut("append") {
                sanitize_append_value(append);
            }
            if let Some(video_list) = object.get_mut("video_list") {
                sanitize_video_list_value(video_list);
            }
            serde_json::to_string(&value)
        }
    }
}

/// Replaces legacy fingerprints that were computed before buyer identity fields
/// were removed. Duplicate sanitized payloads retain separate rows using a
/// row-specific legacy suffix, while the first row keeps the canonical digest
/// so subsequent queries update it instead of inserting another copy.
pub(crate) fn backfill_review_fingerprints(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    const BATCH_SIZE: i64 = 128;

    // Move every legacy value out of the 64-hex digest namespace first.
    // Otherwise a row that was already identity-free could still occupy the
    // canonical digest another row is about to receive, violating the unique
    // (source_item_id, review_fingerprint) constraint during the backfill.
    // The SQL update is bounded by SQLite and does not load raw review JSON.
    transaction.execute(
        "UPDATE taobao_reviews
         SET review_fingerprint = 'g7-migrating-' || id",
        [],
    )?;

    // Process the payloads in small keyset-paginated batches. This keeps a
    // large local review archive from being fully materialized in memory.
    let mut last_id = 0_i64;
    loop {
        let rows = {
            let mut statement = transaction.prepare(
                "SELECT id, source_item_id, raw_json
                 FROM taobao_reviews
                 WHERE id > ?1
                 ORDER BY id
                 LIMIT ?2",
            )?;
            let mapped = statement.query_map(params![last_id, BATCH_SIZE], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };

        if rows.is_empty() {
            break;
        }

        for (id, source_item_id, raw_json) in rows {
            let sanitized_json = sanitized_stored_review_json(&raw_json).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            let digest = fingerprint(&sanitized_json);
            let canonical_exists: Option<i64> = transaction
                .query_row(
                    "SELECT id FROM taobao_reviews
                     WHERE source_item_id = ?1 AND review_fingerprint = ?2
                     LIMIT 1",
                    params![source_item_id, digest],
                    |row| row.get(0),
                )
                .optional()?;
            let review_fingerprint = if canonical_exists.is_some() {
                format!("legacy-duplicate-{id}-{digest}")
            } else {
                digest
            };

            transaction.execute(
                "UPDATE taobao_reviews
                 SET review_fingerprint = ?1, user_nick = NULL, raw_json = ?2
                 WHERE id = ?3",
                params![review_fingerprint, sanitized_json, id],
            )?;
            last_id = id;
        }
    }

    Ok(())
}

fn insert_media_candidate(
    transaction: &Transaction<'_>,
    review_id: i64,
    role: &str,
    kind: &str,
    url: &str,
) -> Result<(), String> {
    if url.trim().is_empty() || url.len() > 4096 {
        return Ok(());
    }
    transaction
        .execute(
            "INSERT OR IGNORE INTO taobao_review_media
             (review_id, media_role, media_kind, source_url)
             VALUES (?1, ?2, ?3, ?4)",
            params![review_id, role, kind, url],
        )
        .map_err(|_| "无法登记评价媒体资源".to_string())?;
    Ok(())
}

fn insert_review_media(
    transaction: &Transaction<'_>,
    review_id: i64,
    review: &ReviewRecord,
) -> Result<(), String> {
    if let Some(images) = &review.review_pic_path_list {
        for url in images {
            insert_media_candidate(transaction, review_id, "review_image", "image", url)?;
        }
    }
    if let Some(videos) = &review.video_list {
        insert_video_candidates(transaction, review_id, "review_video", videos)?;
    }
    if let Some(append) = &review.append {
        if let Some(images) = &append.review_pic_path_list {
            for url in images {
                insert_media_candidate(transaction, review_id, "append_image", "image", url)?;
            }
        }
        if let Some(videos) = &append.video_list {
            insert_video_candidates(transaction, review_id, "append_video", videos)?;
        }
    }
    Ok(())
}

fn insert_video_candidates(
    transaction: &Transaction<'_>,
    review_id: i64,
    role: &str,
    videos: &ReviewVideoList,
) -> Result<(), String> {
    if let Some(videos) = &videos.video {
        let cover_role = if role == "review_video" {
            "review_video_cover"
        } else {
            "append_video_cover"
        };
        for video in videos {
            if let Some(url) = &video.url {
                insert_media_candidate(transaction, review_id, role, "video", url)?;
            }
            if let Some(url) = &video.conver_url {
                insert_media_candidate(transaction, review_id, cover_role, "image", url)?;
            }
        }
    }
    Ok(())
}

pub fn save_success(
    app_data_dir: &Path,
    item: &TaobaoItem,
    source_url: &str,
    reviews: &[ReviewRecord],
) -> Result<ReviewQuerySummary, String> {
    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "无法开始评价数据事务".to_string())?;
    let source_item_id = ensure_source_item(&transaction, item, source_url)?;

    let status = if reviews.is_empty() {
        "empty"
    } else {
        "success"
    };
    transaction
        .execute(
            "INSERT INTO taobao_review_queries
             (source_item_id, status, returned_count, inserted_count)
             VALUES (?1, ?2, ?3, 0)",
            params![source_item_id, status, reviews.len() as i64],
        )
        .map_err(|_| "无法记录评价查询历史".to_string())?;
    let query_id = transaction.last_insert_rowid();

    let mut inserted_count = 0_usize;
    for review in reviews {
        // Build both the persisted payload and its deduplication fingerprint
        // from the same identity-free representation.
        let raw_json = sanitized_review_json(review).map_err(|_| "无法脱敏评价记录".to_string())?;
        let review_fingerprint = fingerprint(&raw_json);

        transaction
            .execute(
                "INSERT OR IGNORE INTO taobao_reviews
                 (source_item_id, review_fingerprint, user_nick, sku_text,
                  review_word_content, review_date, raw_json)
                 VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6)",
                params![
                    source_item_id,
                    review_fingerprint,
                    review.sku_text,
                    review.review_word_content,
                    review.review_date,
                    raw_json
                ],
            )
            .map_err(|_| "无法保存评价记录".to_string())?;

        if transaction.changes() == 1 {
            inserted_count += 1;
        } else {
            transaction
                .execute(
                    "UPDATE taobao_reviews
                     SET user_nick = NULL, sku_text = ?1, review_word_content = ?2,
                         review_date = ?3, raw_json = ?4, last_seen_at = CURRENT_TIMESTAMP
                     WHERE source_item_id = ?5 AND review_fingerprint = ?6",
                    params![
                        review.sku_text,
                        review.review_word_content,
                        review.review_date,
                        raw_json,
                        source_item_id,
                        review_fingerprint
                    ],
                )
                .map_err(|_| "无法更新评价记录".to_string())?;
        }

        let review_id: i64 = transaction
            .query_row(
                "SELECT id FROM taobao_reviews
                 WHERE source_item_id = ?1 AND review_fingerprint = ?2",
                params![source_item_id, review_fingerprint],
                |row| row.get(0),
            )
            .map_err(|_| "无法读取已保存的评价记录".to_string())?;
        insert_review_media(&transaction, review_id, review)?;
    }

    let stored_count: i64 = transaction
        .query_row(
            "SELECT COUNT(*) FROM taobao_reviews WHERE source_item_id = ?1",
            [source_item_id],
            |row| row.get(0),
        )
        .map_err(|_| "无法统计本地评价记录".to_string())?;

    transaction
        .execute(
            "UPDATE taobao_review_queries
             SET inserted_count = ?1 WHERE id = ?2",
            params![inserted_count as i64, query_id],
        )
        .map_err(|_| "无法更新评价查询统计".to_string())?;
    transaction
        .commit()
        .map_err(|_| "无法提交评价数据事务".to_string())?;

    Ok(ReviewQuerySummary {
        query_id,
        returned_count: reviews.len(),
        inserted_count,
        stored_count: stored_count as usize,
    })
}

pub fn record_failure(
    app_data_dir: &Path,
    item: &TaobaoItem,
    source_url: &str,
    error_message: &str,
) -> Result<(), String> {
    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "无法开始评价失败记录事务".to_string())?;
    let source_item_id = ensure_source_item(&transaction, item, source_url)?;
    let safe_message: String = error_message
        .chars()
        .filter(|character| !character.is_control())
        .take(512)
        .collect();
    transaction
        .execute(
            "INSERT INTO taobao_review_queries
             (source_item_id, status, error_message)
             VALUES (?1, 'failed', ?2)",
            params![source_item_id, safe_message],
        )
        .map_err(|_| "无法保存评价失败记录".to_string())?;
    transaction
        .commit()
        .map_err(|_| "无法提交评价失败记录".to_string())?;
    Ok(())
}

pub fn snapshot(app_data_dir: &Path, item: &TaobaoItem) -> Result<ReviewSnapshot, String> {
    let connection = open_database(app_data_dir)?;
    // A process crash can leave a media row in "downloading". Recover stale
    // leases while loading the snapshot so the UI can expose the retry action.
    connection
        .execute(
            "UPDATE taobao_review_media
             SET status = 'failed', error_code = 'media_download_interrupted',
                 updated_at = CURRENT_TIMESTAMP
             WHERE status = 'downloading'
               AND updated_at < datetime('now', '-10 minutes')",
            [],
        )
        .map_err(|_| "无法恢复中断的媒体下载任务".to_string())?;

    let source_item_id: Option<i64> = connection
        .query_row(
            "SELECT id FROM source_items
             WHERE platform = ?1 AND external_id = ?2
             ORDER BY id LIMIT 1",
            params![item.platform, item.item_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| "无法读取商品评价历史".to_string())?;

    let Some(source_item_id) = source_item_id else {
        return Ok(ReviewSnapshot {
            reviews: Vec::new(),
            history: Vec::new(),
            media: Vec::new(),
            stored_count: 0,
        });
    };

    let stored_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM taobao_reviews WHERE source_item_id = ?1",
            [source_item_id],
            |row| row.get(0),
        )
        .map_err(|_| "无法统计商品评价历史".to_string())?;

    let reviews_json = {
        let mut statement = connection
            .prepare(
                "SELECT raw_json FROM taobao_reviews
                 WHERE source_item_id = ?1
                 ORDER BY last_seen_at DESC, id DESC LIMIT 200",
            )
            .map_err(|_| "无法准备评价历史查询".to_string())?;
        let rows = statement
            .query_map([source_item_id], |row| row.get::<_, String>(0))
            .map_err(|_| "无法读取评价历史".to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| "无法读取评价历史".to_string())?
    };
    let reviews = reviews_json
        .into_iter()
        .map(|raw| {
            serde_json::from_str::<ReviewRecord>(&raw)
                .map_err(|_| "本地评价记录格式损坏，请检查数据库备份".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;

    let history = {
        let mut statement = connection
            .prepare(
                "SELECT id, status, returned_count, inserted_count, error_message, created_at
                 FROM taobao_review_queries
                 WHERE source_item_id = ?1
                 ORDER BY id DESC LIMIT 20",
            )
            .map_err(|_| "无法准备评价查询历史".to_string())?;
        let rows = statement
            .query_map([source_item_id], |row| {
                Ok(ReviewQueryHistory {
                    id: row.get(0)?,
                    status: row.get(1)?,
                    returned_count: row.get::<_, i64>(2)? as usize,
                    inserted_count: row.get::<_, i64>(3)? as usize,
                    error_message: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })
            .map_err(|_| "无法读取评价查询历史".to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| "无法读取评价查询历史".to_string())?
    };

    let media = {
        let mut statement = connection
            .prepare(
                "SELECT m.id, m.review_id, m.media_role, m.media_kind, m.status,
                        a.relative_path, a.byte_size, a.mime_type, m.error_code,
                        m.source_url, m.rights_confirmed
                 FROM taobao_review_media m
                 JOIN taobao_reviews r ON r.id = m.review_id
                 LEFT JOIN media_assets a ON a.id = m.media_asset_id
                 WHERE r.source_item_id = ?1
                 ORDER BY m.id DESC LIMIT 500",
            )
            .map_err(|_| "无法准备评价媒体列表".to_string())?;
        let rows = statement
            .query_map([source_item_id], |row| {
                Ok(ReviewMediaRecord {
                    id: row.get(0)?,
                    review_id: row.get(1)?,
                    media_role: row.get(2)?,
                    media_kind: row.get(3)?,
                    status: row.get(4)?,
                    relative_path: row.get(5)?,
                    byte_size: row.get(6)?,
                    mime_type: row.get(7)?,
                    error_code: row.get(8)?,
                    source_host: reqwest::Url::parse(&row.get::<_, String>(9)?)
                        .ok()
                        .and_then(|url| url.host_str().map(str::to_string))
                        .unwrap_or_else(|| "未知来源".to_string()),
                    rights_confirmed: row.get::<_, i64>(10)? == 1,
                })
            })
            .map_err(|_| "无法读取评价媒体列表".to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| "无法读取评价媒体列表".to_string())?
    };

    Ok(ReviewSnapshot {
        reviews,
        history,
        media,
        stored_count: stored_count as usize,
    })
}

#[derive(Debug, Clone)]
pub struct SavedMediaIntegrityRecord {
    pub media_id: i64,
    pub asset_id: i64,
    pub relative_path: String,
    pub byte_size: i64,
    pub sha256: String,
}

pub fn list_saved_media_for_integrity(
    app_data_dir: &Path,
    item_id: Option<&str>,
    platform: Option<&str>,
) -> Result<Vec<SavedMediaIntegrityRecord>, String> {
    let connection = open_database(app_data_dir)?;
    let mut statement = connection
        .prepare(
            "SELECT m.id, a.id, a.relative_path, a.byte_size, a.sha256
             FROM taobao_review_media m
             JOIN media_assets a ON a.id = m.media_asset_id
             JOIN taobao_reviews r ON r.id = m.review_id
             JOIN source_items s ON s.id = r.source_item_id
             WHERE m.status = 'saved' AND a.integrity_status IN ('pending', 'verified')
               AND (a.integrity_checked_at IS NULL
                    OR a.integrity_checked_at < datetime('now', '-1 day'))
               AND (?1 IS NULL OR s.external_id = ?1)
               AND (?2 IS NULL OR s.platform = ?2)
             ORDER BY a.integrity_checked_at ASC, m.id DESC LIMIT 100",
        )
        .map_err(|_| "无法准备归档文件完整性检查".to_string())?;
    let rows = statement
        .query_map(params![item_id, platform], |row| {
            Ok(SavedMediaIntegrityRecord {
                media_id: row.get(0)?,
                asset_id: row.get(1)?,
                relative_path: row.get(2)?,
                byte_size: row.get(3)?,
                sha256: row.get(4)?,
            })
        })
        .map_err(|_| "无法读取待检查的归档文件".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "无法读取待检查的归档文件".to_string())
}

pub fn mark_media_integrity_verified(app_data_dir: &Path, asset_id: i64) -> Result<(), String> {
    let connection = open_database(app_data_dir)?;
    connection
        .execute(
            "UPDATE media_assets
             SET integrity_status = 'verified', integrity_checked_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND integrity_status IN ('pending', 'verified')",
            [asset_id],
        )
        .map_err(|_| "无法记录素材文件完整性检查时间".to_string())?;
    Ok(())
}

pub fn mark_media_integrity_failure(
    app_data_dir: &Path,
    media_id: i64,
    asset_id: i64,
    integrity_status: &str,
) -> Result<(), String> {
    if !matches!(integrity_status, "missing" | "corrupt") {
        return Err("归档文件完整性状态无效".to_string());
    }
    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "无法开始归档完整性状态事务".to_string())?;
    let changed = transaction
        .execute(
            "UPDATE taobao_review_media
             SET status = 'failed', error_code = ?1,
                 rights_confirmed = 0, rights_confirmed_at = NULL,
                 updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2 AND media_asset_id = ?3 AND status = 'saved'",
            params![
                if integrity_status == "missing" {
                    "media_file_missing"
                } else {
                    "media_file_corrupt"
                },
                media_id,
                asset_id
            ],
        )
        .map_err(|_| "无法恢复异常媒体记录".to_string())?;
    if changed == 1 {
        transaction
            .execute(
                "UPDATE media_assets
                 SET integrity_status = ?1, integrity_checked_at = CURRENT_TIMESTAMP,
                     rights_confirmed = 0, rights_confirmed_at = NULL
                 WHERE id = ?2",
                params![integrity_status, asset_id],
            )
            .map_err(|_| "无法更新素材文件完整性状态".to_string())?;
    }
    transaction
        .commit()
        .map_err(|_| "无法提交归档完整性状态".to_string())?;
    Ok(())
}

/// Deletes one product's local review records and query history. Successfully
/// archived media files and their library rows are deliberately preserved; their
/// source item association and original URL are removed to minimize retained data.
pub fn delete_review_history(
    app_data_dir: &Path,
    item: &TaobaoItem,
) -> Result<ReviewHistoryDeletionSummary, String> {
    if !matches!(item.platform, "taobao" | "tmall") {
        return Err("仅支持清除淘宝或天猫商品的本地评价记录".to_string());
    }

    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "无法开始评价数据清除事务".to_string())?;

    // The schema intentionally has a non-unique lookup index. Clear every
    // legacy duplicate row for the same platform/item ID, not just the first.
    let source_item_ids = {
        let mut statement = transaction
            .prepare(
                "SELECT id FROM source_items
                 WHERE platform = ?1 AND external_id = ?2
                 ORDER BY id",
            )
            .map_err(|_| "无法准备待清除的商品记录查询".to_string())?;
        let rows = statement
            .query_map(params![item.platform, item.item_id], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|_| "无法读取待清除的商品记录".to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| "无法读取待清除的商品记录".to_string())?
    };

    if source_item_ids.is_empty() {
        return Ok(ReviewHistoryDeletionSummary {
            source_item_found: false,
            deleted_reviews: 0,
            deleted_queries: 0,
            deleted_media_references: 0,
            preserved_assets: 0,
        });
    }

    // Recover stale download leases left by a terminated process before
    // checking for active work. The process-level media permit above ensures
    // no live download is currently writing these records.
    transaction
        .execute(
            "UPDATE taobao_review_media
             SET status = 'failed', error_code = 'media_download_interrupted',
                 updated_at = CURRENT_TIMESTAMP
             WHERE status = 'downloading'
               AND updated_at < datetime('now', '-10 minutes')
               AND review_id IN (
                   SELECT r.id
                   FROM taobao_reviews r
                   JOIN source_items s ON s.id = r.source_item_id
                   WHERE s.platform = ?1 AND s.external_id = ?2
               )",
            params![item.platform, item.item_id],
        )
        .map_err(|_| "无法恢复中断的媒体下载状态".to_string())?;

    let (review_count, query_count, media_count, asset_count, downloading_count): (
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = transaction
        .query_row(
            "SELECT
                (SELECT COUNT(*)
                 FROM taobao_reviews r
                 JOIN source_items s ON s.id = r.source_item_id
                 WHERE s.platform = ?1 AND s.external_id = ?2),
                (SELECT COUNT(*)
                 FROM taobao_review_queries q
                 JOIN source_items s ON s.id = q.source_item_id
                 WHERE s.platform = ?1 AND s.external_id = ?2),
                (SELECT COUNT(*)
                 FROM taobao_review_media m
                 JOIN taobao_reviews r ON r.id = m.review_id
                 JOIN source_items s ON s.id = r.source_item_id
                 WHERE s.platform = ?1 AND s.external_id = ?2),
                (SELECT COUNT(*)
                 FROM media_assets a
                 JOIN source_items s ON s.id = a.source_item_id
                 WHERE s.platform = ?1 AND s.external_id = ?2),
                (SELECT COUNT(*)
                 FROM taobao_review_media m
                 JOIN taobao_reviews r ON r.id = m.review_id
                 JOIN source_items s ON s.id = r.source_item_id
                 WHERE s.platform = ?1 AND s.external_id = ?2
                   AND m.status = 'downloading')",
            params![item.platform, item.item_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .map_err(|_| "无法统计待清除的评价数据".to_string())?;

    if downloading_count > 0 {
        return Err("该商品仍有媒体下载任务，暂不能清除评价数据；请等待下载结束后重试".to_string());
    }

    // Preserve user-downloaded files and their library rows, but remove their
    // original source URLs before deleting all matching source-item rows.
    transaction
        .execute(
            "UPDATE media_assets
             SET original_url = NULL
             WHERE source_item_id IN (
                 SELECT id FROM source_items WHERE platform = ?1 AND external_id = ?2
             )",
            params![item.platform, item.item_id],
        )
        .map_err(|_| "无法清除素材记录中的原始来源链接".to_string())?;

    let deleted = transaction
        .execute(
            "DELETE FROM source_items WHERE platform = ?1 AND external_id = ?2",
            params![item.platform, item.item_id],
        )
        .map_err(|_| "无法删除本地商品评价记录".to_string())?;
    if deleted != source_item_ids.len() {
        return Err("本地商品记录状态已变化，请刷新后重试".to_string());
    }

    transaction
        .commit()
        .map_err(|_| "无法提交评价数据清除事务".to_string())?;

    Ok(ReviewHistoryDeletionSummary {
        source_item_found: true,
        deleted_reviews: review_count as usize,
        deleted_queries: query_count as usize,
        deleted_media_references: media_count as usize,
        preserved_assets: asset_count as usize,
    })
}

pub fn list_archived_assets(
    app_data_dir: &Path,
    limit: usize,
) -> Result<Vec<ArchivedMediaAsset>, String> {
    let connection = open_database(app_data_dir)?;
    let mut statement = connection
        .prepare(
            "SELECT a.id, COALESCE(s.external_id, ''), a.platform, a.media_type, a.relative_path,
                    a.mime_type, a.byte_size, a.sha256, a.rights_confirmed, a.integrity_status,
                    a.created_at, COALESCE(m.media_role, 'archived_media'), COALESCE(m.source_url, a.original_url)
             FROM media_assets a
             LEFT JOIN source_items s ON s.id = a.source_item_id
             LEFT JOIN taobao_review_media m ON m.media_asset_id = a.id
             WHERE a.platform IN ('taobao', 'tmall')
             ORDER BY a.created_at DESC, a.id DESC
             LIMIT ?1",
        )
        .map_err(|_| "无法准备素材库查询".to_string())?;
    let rows = statement
        .query_map([limit.clamp(1, 500) as i64], |row| {
            Ok(ArchivedMediaAsset {
                id: row.get(0)?,
                item_id: row.get(1)?,
                platform: row.get(2)?,
                media_type: row.get(3)?,
                relative_path: row.get(4)?,
                mime_type: row.get(5)?,
                byte_size: row.get(6)?,
                sha256: row.get(7)?,
                rights_confirmed: row.get::<_, i64>(8)? == 1,
                integrity_status: row.get(9)?,
                created_at: row.get(10)?,
                media_role: row.get(11)?,
                source_host: row
                    .get::<_, Option<String>>(12)?
                    .and_then(|source| reqwest::Url::parse(&source).ok())
                    .and_then(|url| url.host_str().map(str::to_string))
                    .unwrap_or_else(|| "未知来源".to_string()),
            })
        })
        .map_err(|_| "无法读取素材库记录".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "无法读取素材库记录".to_string())
}

pub fn confirm_media_rights(app_data_dir: &Path, media_id: i64) -> Result<(), String> {
    if media_id <= 0 {
        return Err("媒体记录编号无效".to_string());
    }
    let connection = open_database(app_data_dir)?;
    let changed = connection
        .execute(
            "UPDATE taobao_review_media
             SET rights_confirmed = 1, rights_confirmed_at = CURRENT_TIMESTAMP,
                 updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND status IN ('pending', 'failed')",
            [media_id],
        )
        .map_err(|_| "无法保存媒体来源及保存权限确认".to_string())?;
    if changed == 1 {
        return Ok(());
    }

    let existing: Option<(String, i64)> = connection
        .query_row(
            "SELECT status, rights_confirmed FROM taobao_review_media WHERE id = ?1",
            [media_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| "无法核对媒体保存权限状态".to_string())?;
    match existing {
        Some((status, 1)) if matches!(status.as_str(), "pending" | "failed" | "saved") => Ok(()),
        Some((status, _)) if status == "downloading" => {
            Err("该媒体正在下载，不能重复确认".to_string())
        }
        Some(_) => Err("当前媒体状态不允许确认保存权限".to_string()),
        None => Err("媒体记录不存在".to_string()),
    }
}

pub fn confirm_archived_asset_rights(app_data_dir: &Path, asset_id: i64) -> Result<(), String> {
    if asset_id <= 0 {
        return Err("素材记录编号无效".to_string());
    }
    let connection = open_database(app_data_dir)?;
    let changed = connection
        .execute(
            "UPDATE media_assets
             SET rights_confirmed = 1, rights_confirmed_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND platform IN ('taobao', 'tmall')
               AND integrity_status IN ('pending', 'verified')",
            [asset_id],
        )
        .map_err(|_| "无法保存素材版权确认状态".to_string())?;
    let confirmed_at: String = if changed == 1 {
        connection
            .query_row(
                "SELECT rights_confirmed_at FROM media_assets WHERE id = ?1",
                [asset_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .map_err(|_| "无法读取素材版权确认时间".to_string())?
            .ok_or_else(|| "素材版权确认时间未能保存".to_string())?
    } else {
        let existing: Option<(i64, String, Option<String>)> = connection
            .query_row(
                "SELECT rights_confirmed, integrity_status, rights_confirmed_at
                 FROM media_assets
                 WHERE id = ?1 AND platform IN ('taobao', 'tmall')",
                [asset_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|_| "无法核对素材版权状态".to_string())?;
        match existing {
            Some((1, status, Some(confirmed_at)))
                if matches!(status.as_str(), "pending" | "verified") =>
            {
                confirmed_at
            }
            Some((_, status, _)) if matches!(status.as_str(), "missing" | "corrupt") => {
                return Err("素材文件缺失或损坏，修复并重新校验后才能确认".to_string());
            }
            Some(_) => return Err("当前素材状态不允许确认版权".to_string()),
            None => return Err("素材记录不存在".to_string()),
        }
    };

    connection
        .execute(
            "UPDATE taobao_review_media
             SET rights_confirmed = 1, rights_confirmed_at = ?1,
                 updated_at = CURRENT_TIMESTAMP
             WHERE media_asset_id = ?2 AND status = 'saved'",
            params![confirmed_at, asset_id],
        )
        .map_err(|_| "无法同步评价媒体版权确认状态".to_string())?;
    Ok(())
}

pub fn claim_media_download(
    app_data_dir: &Path,
    media_id: i64,
) -> Result<MediaDownloadSource, String> {
    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "无法开始媒体下载事务".to_string())?;
    transaction
        .execute(
            "UPDATE taobao_review_media
             SET status = 'failed', error_code = 'media_download_interrupted',
                 updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND status = 'downloading'
               AND updated_at < datetime('now', '-10 minutes')",
            [media_id],
        )
        .map_err(|_| "无法恢复中断的媒体下载任务".to_string())?;
    let mut source = transaction
        .query_row(
            "SELECT s.external_id, m.source_url, m.media_kind,
                    m.status, a.relative_path, m.rights_confirmed
             FROM taobao_review_media m
             JOIN taobao_reviews r ON r.id = m.review_id
             JOIN source_items s ON s.id = r.source_item_id
             LEFT JOIN media_assets a ON a.id = m.media_asset_id
             WHERE m.id = ?1",
            [media_id],
            |row| {
                Ok(MediaDownloadSource {
                    item_id: row.get(0)?,
                    source_url: row.get(1)?,
                    media_kind: row.get(2)?,
                    status: row.get(3)?,
                    relative_path: row.get(4)?,
                    rights_confirmed: row.get::<_, i64>(5)? == 1,
                })
            },
        )
        .optional()
        .map_err(|_| "无法读取媒体下载任务".to_string())?
        .ok_or_else(|| "媒体记录不存在".to_string())?;

    if !source.rights_confirmed && source.status != "saved" {
        return Err("下载前必须先确认媒体来源及保存权限".to_string());
    }

    match source.status.as_str() {
        "saved" => {}
        "downloading" => return Err("该媒体正在下载，请勿重复提交".to_string()),
        "blocked" => return Err("该媒体地址未通过安全校验，已禁止下载".to_string()),
        _ => {
            transaction
                .execute(
                    "UPDATE taobao_review_media
                     SET status = 'downloading', error_code = NULL,
                         updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND status IN ('pending', 'failed')",
                    [media_id],
                )
                .map_err(|_| "无法启动媒体下载任务".to_string())?;
            source.status = "downloading".to_string();
        }
    }

    transaction
        .commit()
        .map_err(|_| "无法提交媒体下载状态".to_string())?;
    Ok(source)
}

pub fn fail_media_download(
    app_data_dir: &Path,
    media_id: i64,
    blocked: bool,
    error_code: &str,
) -> Result<(), String> {
    let connection = open_database(app_data_dir)?;
    connection
        .execute(
            "UPDATE taobao_review_media
             SET status = ?1, error_code = ?2, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?3 AND status = 'downloading'",
            params![
                if blocked { "blocked" } else { "failed" },
                error_code,
                media_id
            ],
        )
        .map_err(|_| "无法记录媒体下载失败状态".to_string())?;
    Ok(())
}

pub fn finish_media_download(
    app_data_dir: &Path,
    media_id: i64,
    relative_path: &str,
    mime_type: &str,
    byte_size: usize,
    sha256: &str,
) -> Result<(), String> {
    let mut connection = open_database(app_data_dir)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "无法开始媒体归档事务".to_string())?;
    let (
        source_item_id,
        source_url,
        platform,
        existing_asset_id,
        rights_confirmed,
        rights_confirmed_at,
    ): (i64, String, String, Option<i64>, i64, Option<String>) = transaction
        .query_row(
            "SELECT r.source_item_id, m.source_url, s.platform, m.media_asset_id,
                    m.rights_confirmed, m.rights_confirmed_at
             FROM taobao_review_media m
             JOIN taobao_reviews r ON r.id = m.review_id
             JOIN source_items s ON s.id = r.source_item_id
             WHERE m.id = ?1 AND m.status = 'downloading'",
            [media_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .map_err(|_| "媒体下载状态已变化，无法完成归档".to_string())?;

    if rights_confirmed != 1 || rights_confirmed_at.is_none() {
        return Err("媒体来源及保存权限尚未确认，不能完成归档".to_string());
    }

    let media_type = if mime_type.starts_with("video/") {
        "video"
    } else {
        "image"
    };
    let media_asset_id = if let Some(asset_id) = existing_asset_id {
        // Integrity failures leave the original asset linked to the media row.
        // Reuse that row on retry instead of inserting the same unique path again.
        let changed = transaction
            .execute(
                "UPDATE media_assets
                 SET source_item_id = ?1, platform = ?2, media_type = ?3,
                     relative_path = ?4, original_url = ?5, mime_type = ?6,
                     byte_size = ?7, sha256 = ?8, rights_confirmed = 1,
                     rights_confirmed_at = ?9, integrity_status = 'pending',
                     integrity_checked_at = NULL
                 WHERE id = ?10",
                params![
                    source_item_id,
                    platform,
                    media_type,
                    relative_path,
                    source_url,
                    mime_type,
                    byte_size as i64,
                    sha256,
                    rights_confirmed_at,
                    asset_id
                ],
            )
            .map_err(|_| "无法更新重新归档的素材记录".to_string())?;
        if changed != 1 {
            return Err("原素材记录已不存在，无法完成重新归档".to_string());
        }
        asset_id
    } else {
        transaction
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed, rights_confirmed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9)",
                params![
                    source_item_id,
                    platform,
                    media_type,
                    relative_path,
                    source_url,
                    mime_type,
                    byte_size as i64,
                    sha256,
                    rights_confirmed_at
                ],
            )
            .map_err(|_| "无法登记素材库文件".to_string())?;
        transaction.last_insert_rowid()
    };

    transaction
        .execute(
            "UPDATE taobao_review_media
             SET status = 'saved', media_asset_id = ?1, error_code = NULL,
                 updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2",
            params![media_asset_id, media_id],
        )
        .map_err(|_| "无法关联评价媒体与素材文件".to_string())?;

    transaction
        .commit()
        .map_err(|_| "无法提交媒体归档事务".to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        claim_media_download, confirm_archived_asset_rights, confirm_media_rights, save_success,
        snapshot,
    };
    use crate::local_data::apply_migrations;
    use crate::taobao_item::TaobaoItem;
    use crate::taobao_reviews::{ReviewAppend, ReviewRecord, ReviewVideo, ReviewVideoList};
    use rusqlite::{Connection, params};
    use std::fs;
    use tempfile::tempdir;

    fn test_review(content: &str) -> ReviewRecord {
        ReviewRecord {
            item_id: Some("123".to_string()),
            sku_text: Some("蓝色 M".to_string()),
            review_word_content: Some(content.to_string()),
            user_nick: Some("测试买家".to_string()),
            head_pic_url: Some("https://avatar.example/buyer.jpg".to_string()),
            review_date: Some("2026-12-03".to_string()),
            review_pic_path_list: Some(vec!["https://img.alicdn.com/test.jpg".to_string()]),
            append: Some(ReviewAppend {
                appended_word_content: Some("追评".to_string()),
                interval_day: Some("7".to_string()),
                review_pic_path_list: None,
                video_list: None,
            }),
            video_list: Some(ReviewVideoList {
                video: Some(vec![ReviewVideo {
                    url: Some("https://video.alicdn.com/test.mp4".to_string()),
                    conver_url: Some("https://img.alicdn.com/cover.jpg".to_string()),
                    height: Some("720".to_string()),
                    width: Some("1280".to_string()),
                }]),
            }),
        }
    }

    #[test]
    fn fallback_sanitizer_drops_unknown_identity_fields_at_every_review_level() {
        let raw = r#"{
            "item_id": "123",
            "sku_text": 42,
            "review_word_content": "质量不错",
            "user_nick": "买家昵称",
            "head_pic_url": "https://avatar.example/buyer.jpg",
            "user_id": "private-user-id",
            "append": {
                "appended_word_content": "追评",
                "user_nick": "nested-buyer",
                "private_profile": "must-not-survive",
                "video_list": {
                    "video": [{
                        "url": "https://video.alicdn.com/review.mp4",
                        "user_id": "nested-user-id",
                        "private_token": "must-not-survive"
                    }],
                    "private_metadata": "must-not-survive"
                }
            },
            "video_list": {
                "video": [{
                    "url": "https://video.alicdn.com/main.mp4",
                    "avatar": "must-not-survive"
                }],
                "private_metadata": "must-not-survive"
            }
        }"#;

        let sanitized = super::sanitized_stored_review_json(raw).expect("sanitize legacy JSON");
        let value: serde_json::Value =
            serde_json::from_str(&sanitized).expect("valid sanitized JSON");
        assert!(value.get("user_nick").is_none());
        assert!(value.get("head_pic_url").is_none());
        assert!(value.get("user_id").is_none());
        assert!(value["append"].get("user_nick").is_none());
        assert!(value["append"].get("private_profile").is_none());
        assert!(
            value["append"]["video_list"]
                .get("private_metadata")
                .is_none()
        );
        assert!(
            value["append"]["video_list"]["video"][0]
                .get("user_id")
                .is_none()
        );
        assert!(
            value["append"]["video_list"]["video"][0]
                .get("private_token")
                .is_none()
        );
        assert!(value["video_list"].get("private_metadata").is_none());
        assert!(value["video_list"]["video"][0].get("avatar").is_none());
        assert_eq!(value["review_word_content"], "质量不错");
        assert!(value["sku_text"].is_null());
        assert_eq!(
            value["append"]["video_list"]["video"][0]["url"],
            "https://video.alicdn.com/review.mp4"
        );

        let malformed_nested = r#"{"item_id":"123","review_word_content":"safe text","append":"buyer=private","video_list":["private"]}"#;
        let sanitized_nested = super::sanitized_stored_review_json(malformed_nested)
            .expect("sanitize malformed nested values");
        let nested_value: serde_json::Value =
            serde_json::from_str(&sanitized_nested).expect("valid nested sanitized JSON");
        assert!(nested_value["append"].is_null());
        assert!(nested_value["video_list"].is_null());
    }

    #[test]
    fn deleting_review_history_removes_review_metadata_but_preserves_archived_files() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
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
                "INSERT INTO source_items(platform, external_id, source_url)
                 VALUES ('taobao', '123', 'https://item.taobao.com/item.htm?id=123')",
                [],
            )
            .expect("legacy duplicate source item");
        let duplicate_source_item_id = connection.last_insert_rowid();
        let mut review_id = None;
        for duplicate_id in [source_item_id, duplicate_source_item_id] {
            connection
                .execute(
                    "INSERT INTO taobao_review_queries
                     (source_item_id, status, returned_count, inserted_count)
                     VALUES (?1, 'success', 1, 1)",
                    [duplicate_id],
                )
                .expect("query history");
            connection
                .execute(
                    "INSERT INTO taobao_reviews
                     (source_item_id, review_fingerprint, user_nick, raw_json)
                     VALUES (?1, ?2, 'buyer', '{\"review_word_content\":\"review\"}')",
                    params![duplicate_id, format!("fingerprint-{duplicate_id}")],
                )
                .expect("review");
            if duplicate_id == source_item_id {
                review_id = Some(connection.last_insert_rowid());
            }
        }
        let review_id = review_id.expect("primary review ID");
        connection
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed)
                 VALUES (?1, 'taobao', 'image', 'assets/taobao/123/1-image.jpg',
                         'https://img.alicdn.com/1-image.jpg', 'image/jpeg', 7, ?2, 1)",
                params![source_item_id, "a".repeat(64)],
            )
            .expect("archived asset");
        let asset_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status, media_asset_id)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/1-image.jpg',
                         'saved', ?2)",
                params![review_id, asset_id],
            )
            .expect("review media");
        connection
            .execute(
                "INSERT INTO publish_jobs(platform, account_ref, status, media_asset_id)
                 VALUES ('douyin', 'local-test-account', 'queued', ?1)",
                [asset_id],
            )
            .expect("publishing history");
        drop(connection);

        let workspace = directory.path().join("workspace");
        let media_file = workspace.join("assets/taobao/123/1-image.jpg");
        fs::create_dir_all(media_file.parent().expect("media parent")).expect("media dir");
        fs::write(&media_file, b"image!").expect("archived file");

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        let summary =
            super::delete_review_history(directory.path(), &item).expect("delete review history");

        assert!(summary.source_item_found);
        assert_eq!(summary.deleted_reviews, 2);
        assert_eq!(summary.deleted_queries, 2);
        assert_eq!(summary.deleted_media_references, 1);
        assert_eq!(summary.preserved_assets, 1);
        assert!(media_file.exists(), "archived media file must be preserved");

        let connection = super::open_database(directory.path()).expect("reopen database");
        for table in [
            "source_items",
            "taobao_reviews",
            "taobao_review_queries",
            "taobao_review_media",
        ] {
            let count: i64 = connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("count remaining rows");
            assert_eq!(count, 0, "{table} should be cleared");
        }
        let (source_item_id, original_url): (Option<i64>, Option<String>) = connection
            .query_row(
                "SELECT source_item_id, original_url FROM media_assets WHERE id = ?1",
                [asset_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("preserved asset metadata");
        assert!(source_item_id.is_none());
        assert!(original_url.is_none());
        let linked_asset: Option<i64> = connection
            .query_row(
                "SELECT media_asset_id FROM publish_jobs WHERE account_ref = 'local-test-account'",
                [],
                |row| row.get(0),
            )
            .expect("preserved publishing reference");
        assert_eq!(linked_asset, Some(asset_id));

        let assets = super::list_archived_assets(directory.path(), 50).expect("asset list");
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].item_id, "");
        assert_eq!(assets[0].source_host, "未知来源");
    }

    #[test]
    fn deleting_review_history_refuses_an_active_download_without_mutating_data() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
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
                "INSERT INTO taobao_reviews(source_item_id, review_fingerprint, raw_json)
                 VALUES (?1, 'fingerprint', '{}')",
                [source_item_id],
            )
            .expect("review");
        let review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/a.jpg', 'downloading')",
                [review_id],
            )
            .expect("active media row");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        let error = super::delete_review_history(directory.path(), &item)
            .expect_err("active download must block deletion");
        assert!(error.contains("媒体下载任务"));
        let connection = super::open_database(directory.path()).expect("reopen database");
        let source_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM source_items", [], |row| row.get(0))
            .expect("source count");
        let review_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM taobao_reviews", [], |row| row.get(0))
            .expect("review count");
        assert_eq!(source_count, 1);
        assert_eq!(review_count, 1);
    }

    #[test]
    fn deleting_unknown_item_is_an_idempotent_noop() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        let summary =
            super::delete_review_history(directory.path(), &item).expect("no-op deletion");
        assert!(!summary.source_item_found);
        assert_eq!(summary.deleted_reviews, 0);
        assert_eq!(summary.deleted_queries, 0);
        assert_eq!(summary.deleted_media_references, 0);
        assert_eq!(summary.preserved_assets, 0);
    }

    #[test]
    fn lists_archived_assets_with_rights_unconfirmed_by_default() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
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
                "INSERT INTO taobao_reviews(source_item_id, review_fingerprint, raw_json)
                 VALUES (?1, 'legacy-review', '{}')",
                [source_item_id],
            )
            .expect("review");
        let review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed)
                 VALUES (?1, 'taobao', 'image', 'assets/taobao/123/a.jpg',
                         'https://img.alicdn.com/a.jpg', 'image/jpeg', 12, ?2, 0)",
                params![source_item_id, "a".repeat(64)],
            )
            .expect("media asset");
        let asset_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status, media_asset_id)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/a.jpg',
                         'saved', ?2)",
                params![review_id, asset_id],
            )
            .expect("linked review media");
        drop(connection);

        let assets = super::list_archived_assets(directory.path(), 50).expect("asset list");
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].item_id, "123");
        assert_eq!(assets[0].relative_path, "assets/taobao/123/a.jpg");
        assert!(!assets[0].rights_confirmed);
        assert_eq!(assets[0].source_host, "img.alicdn.com");
        assert_eq!(assets[0].media_role, "review_image");
        confirm_archived_asset_rights(directory.path(), assets[0].id)
            .expect("confirm legacy archived asset");
        let confirmed =
            super::list_archived_assets(directory.path(), 50).expect("confirmed assets");
        assert!(confirmed[0].rights_confirmed);
        let confirmed_media: i64 = Connection::open(&db)
            .expect("database")
            .query_row(
                "SELECT rights_confirmed FROM taobao_review_media WHERE media_asset_id = ?1",
                [assets[0].id],
                |row| row.get(0),
            )
            .expect("linked media rights state");
        assert_eq!(confirmed_media, 1);
    }

    #[test]
    fn snapshot_recovers_stale_downloads_so_the_ui_can_retry_them() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[test_review("interrupted")],
        )
        .expect("save review");

        let connection = Connection::open(&db).expect("database");
        connection
            .execute(
                "UPDATE taobao_review_media
                 SET status = 'downloading',
                     updated_at = datetime('now', '-11 minutes')
                 WHERE review_id = (
                     SELECT id FROM taobao_reviews
                     WHERE source_item_id = (
                         SELECT id FROM source_items
                         WHERE platform = 'taobao' AND external_id = '123'
                     )
                 )",
                [],
            )
            .expect("mark download stale");
        drop(connection);

        let snapshot = snapshot(directory.path(), &item).expect("snapshot");
        assert_eq!(snapshot.media.len(), 3);
        assert!(snapshot.media.iter().all(|media| {
            media.status == "failed"
                && media.error_code.as_deref() == Some("media_download_interrupted")
        }));
    }

    #[test]
    fn records_missing_archive_integrity_and_restores_media_to_retryable_state() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .expect("foreign keys");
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
                 (source_item_id, review_fingerprint, raw_json)
                 VALUES (?1, 'review-fingerprint', '{}')",
                [source_item_id],
            )
            .expect("review");
        let review_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed)
                 VALUES (?1, 'taobao', 'image', 'assets/taobao/123/7.jpg',
                         'https://img.alicdn.com/a.jpg', 'image/jpeg', 12, ?2, 0)",
                params![source_item_id, "a".repeat(64)],
            )
            .expect("asset");
        let asset_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO taobao_review_media
                 (review_id, media_role, media_kind, source_url, status, media_asset_id)
                 VALUES (?1, 'review_image', 'image', 'https://img.alicdn.com/a.jpg',
                         'saved', ?2)",
                params![review_id, asset_id],
            )
            .expect("review media");
        let media_id = connection.last_insert_rowid();
        drop(connection);

        super::mark_media_integrity_verified(directory.path(), asset_id)
            .expect("mark verified asset");
        let verified_assets =
            super::list_archived_assets(directory.path(), 20).expect("verified assets");
        assert_eq!(verified_assets[0].integrity_status, "verified");

        super::mark_media_integrity_failure(directory.path(), media_id, asset_id, "missing")
            .expect("mark missing asset");

        let assets = super::list_archived_assets(directory.path(), 20).expect("assets");
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].integrity_status, "missing");

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        let snapshot = snapshot(directory.path(), &item).expect("snapshot");
        assert_eq!(snapshot.media.len(), 1);
        assert_eq!(snapshot.media[0].status, "failed");
        assert_eq!(
            snapshot.media[0].error_code.as_deref(),
            Some("media_file_missing")
        );
    }

    #[test]
    fn retries_a_failed_archive_by_reusing_its_existing_asset_row() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[test_review("retry")],
        )
        .expect("save review");

        let connection = Connection::open(&db).expect("database");
        connection
            .execute(
                "INSERT INTO media_assets
                 (source_item_id, platform, media_type, relative_path, original_url,
                  mime_type, byte_size, sha256, rights_confirmed)
                 VALUES (
                   (SELECT id FROM source_items WHERE platform = 'taobao' AND external_id = '123'),
                   'taobao', 'image', 'assets/taobao/123/1-new.jpg',
                   'https://img.alicdn.com/test.jpg', 'image/jpeg', 12, ?1, 1
                 )",
                ["a".repeat(64)],
            )
            .expect("insert original asset");
        let asset_id = connection.last_insert_rowid();
        connection
            .execute(
                "UPDATE taobao_review_media
                 SET status = 'saved', media_asset_id = ?1
                 WHERE id = (SELECT MIN(id) FROM taobao_review_media)",
                [asset_id],
            )
            .expect("link original asset");
        let media_id: i64 = connection
            .query_row("SELECT MIN(id) FROM taobao_review_media", [], |row| {
                row.get(0)
            })
            .expect("media id");
        drop(connection);

        super::mark_media_integrity_failure(directory.path(), media_id, asset_id, "missing")
            .expect("mark missing asset");
        assert!(claim_media_download(directory.path(), media_id).is_err());
        confirm_media_rights(directory.path(), media_id).expect("reconfirm rights before retry");
        let claimed = claim_media_download(directory.path(), media_id).expect("claim retry");
        assert_eq!(claimed.status, "downloading");
        assert_eq!(
            claimed.relative_path.as_deref(),
            Some("assets/taobao/123/1-new.jpg")
        );

        super::finish_media_download(
            directory.path(),
            media_id,
            "assets/taobao/123/1-new.jpg",
            "image/jpeg",
            24,
            &"b".repeat(64),
        )
        .expect("finish retry");

        let connection = Connection::open(&db).expect("database");
        let (asset_count, linked_asset_id, rights_confirmed, integrity_status): (
            i64,
            i64,
            i64,
            String,
        ) = connection
            .query_row(
                "SELECT
                   (SELECT COUNT(*) FROM media_assets),
                   m.media_asset_id,
                   a.rights_confirmed,
                   a.integrity_status
                 FROM taobao_review_media m
                 JOIN media_assets a ON a.id = m.media_asset_id
                 WHERE m.id = ?1",
                [media_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("reloaded archive state");
        assert_eq!(asset_count, 1);
        assert_eq!(linked_asset_id, asset_id);
        assert_eq!(rights_confirmed, 1);
        assert_eq!(integrity_status, "pending");
        let snapshot = super::snapshot(directory.path(), &item).expect("snapshot");
        let retried_media = snapshot
            .media
            .iter()
            .find(|media| media.id == media_id)
            .expect("retried media row");
        assert_eq!(retried_media.status, "saved");
        assert!(retried_media.rights_confirmed);
        assert_eq!(
            retried_media.relative_path.as_deref(),
            Some("assets/taobao/123/1-new.jpg")
        );
    }

    #[test]
    fn media_download_requires_explicit_source_and_rights_confirmation() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[test_review("rights-gate")],
        )
        .expect("save review");

        let before = snapshot(directory.path(), &item).expect("snapshot before confirmation");
        let media = before.media.first().expect("media candidate");
        assert!(!media.rights_confirmed);
        assert!(media.source_host.ends_with("alicdn.com"));
        assert!(claim_media_download(directory.path(), media.id).is_err());

        confirm_media_rights(directory.path(), media.id).expect("confirm source and rights");
        let after = snapshot(directory.path(), &item).expect("snapshot after confirmation");
        let confirmed = after
            .media
            .iter()
            .find(|candidate| candidate.id == media.id)
            .expect("confirmed media");
        assert!(confirmed.rights_confirmed);

        let claimed = claim_media_download(directory.path(), media.id).expect("claim download");
        assert_eq!(claimed.status, "downloading");
        assert!(claimed.rights_confirmed);
    }

    #[test]
    fn saves_deduplicates_and_reloads_review_history_and_media() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        let first = save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[test_review("good")],
        )
        .expect("save first query");
        assert_eq!(first.returned_count, 1);
        assert_eq!(first.inserted_count, 1);
        assert_eq!(first.stored_count, 1);

        let second = save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[test_review("good")],
        )
        .expect("save duplicate query");
        assert_eq!(second.inserted_count, 0);
        assert_eq!(second.stored_count, 1);

        let snapshot = snapshot(directory.path(), &item).expect("snapshot");
        assert_eq!(snapshot.reviews.len(), 1);
        assert!(snapshot.reviews[0].user_nick.is_none());
        assert!(snapshot.reviews[0].head_pic_url.is_none());
        let (stored_nick, stored_json): (Option<String>, String) = Connection::open(&db)
            .expect("database")
            .query_row(
                "SELECT user_nick, raw_json FROM taobao_reviews LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("stored review");
        assert!(stored_nick.is_none());
        let stored_value: serde_json::Value =
            serde_json::from_str(&stored_json).expect("sanitized review JSON");
        assert!(stored_value.get("user_nick").is_none());
        assert!(stored_value.get("head_pic_url").is_none());
        assert_eq!(snapshot.history.len(), 2);
        assert_eq!(snapshot.media.len(), 3);
        assert_eq!(
            snapshot
                .media
                .iter()
                .filter(|m| m.media_kind == "image")
                .count(),
            2
        );
        assert_eq!(
            snapshot
                .media
                .iter()
                .filter(|m| m.media_kind == "video")
                .count(),
            1
        );
    }

    #[test]
    fn database_failure_during_archive_completion_rolls_back_and_remains_retryable() {
        let directory = tempdir().expect("app data directory");
        fs::create_dir_all(directory.path().join("database")).expect("database dir");
        let db = directory.path().join("database/workbench.sqlite");
        let mut connection = Connection::open(&db).expect("database");
        apply_migrations(&mut connection).expect("migrations");
        drop(connection);

        let item = TaobaoItem {
            item_id: "123".to_string(),
            platform: "taobao",
        };
        save_success(
            directory.path(),
            &item,
            "https://item.taobao.com/item.htm?id=123",
            &[test_review("database-failure")],
        )
        .expect("save review");

        let media_id: i64 = Connection::open(&db)
            .expect("database")
            .query_row("SELECT MIN(id) FROM taobao_review_media", [], |row| {
                row.get(0)
            })
            .expect("media id");

        confirm_media_rights(directory.path(), media_id).expect("confirm media rights");
        let claimed = claim_media_download(directory.path(), media_id).expect("claim download");
        assert_eq!(claimed.status, "downloading");

        let connection = Connection::open(&db).expect("database");
        connection
            .execute_batch(
                "CREATE TRIGGER reject_media_asset_insert
                 BEFORE INSERT ON media_assets
                 BEGIN
                   SELECT RAISE(ABORT, 'injected media asset write failure');
                 END;",
            )
            .expect("install failure-injection trigger");
        drop(connection);

        let result = super::finish_media_download(
            directory.path(),
            media_id,
            "assets/taobao/123/1-test.jpg",
            "image/jpeg",
            24,
            &"b".repeat(64),
        );
        assert!(
            result.is_err(),
            "injected database failure must abort archive completion"
        );

        let connection = Connection::open(&db).expect("database");
        let (status, asset_id, asset_count): (String, Option<i64>, i64) = connection
            .query_row(
                "SELECT status, media_asset_id,
                        (SELECT COUNT(*) FROM media_assets)
                 FROM taobao_review_media
                 WHERE id = ?1",
                [media_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read rolled-back state");
        assert_eq!(status, "downloading");
        assert!(
            asset_id.is_none(),
            "failed transaction must not link an asset"
        );
        assert_eq!(
            asset_count, 0,
            "failed transaction must not leave an asset row"
        );
        drop(connection);

        super::fail_media_download(
            directory.path(),
            media_id,
            false,
            "media_database_commit_failed",
        )
        .expect("mark failed archive as retryable");

        let connection = Connection::open(&db).expect("database");
        let (status, error_code, asset_id, asset_count): (
            String,
            Option<String>,
            Option<i64>,
            i64,
        ) = connection
            .query_row(
                "SELECT status, error_code, media_asset_id,
                        (SELECT COUNT(*) FROM media_assets)
                 FROM taobao_review_media
                 WHERE id = ?1",
                [media_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("read retryable state");
        assert_eq!(status, "failed");
        assert_eq!(error_code.as_deref(), Some("media_database_commit_failed"));
        assert!(asset_id.is_none());
        assert_eq!(asset_count, 0);
    }
}
