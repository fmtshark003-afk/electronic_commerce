use crate::cross_process_lock::{CrossProcessPermit, LockDomain};
use crate::file_store;
use crate::review_store;
use crate::taobao_reviews::TopQueryPermit;
use reqwest::header::CONTENT_TYPE;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::net::lookup_host;

const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const MAX_VIDEO_BYTES: usize = 60 * 1024 * 1024;
static MEDIA_MUTATION_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

pub(crate) struct MediaMutationPermit {
    _cross_process: CrossProcessPermit,
}

impl MediaMutationPermit {
    pub(crate) fn acquire(app_data_dir: &Path) -> Result<Self, String> {
        MEDIA_MUTATION_IN_FLIGHT
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| "已有媒体数据操作正在进行，请稍后重试".to_string())?;

        match CrossProcessPermit::acquire(app_data_dir, LockDomain::MediaMutation) {
            Ok(cross_process) => Ok(Self {
                _cross_process: cross_process,
            }),
            Err(error) => {
                MEDIA_MUTATION_IN_FLIGHT.store(false, Ordering::Release);
                Err(error)
            }
        }
    }

    /// Best-effort exclusive permit for task-list recovery. When another media
    /// operation is active, callers may still perform a read-only task query;
    /// they simply skip stale-row recovery until a later refresh.
    pub(crate) fn try_acquire(app_data_dir: &Path) -> Result<Option<Self>, String> {
        if MEDIA_MUTATION_IN_FLIGHT
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Ok(None);
        }

        match CrossProcessPermit::try_acquire(app_data_dir, LockDomain::MediaMutation) {
            Ok(Some(cross_process)) => Ok(Some(Self {
                _cross_process: cross_process,
            })),
            Ok(None) => {
                MEDIA_MUTATION_IN_FLIGHT.store(false, Ordering::Release);
                Ok(None)
            }
            Err(error) => {
                MEDIA_MUTATION_IN_FLIGHT.store(false, Ordering::Release);
                Err(error)
            }
        }
    }
}

impl Drop for MediaMutationPermit {
    fn drop(&mut self) {
        MEDIA_MUTATION_IN_FLIGHT.store(false, Ordering::Release);
    }
}

/// Deletes local review history only while no TOP query or media download
/// can recreate or mutate the same records.
pub fn delete_review_history(
    app_data_dir: &Path,
    item: &crate::taobao_item::TaobaoItem,
) -> Result<review_store::ReviewHistoryDeletionSummary, String> {
    let _query_permit = TopQueryPermit::acquire(app_data_dir)?;
    let _media_permit = MediaMutationPermit::acquire(app_data_dir)?;
    review_store::delete_review_history(app_data_dir, item)
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDownloadResult {
    pub media_id: i64,
    pub status: String,
    pub relative_path: Option<String>,
    pub byte_size: Option<usize>,
    pub sha256: Option<String>,
    pub message: String,
}

struct DownloadedMedia {
    bytes: Vec<u8>,
    mime_type: String,
    extension: &'static str,
}

fn allowed_media_host(host: &str) -> bool {
    const ALLOWED_SUFFIXES: &[&str] = &["alicdn.com", "taobaocdn.com", "tbcdn.cn"];
    ALLOWED_SUFFIXES
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
        || matches!(host, "cloud.video.taobao.com" | "video.taobao.com")
}

fn public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_broadcast()
        && !ip.is_multicast()
        && !ip.is_unspecified()
        && a != 0
        && !(a == 100 && (64..=127).contains(&b))
        && !(a == 192 && b == 0 && c == 0)
        && !(a == 192 && b == 0 && c == 2)
        && !(a == 192 && b == 88 && c == 99)
        && !(a == 198 && (18..=19).contains(&b))
        && !(a == 198 && b == 51 && c == 100)
        && !(a == 203 && b == 0 && c == 113)
        && a < 240
}

fn public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return public_ipv4(mapped);
    }
    let segments = ip.segments();
    let global_unicast = (segments[0] & 0xe000) == 0x2000;
    // IANA registers 2001::/23 as IETF protocol-assignment space and marks
    // the aggregate as not globally reachable by default. Although a few
    // more-specific allocations are globally reachable, a Taobao media CDN
    // should never need protocol-anycast/transition addresses, so reject the
    // whole aggregate conservatively rather than trying to maintain exceptions.
    let ietf_protocol_assignments = segments[0] == 0x2001 && segments[1] <= 0x01ff;
    let documentation = (segments[0] == 0x2001 && segments[1] == 0x0db8)
        || (segments[0] == 0x3fff && (segments[1] & 0xf000) == 0)
        || (segments[0] == 0x2001
            && ((segments[1] == 0x0002)
                || (segments[1] & 0xfff0) == 0x0010
                || (segments[1] & 0xfff0) == 0x0020
                || segments[1] == 0x0000))
        || segments[0] == 0x2002;
    global_unicast
        && !ietf_protocol_assignments
        && !documentation
        && !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !ip.is_unique_local()
        && !ip.is_unicast_link_local()
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_ipv4(ip),
        IpAddr::V6(ip) => public_ipv6(ip),
    }
}

async fn resolve_public_addresses(host: &str) -> Result<Vec<SocketAddr>, (bool, String)> {
    let resolved = tokio::time::timeout(Duration::from_secs(8), lookup_host((host, 443)))
        .await
        .map_err(|_| (false, "媒体域名 DNS 解析超时".to_string()))?
        .map_err(|_| (false, "媒体域名 DNS 解析失败".to_string()))?;
    let addresses = resolved.collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err((false, "媒体域名 DNS 没有返回地址".to_string()));
    }
    if addresses.iter().any(|address| !public_ip(address.ip())) {
        return Err((true, "媒体域名解析到非公网地址，已阻止下载".to_string()));
    }
    Ok(addresses
        .into_iter()
        .map(|address| SocketAddr::new(address.ip(), 0))
        .collect())
}

fn validate_media_url(raw_url: &str) -> Result<reqwest::Url, String> {
    if raw_url.len() > 4096 {
        return Err("媒体地址超过长度限制".to_string());
    }
    let url = reqwest::Url::parse(raw_url).map_err(|_| "媒体地址格式无效".to_string())?;
    if url.scheme() != "https"
        || url.username() != ""
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
        || url.fragment().is_some()
    {
        return Err("媒体地址必须是无凭证的 HTTPS 443 地址".to_string());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "媒体地址缺少主机名".to_string())?
        .to_ascii_lowercase();
    if !allowed_media_host(&host) {
        return Err("媒体地址域名不在淘宝官方 CDN 允许列表中".to_string());
    }
    Ok(url)
}

fn is_webp_payload(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP"
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

/// Reads at most max_bytes + 1 bytes and refuses files already known to be
/// larger than the limit. The extra byte detects growth while the file is read.
fn read_file_limited(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;

    let file = std::fs::File::open(path).map_err(|_| "无法读取本地素材文件".to_string())?;
    let metadata = file
        .metadata()
        .map_err(|_| "无法读取本地素材文件元数据".to_string())?;
    if !metadata.is_file() {
        return Err("本地素材目标不是普通文件".to_string());
    }
    if metadata.len() > max_bytes as u64 {
        return Ok(None);
    }

    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取本地素材文件".to_string())?;
    if bytes.len() > max_bytes {
        return Ok(None);
    }
    Ok(Some(bytes))
}

fn persist_or_reuse(
    workspace_root: &Path,
    relative_path: &str,
    bytes: &[u8],
    expected_sha256: &str,
) -> Result<(std::path::PathBuf, bool), String> {
    // Never persist or reuse bytes unless the caller's digest matches the payload.
    // This protects both the existing-file reuse path and the first-write path.
    if sha256_hex(bytes) != expected_sha256 {
        return Err("待归档素材的 SHA-256 与预期值不匹配".to_string());
    }

    use std::path::Component;

    if relative_path.trim().is_empty()
        || relative_path.contains('\\')
        || relative_path.contains(':')
    {
        return Err("素材路径必须是工作目录内的相对路径".to_string());
    }
    let relative = Path::new(relative_path);
    if relative.is_absolute()
        || !relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err("素材路径包含不允许的路径片段".to_string());
    }

    let root_metadata = std::fs::symlink_metadata(workspace_root)
        .map_err(|_| "无法检查素材保存目录".to_string())?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err("素材保存目录必须是普通文件夹".to_string());
    }
    let canonical_root =
        std::fs::canonicalize(workspace_root).map_err(|_| "无法解析素材保存目录".to_string())?;
    let target = canonical_root.join(relative);

    match std::fs::symlink_metadata(&target) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err("素材目标已存在但不是普通文件，拒绝覆盖".to_string());
            }
            let parent = target
                .parent()
                .ok_or_else(|| "素材目标目录无效".to_string())?;
            let canonical_parent = std::fs::canonicalize(parent)
                .map_err(|_| "无法解析已存在的素材目录".to_string())?;
            if !canonical_parent.starts_with(&canonical_root) {
                return Err("已存在的素材目标超出工作目录范围".to_string());
            }
            if read_file_limited(&target, bytes.len())?.is_some_and(|existing| {
                existing.len() == bytes.len() && sha256_hex(&existing) == expected_sha256
            }) {
                return Ok((target, false));
            }
            // The deterministic path can already exist with corrupted bytes.
            // Replace only this validated regular file, using a same-directory
            // temporary file and atomic rename; never follow symlinks.
            let repaired = file_store::atomic_replace(workspace_root, relative_path, bytes)?;
            Ok((repaired, false))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let saved = file_store::atomic_write(workspace_root, relative_path, bytes)?;
            Ok((saved, true))
        }
        Err(_) => Err("无法检查素材目标文件".to_string()),
    }
}

fn inspect_payload(
    media_kind: &str,
    mime_type: &str,
    bytes: &[u8],
) -> Result<&'static str, String> {
    let image = match mime_type {
        "image/jpeg" if bytes.starts_with(&[0xff, 0xd8, 0xff]) => Some("jpg"),
        "image/png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Some("png"),
        "image/webp" if is_webp_payload(bytes) => Some("webp"),
        "image/gif" if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => Some("gif"),
        "image/avif"
            if bytes.len() >= 12
                && &bytes[4..8] == b"ftyp"
                && (&bytes[8..12] == b"avif" || &bytes[8..12] == b"avis") =>
        {
            Some("avif")
        }
        _ => None,
    };

    let video = match mime_type {
        "video/mp4" if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" => Some("mp4"),
        "video/webm" if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) => Some("webm"),
        _ => None,
    };

    match media_kind {
        "image" => image.ok_or_else(|| "媒体内容不是受支持的真实图片格式".to_string()),
        "video" => video.ok_or_else(|| "媒体内容不是受支持的视频格式".to_string()),
        _ => Err("媒体类型无效".to_string()),
    }
}

async fn fetch_media(
    source_url: &str,
    media_kind: &str,
) -> Result<DownloadedMedia, (bool, String)> {
    let url = validate_media_url(source_url).map_err(|error| (true, error))?;
    let host = url
        .host_str()
        .ok_or_else(|| (true, "媒体地址缺少主机名".to_string()))?;
    let addresses = resolve_public_addresses(host).await?;

    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .timeout(Duration::from_secs(45))
        .connect_timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|_| (false, "无法初始化媒体下载客户端".to_string()))?;

    let mut response = client
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            "image/avif,image/webp,image/png,image/jpeg,image/gif,video/mp4,video/webm",
        )
        .send()
        .await
        .map_err(|_| (false, "媒体下载网络请求失败".to_string()))?;

    if response.status().is_redirection() {
        return Err((true, "媒体服务器返回重定向，已阻止跳转".to_string()));
    }
    if !response.status().is_success() {
        return Err((
            false,
            format!("媒体服务器返回 HTTP {}", response.status().as_u16()),
        ));
    }

    let mime_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .ok_or_else(|| (true, "媒体服务器未提供有效 Content-Type".to_string()))?;

    let limit = if media_kind == "video" {
        MAX_VIDEO_BYTES
    } else {
        MAX_IMAGE_BYTES
    };
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err((true, "媒体文件超过允许大小限制".to_string()));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| (false, "读取媒体文件失败".to_string()))?
    {
        if bytes.len() + chunk.len() > limit {
            return Err((true, "媒体文件超过允许大小限制".to_string()));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Err((false, "媒体文件为空".to_string()));
    }

    let extension =
        inspect_payload(media_kind, &mime_type, &bytes).map_err(|error| (true, error))?;
    Ok(DownloadedMedia {
        bytes,
        mime_type,
        extension,
    })
}

fn inspect_archived_file(
    workspace_root: &Path,
    relative_path: &str,
    expected_size: i64,
    expected_sha256: &str,
) -> Result<Option<&'static str>, String> {
    use std::path::Component;

    if relative_path.trim().is_empty()
        || relative_path.contains('\\')
        || relative_path.contains(':')
    {
        return Ok(Some("corrupt"));
    }
    let relative = Path::new(relative_path);
    if relative.is_absolute()
        || !relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Ok(Some("corrupt"));
    }

    let root_metadata = std::fs::symlink_metadata(workspace_root)
        .map_err(|_| "无法检查素材保存目录".to_string())?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err("素材保存目录必须是普通文件夹".to_string());
    }
    let root = std::fs::canonicalize(workspace_root)
        .map_err(|_| "无法解析素材保存目录以检查归档文件".to_string())?;
    let mut current = root.clone();
    for (index, component) in relative.components().enumerate() {
        let Component::Normal(name) = component else {
            return Ok(Some("corrupt"));
        };
        current.push(name);
        let metadata = match std::fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Some("missing"));
            }
            Err(_) => return Err("无法读取归档文件元数据".to_string()),
        };
        if metadata.file_type().is_symlink()
            || (index + 1 < relative.components().count() && !metadata.is_dir())
            || (index + 1 == relative.components().count() && !metadata.is_file())
        {
            return Ok(Some("corrupt"));
        }
    }

    let canonical_file =
        std::fs::canonicalize(&current).map_err(|_| "无法解析归档文件路径".to_string())?;
    if !canonical_file.starts_with(&root) {
        return Ok(Some("corrupt"));
    }

    let metadata =
        std::fs::metadata(&canonical_file).map_err(|_| "无法读取归档文件元数据".to_string())?;
    if expected_size < 0 || metadata.len() != expected_size as u64 {
        return Ok(Some("corrupt"));
    }
    if metadata.len() > MAX_VIDEO_BYTES as u64 {
        return Ok(Some("corrupt"));
    }
    let Some(bytes) = read_file_limited(&canonical_file, MAX_VIDEO_BYTES)? else {
        return Ok(Some("corrupt"));
    };
    if bytes.len() as i64 != expected_size || sha256_hex(&bytes) != expected_sha256 {
        return Ok(Some("corrupt"));
    }
    Ok(None)
}

pub(crate) fn reconcile_archived_media(
    app_data_dir: &Path,
    workspace_dir: &Path,
    item_id: Option<&str>,
    platform: Option<&str>,
    _permit: &MediaMutationPermit,
) -> Result<usize, String> {
    const MAX_SCAN_BYTES_PER_CALL: u64 = 100 * 1024 * 1024;
    let records = review_store::list_saved_media_for_integrity(app_data_dir, item_id, platform)?;
    let mut scanned_bytes = 0_u64;
    let mut failed = 0;
    for record in records {
        let file_size = u64::try_from(record.byte_size).unwrap_or(u64::MAX);
        if file_size > MAX_VIDEO_BYTES as u64 {
            review_store::mark_media_integrity_failure(
                app_data_dir,
                record.media_id,
                record.asset_id,
                "corrupt",
            )?;
            failed += 1;
            continue;
        }
        if scanned_bytes.saturating_add(file_size) > MAX_SCAN_BYTES_PER_CALL {
            continue;
        }
        scanned_bytes = scanned_bytes.saturating_add(file_size);
        if let Some(integrity_status) = inspect_archived_file(
            workspace_dir,
            &record.relative_path,
            record.byte_size,
            &record.sha256,
        )? {
            review_store::mark_media_integrity_failure(
                app_data_dir,
                record.media_id,
                record.asset_id,
                integrity_status,
            )?;
            failed += 1;
        } else {
            review_store::mark_media_integrity_verified(app_data_dir, record.asset_id)?;
        }
    }
    Ok(failed)
}

pub fn confirm_review_media_rights(app_data_dir: &Path, media_id: i64) -> Result<(), String> {
    let _permit = MediaMutationPermit::acquire(app_data_dir)?;
    review_store::confirm_media_rights(app_data_dir, media_id)
}

pub fn confirm_archived_asset_rights(app_data_dir: &Path, asset_id: i64) -> Result<(), String> {
    let _permit = MediaMutationPermit::acquire(app_data_dir)?;
    review_store::confirm_archived_asset_rights(app_data_dir, asset_id)
}

pub(crate) async fn download_review_media(
    app_data_dir: &Path,
    workspace_dir: &Path,
    media_id: i64,
    _permit: &MediaMutationPermit,
) -> Result<MediaDownloadResult, String> {
    // The caller holds the permit from before reading the current workspace
    // path until the archive file and its database row are fully committed.
    let source = review_store::claim_media_download(app_data_dir, media_id)?;
    if source.status == "saved" {
        return Ok(MediaDownloadResult {
            media_id,
            status: "saved".to_string(),
            relative_path: source.relative_path,
            byte_size: None,
            sha256: None,
            message: "该媒体已经归档，无需重复下载".to_string(),
        });
    }

    let downloaded = match fetch_media(&source.source_url, &source.media_kind).await {
        Ok(media) => media,
        Err((blocked, message)) => {
            let error_code = if blocked {
                "media_policy_blocked"
            } else {
                "media_download_failed"
            };
            let _ = review_store::fail_media_download(app_data_dir, media_id, blocked, error_code);
            return Err(message);
        }
    };

    let sha256 = sha256_hex(&downloaded.bytes);
    let relative_path = format!(
        "assets/taobao/{}/{}-{}.{}",
        source.item_id,
        media_id,
        &sha256[..16],
        downloaded.extension
    );

    let (saved_path, created_file) =
        match persist_or_reuse(workspace_dir, &relative_path, &downloaded.bytes, &sha256) {
            Ok(result) => result,
            Err(error) => {
                let _ = review_store::fail_media_download(
                    app_data_dir,
                    media_id,
                    false,
                    "media_local_write_failed",
                );
                return Err(error);
            }
        };

    if let Err(error) = review_store::finish_media_download(
        app_data_dir,
        media_id,
        &relative_path,
        &downloaded.mime_type,
        downloaded.bytes.len(),
        &sha256,
    ) {
        if created_file {
            let _ = std::fs::remove_file(&saved_path);
        }
        let _ = review_store::fail_media_download(
            app_data_dir,
            media_id,
            false,
            "media_database_commit_failed",
        );
        return Err(error);
    }

    Ok(MediaDownloadResult {
        media_id,
        status: "saved".to_string(),
        relative_path: Some(relative_path),
        byte_size: Some(downloaded.bytes.len()),
        sha256: Some(sha256),
        message: "媒体已安全下载并归档到本地素材目录".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        MediaMutationPermit, allowed_media_host, delete_review_history, inspect_payload,
        persist_or_reuse, public_ip, sha256_hex, validate_media_url,
    };
    use crate::file_store;
    use crate::review_store::{
        claim_media_download, confirm_media_rights, fail_media_download, save_success,
    };
    use crate::taobao_item::TaobaoItem;
    use crate::taobao_reviews::{ReviewAppend, ReviewRecord, TopQueryPermit};
    use rusqlite::Connection;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::process::Command;
    use tempfile::tempdir;

    static PERMIT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn deletion_fixture() -> (tempfile::TempDir, TaobaoItem, i64) {
        let app_data = tempdir().expect("app data directory");
        std::fs::create_dir_all(app_data.path().join("database")).expect("database directory");
        let mut connection = Connection::open(app_data.path().join("database/workbench.sqlite"))
            .expect("open fixture database");
        crate::local_data::apply_migrations(&mut connection).expect("apply schema");
        drop(connection);

        let item = TaobaoItem {
            item_id: "987654321".to_string(),
            platform: "taobao",
        };
        let review = ReviewRecord {
            item_id: Some(item.item_id.clone()),
            sku_text: Some("蓝色 M".to_string()),
            review_word_content: Some("跨进程删除竞态测试".to_string()),
            user_nick: Some("fixture buyer".to_string()),
            head_pic_url: Some("https://avatar.example/fixture.jpg".to_string()),
            review_date: Some("2026-12-04".to_string()),
            review_pic_path_list: Some(vec!["https://img.alicdn.com/fixture.jpg".to_string()]),
            append: Some(ReviewAppend {
                appended_word_content: Some("追评".to_string()),
                interval_day: Some("7".to_string()),
                review_pic_path_list: None,
                video_list: None,
            }),
            video_list: None,
        };
        save_success(
            app_data.path(),
            &item,
            "https://item.taobao.com/item.htm?id=987654321",
            &[review],
        )
        .expect("save fixture review");

        let media_id: i64 = Connection::open(app_data.path().join("database/workbench.sqlite"))
            .expect("open fixture database")
            .query_row("SELECT id FROM taobao_review_media LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("fixture media row");
        (app_data, item, media_id)
    }

    fn spawn_permit_holder(
        test_name: &str,
        directory: &std::path::Path,
        domain: &str,
    ) -> std::process::Child {
        let signal = directory.join(format!("{domain}-held"));
        let executable = std::env::current_exe().expect("test executable");
        Command::new(executable)
            .args(["--exact", test_name, "--nocapture"])
            .env("ECW_BUSINESS_PERMIT_CHILD_DIR", directory)
            .env("ECW_BUSINESS_PERMIT_CHILD_SIGNAL", &signal)
            .env("ECW_BUSINESS_PERMIT_CHILD_DOMAIN", domain)
            .spawn()
            .expect("spawn permit-holder process")
    }

    fn wait_for_permit_holder(child: &mut std::process::Child, signal: &std::path::Path) {
        for _ in 0..300 {
            if signal.exists() {
                return;
            }
            if let Some(status) = child.try_wait().expect("poll child process") {
                panic!("permit-holder process exited before acquiring lock: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("permit-holder process did not acquire lock");
    }

    #[test]
    fn delete_history_cannot_race_a_live_top_query_in_another_process() {
        let _guard = PERMIT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        const TEST_NAME: &str =
            "taobao_media::tests::delete_history_cannot_race_a_live_top_query_in_another_process";
        if let Some(path) = std::env::var_os("ECW_BUSINESS_PERMIT_CHILD_DIR") {
            let directory = std::path::PathBuf::from(path);
            let _permit =
                TopQueryPermit::acquire(&directory).expect("child acquires TOP query permit");
            let signal =
                std::env::var_os("ECW_BUSINESS_PERMIT_CHILD_SIGNAL").expect("child signal");
            std::fs::write(signal, b"held").expect("signal permit held");
            std::thread::sleep(std::time::Duration::from_millis(900));
            return;
        }

        let (app_data, item, _) = deletion_fixture();
        let mut child = spawn_permit_holder(TEST_NAME, app_data.path(), "top-query");
        wait_for_permit_holder(&mut child, &app_data.path().join("top-query-held"));

        let error = delete_review_history(app_data.path(), &item)
            .expect_err("history deletion must not race a live TOP query");
        assert!(
            error.contains("已有淘宝评价查询正在进行，请稍后重试")
                || error.contains("另一个应用进程正在查询或清除淘宝评价数据，请稍后重试"),
            "expected a valid TOP-query conflict from either in-process or cross-process guard, got: {error}"
        );
        let counts: (i64, i64) =
            Connection::open(app_data.path().join("database/workbench.sqlite"))
                .expect("open fixture database")
                .query_row(
                    "SELECT (SELECT COUNT(*) FROM taobao_reviews),
                        (SELECT COUNT(*) FROM taobao_review_queries)",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("read unchanged history counts");
        assert_eq!(counts, (1, 1), "blocked deletion must not mutate history");

        let status = child.wait().expect("wait for TOP query process");
        assert!(status.success(), "TOP query holder failed: {status}");
        let deleted = delete_review_history(app_data.path(), &item)
            .expect("history deletion succeeds after TOP query releases permit");
        assert_eq!(deleted.deleted_reviews, 1);
        assert_eq!(deleted.deleted_queries, 1);
    }

    #[test]
    fn delete_history_cannot_race_a_live_media_download_in_another_process() {
        let _guard = PERMIT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        const TEST_NAME: &str = "taobao_media::tests::delete_history_cannot_race_a_live_media_download_in_another_process";
        if let Some(path) = std::env::var_os("ECW_BUSINESS_PERMIT_CHILD_DIR") {
            let directory = std::path::PathBuf::from(path);
            let _permit = MediaMutationPermit::acquire(&directory)
                .expect("child acquires media mutation permit");
            let signal =
                std::env::var_os("ECW_BUSINESS_PERMIT_CHILD_SIGNAL").expect("child signal");
            std::fs::write(signal, b"held").expect("signal permit held");
            std::thread::sleep(std::time::Duration::from_millis(900));
            return;
        }

        let (app_data, item, media_id) = deletion_fixture();
        confirm_media_rights(app_data.path(), media_id).expect("confirm fixture media rights");
        claim_media_download(app_data.path(), media_id).expect("claim fixture download");

        let mut child = spawn_permit_holder(TEST_NAME, app_data.path(), "media");
        wait_for_permit_holder(&mut child, &app_data.path().join("media-held"));

        let recovery_permit = MediaMutationPermit::try_acquire(app_data.path())
            .expect("best-effort media permit check");
        assert!(
            recovery_permit.is_none(),
            "task listing must not acquire recovery permission while another process downloads"
        );
        let task_page = crate::review_store::list_collection_tasks(
            app_data.path(),
            "all",
            Some("taobao"),
            Some(&item.item_id),
            20,
            0,
        )
        .expect("read collection tasks while media download lock is held");
        assert!(
            task_page
                .tasks
                .iter()
                .any(|task| task.status == "downloading"),
            "read-only task listing must preserve and expose the live download state"
        );

        let error = delete_review_history(app_data.path(), &item)
            .expect_err("history deletion must not race a live media download process");
        assert!(error.contains("另一个应用进程正在处理媒体"));
        let status = child.wait().expect("wait for media process");
        assert!(status.success(), "media permit holder failed: {status}");

        // Once the OS lock is released, the service-level guard must still
        // reject deletion because the DB records an active download lease.
        let error = delete_review_history(app_data.path(), &item)
            .expect_err("active downloading row must prevent history deletion");
        assert!(error.contains("仍有媒体下载任务"));
        let remaining: i64 = Connection::open(app_data.path().join("database/workbench.sqlite"))
            .expect("open fixture database")
            .query_row("SELECT COUNT(*) FROM taobao_reviews", [], |row| row.get(0))
            .expect("read preserved review");
        assert_eq!(remaining, 1, "blocked deletion must preserve review data");

        fail_media_download(app_data.path(), media_id, false, "test_download_finished")
            .expect("finish simulated download lease");
        let deleted = delete_review_history(app_data.path(), &item)
            .expect("history deletion succeeds after download ends");
        assert_eq!(deleted.deleted_reviews, 1);
        assert_eq!(deleted.deleted_media_references, 1);
    }

    #[test]
    fn media_permit_serializes_operations_and_supports_best_effort_listing() {
        let _guard = PERMIT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let directory = tempdir().expect("app data directory");
        std::fs::create_dir_all(directory.path().join("database")).expect("database directory");
        let first = MediaMutationPermit::acquire(directory.path()).expect("first media permit");

        assert!(MediaMutationPermit::acquire(directory.path()).is_err());
        assert!(
            MediaMutationPermit::try_acquire(directory.path())
                .expect("best-effort permit while busy")
                .is_none(),
            "task listing must be able to continue without the mutation permit"
        );

        drop(first);
        assert!(MediaMutationPermit::acquire(directory.path()).is_ok());
        assert!(
            MediaMutationPermit::try_acquire(directory.path())
                .expect("best-effort permit after completion")
                .is_some(),
            "stale task recovery should acquire the permit once media work finishes"
        );
    }

    #[test]
    fn only_allows_known_taobao_cdn_hosts() {
        assert!(allowed_media_host("img.alicdn.com"));
        assert!(allowed_media_host("video.alicdn.com"));
        assert!(allowed_media_host("sub.tbcdn.cn"));
        assert!(!allowed_media_host("example.com"));
        assert!(!allowed_media_host("alicdn.com.evil.example"));
    }

    #[test]
    fn rejects_unsafe_media_url_shapes() {
        for url in [
            "http://img.alicdn.com/a.jpg",
            "https://user@img.alicdn.com/a.jpg",
            "https://img.alicdn.com:8443/a.jpg",
            "https://127.0.0.1/a.jpg",
            "https://example.com/a.jpg",
        ] {
            assert!(validate_media_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn blocks_private_and_reserved_ip_ranges() {
        for ip in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            IpAddr::V6("fc00::1".parse().unwrap()),
            IpAddr::V6("fe80::1".parse().unwrap()),
            IpAddr::V6("2001:db8::1".parse().unwrap()),
            IpAddr::V6("3fff::1".parse().unwrap()),
            IpAddr::V6("2001:2::1".parse().unwrap()),
            IpAddr::V6("2002:7f00:1::1".parse().unwrap()),
            IpAddr::V6("2001::1".parse().unwrap()),
            // The entire IANA 2001::/23 IETF protocol-assignment aggregate
            // is rejected, not just the 2001:0::/32 Teredo sub-prefix.
            IpAddr::V6("2001:100::1".parse().unwrap()),
            IpAddr::V6("2001:1ff::1".parse().unwrap()),
            IpAddr::V6("2001:1::dead".parse().unwrap()),
        ] {
            assert!(!public_ip(ip), "{ip}");
        }
    }

    #[test]
    fn accepts_global_unicast_addresses() {
        assert!(public_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        assert!(public_ip(IpAddr::V6(
            "2606:4700:4700::1111".parse().unwrap()
        )));
    }

    #[test]
    fn reuses_only_existing_files_with_matching_hashes() {
        let workspace = tempdir().expect("workspace");
        let bytes = b"verified-media";
        let hash = sha256_hex(bytes);
        let relative = "assets/taobao/123/7-file.bin";
        let first = file_store::atomic_write(workspace.path(), relative, bytes)
            .expect("initial atomic write");
        let (reused, created) =
            persist_or_reuse(workspace.path(), relative, bytes, &hash).expect("reuse");
        assert!(!created);
        assert_eq!(first, reused);
        assert!(persist_or_reuse(workspace.path(), relative, b"tampered", &hash).is_err());

        let missing_relative = "assets/taobao/123/8-new-file.bin";
        assert!(persist_or_reuse(workspace.path(), missing_relative, b"tampered", &hash).is_err());
        assert!(!workspace.path().join(missing_relative).exists());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_to_reuse_a_file_reached_through_a_symlinked_parent() {
        use std::os::unix::fs::symlink;

        let workspace = tempdir().expect("workspace");
        let outside = tempdir().expect("outside");
        symlink(outside.path(), workspace.path().join("assets")).expect("symlink");
        let bytes = b"verified-media";
        let hash = sha256_hex(bytes);
        assert!(
            persist_or_reuse(workspace.path(), "assets/taobao/123/7.bin", bytes, &hash).is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_to_reuse_an_existing_file_through_a_symlinked_workspace_root() {
        use std::os::unix::fs::symlink;

        let parent = tempdir().expect("temporary parent");
        let outside = tempdir().expect("outside workspace");
        let root_link = parent.path().join("workspace-link");
        symlink(outside.path(), &root_link).expect("create workspace symlink");
        let relative = "assets/taobao/123/7-file.bin";
        std::fs::create_dir_all(outside.path().join("assets/taobao/123"))
            .expect("create outside asset directory");
        let bytes = b"verified-media";
        std::fs::write(outside.path().join(relative), bytes).expect("write outside asset");
        let hash = sha256_hex(bytes);

        assert!(persist_or_reuse(&root_link, relative, bytes, &hash).is_err());
    }

    #[test]
    fn rejects_unsafe_relative_archive_paths_before_reuse() {
        let workspace = tempdir().expect("workspace");
        let bytes = b"verified-media";
        let hash = sha256_hex(bytes);
        for path in [
            "../outside.bin",
            "/tmp/outside.bin",
            "assets/../../outside.bin",
        ] {
            assert!(
                persist_or_reuse(workspace.path(), path, bytes, &hash).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn replaces_oversized_existing_archive_without_unbounded_read() {
        let workspace = tempdir().expect("workspace");
        let expected = b"verified-media";
        let hash = sha256_hex(expected);
        let relative = "assets/taobao/123/7-file.bin";
        let target = workspace.path().join(relative);
        std::fs::create_dir_all(target.parent().expect("target parent"))
            .expect("create archive directory");
        let oversized = std::fs::File::create(&target).expect("create oversized sparse file");
        oversized
            .set_len(super::MAX_VIDEO_BYTES as u64 + 1)
            .expect("extend sparse file beyond media limit");
        drop(oversized);

        let (repaired, created) = persist_or_reuse(workspace.path(), relative, expected, &hash)
            .expect("replace oversized existing archive");
        assert!(!created);
        assert_eq!(
            std::fs::read(repaired).expect("read repaired archive"),
            expected
        );
    }

    #[test]
    fn limited_reader_rejects_oversized_files_before_loading_them() {
        let workspace = tempdir().expect("workspace");
        let path = workspace.path().join("oversized.bin");
        let file = std::fs::File::create(&path).expect("create sparse file");
        file.set_len(super::MAX_VIDEO_BYTES as u64 + 1)
            .expect("extend sparse file");
        drop(file);

        assert!(
            super::read_file_limited(&path, super::MAX_VIDEO_BYTES)
                .expect("bounded file read")
                .is_none()
        );
    }

    #[test]
    fn repairs_a_corrupted_archive_at_its_deterministic_path() {
        let workspace = tempdir().expect("workspace");
        let expected = b"verified-media";
        let hash = sha256_hex(expected);
        let relative = "assets/taobao/123/7-file.bin";
        file_store::atomic_write(workspace.path(), relative, b"corrupted-media")
            .expect("write corrupted file");

        let (repaired_path, created) =
            persist_or_reuse(workspace.path(), relative, expected, &hash)
                .expect("repair corrupted file");
        assert!(!created);
        assert_eq!(
            std::fs::read(&repaired_path).expect("read repaired file"),
            expected
        );
        assert_eq!(
            super::inspect_archived_file(workspace.path(), relative, expected.len() as i64, &hash)
                .expect("verify repaired file"),
            None
        );
    }

    #[test]
    fn detects_missing_and_modified_archived_files() {
        let workspace = tempdir().expect("workspace");
        let bytes = b"verified-media";
        let hash = sha256_hex(bytes);
        let relative = "assets/taobao/123/7-file.bin";
        file_store::atomic_write(workspace.path(), relative, bytes).expect("write file");

        assert_eq!(
            super::inspect_archived_file(workspace.path(), relative, bytes.len() as i64, &hash)
                .expect("verify intact file"),
            None
        );
        assert_eq!(
            super::inspect_archived_file(
                workspace.path(),
                relative,
                (bytes.len() + 1) as i64,
                &hash
            )
            .expect("detect size mismatch"),
            Some("corrupt")
        );

        std::fs::write(workspace.path().join(relative), b"modified-media")
            .expect("modify archived file");
        assert_eq!(
            super::inspect_archived_file(workspace.path(), relative, bytes.len() as i64, &hash)
                .expect("detect hash mismatch"),
            Some("corrupt")
        );
        std::fs::remove_file(workspace.path().join(relative)).expect("remove archived file");
        assert_eq!(
            super::inspect_archived_file(workspace.path(), relative, bytes.len() as i64, &hash)
                .expect("detect missing file"),
            Some("missing")
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_archived_files_reached_through_symlinked_directories() {
        use std::os::unix::fs::symlink;

        let workspace = tempdir().expect("workspace");
        let outside = tempdir().expect("outside");
        std::fs::write(outside.path().join("file.bin"), b"verified-media").expect("write outside");
        symlink(outside.path(), workspace.path().join("assets")).expect("symlink assets");
        let hash = sha256_hex(b"verified-media");
        assert_eq!(
            super::inspect_archived_file(
                workspace.path(),
                "assets/file.bin",
                b"verified-media".len() as i64,
                &hash
            )
            .expect("inspect symlink path"),
            Some("corrupt")
        );
    }

    #[test]
    fn validates_image_and_video_magic_bytes() {
        assert_eq!(
            inspect_payload("image", "image/png", b"\x89PNG\r\n\x1a\nmore").unwrap(),
            "png"
        );
        assert_eq!(
            inspect_payload("image", "image/jpeg", &[0xff, 0xd8, 0xff, 0x00]).unwrap(),
            "jpg"
        );
        assert_eq!(
            inspect_payload("video", "video/mp4", b"\x00\x00\x00\x18ftypisom").unwrap(),
            "mp4"
        );
        assert!(inspect_payload("image", "image/svg+xml", b"<svg/>").is_err());
    }

    #[test]
    fn media_mutation_permit_blocks_a_second_process_and_recovers_after_exit() {
        let _guard = PERMIT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        const CHILD_DIR: &str = "ECW_MEDIA_MUTATION_CHILD_APP_DATA";
        const CHILD_SIGNAL: &str = "ECW_MEDIA_MUTATION_CHILD_SIGNAL";
        if let Some(path) = std::env::var_os(CHILD_DIR) {
            let _permit = MediaMutationPermit::acquire(std::path::Path::new(&path))
                .expect("child process acquires media mutation permit");
            let signal = std::env::var_os(CHILD_SIGNAL).expect("child signal path");
            std::fs::write(signal, b"media-mutation-held")
                .expect("signal held media mutation permit");
            std::thread::sleep(std::time::Duration::from_millis(700));
            return;
        }

        let directory = tempdir().expect("shared app data directory");
        std::fs::create_dir_all(directory.path().join("database"))
            .expect("create shared database directory");
        let signal = directory.path().join("media-mutation-held");
        let executable = std::env::current_exe().expect("test executable");
        let mut child = std::process::Command::new(executable)
            .args([
                "--exact",
                "taobao_media::tests::media_mutation_permit_blocks_a_second_process_and_recovers_after_exit",
                "--nocapture",
            ])
            .env(CHILD_DIR, directory.path())
            .env(CHILD_SIGNAL, &signal)
            .spawn()
            .expect("spawn second application process");

        let mut acquired = false;
        for _ in 0..200 {
            if signal.exists() {
                acquired = true;
                break;
            }
            if let Some(status) = child.try_wait().expect("poll child process") {
                panic!("child exited before acquiring media mutation permit: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            acquired,
            "child process did not acquire media mutation permit"
        );

        assert!(
            MediaMutationPermit::acquire(directory.path()).is_err(),
            "a second process must not mutate media while the first holds the permit"
        );
        assert!(
            MediaMutationPermit::try_acquire(directory.path())
                .expect("best-effort media permit while another process is active")
                .is_none(),
            "read-only task listing must skip stale recovery while media is busy"
        );

        let status = child.wait().expect("wait for child media process");
        assert!(status.success(), "child media process failed: {status}");
        let recovered = MediaMutationPermit::acquire(directory.path())
            .expect("media mutation permit must be available after child exits");
        drop(recovered);
    }
}
