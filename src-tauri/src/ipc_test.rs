use crate::local_data;
use crate::review_store;
use crate::taobao_item::TaobaoItem;
use crate::taobao_media::MediaMutationPermit;
use crate::taobao_reviews::{ReviewRecord, TopQueryPermit};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const TEST_ITEM_ID: &str = "987654321012345";

enum HeldPermit {
    Query(TopQueryPermit),
    Media(MediaMutationPermit),
}

static HELD_PERMIT: OnceLock<Mutex<Option<HeldPermit>>> = OnceLock::new();

fn held_permit() -> &'static Mutex<Option<HeldPermit>> {
    HELD_PERMIT.get_or_init(|| Mutex::new(None))
}

fn role() -> Result<String, String> {
    let role =
        std::env::var("ECW_IPC_TEST_ROLE").map_err(|_| "缺少 IPC 测试进程角色".to_string())?;
    if matches!(role.as_str(), "controller" | "worker") {
        Ok(role)
    } else {
        Err("IPC 测试进程角色无效".to_string())
    }
}

fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|_| "无法确定隔离 IPC 测试数据目录".to_string())
}

fn result_dir() -> Result<PathBuf, String> {
    let path = std::env::var_os("ECW_IPC_TEST_RESULT_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "缺少 IPC 测试结果目录".to_string())?;
    let metadata = std::fs::metadata(&path).map_err(|_| "IPC 测试结果目录不可用".to_string())?;
    if !metadata.is_dir() {
        return Err("IPC 测试结果路径不是文件夹".to_string());
    }
    Ok(path)
}

fn sync_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let path = app_data_dir(app)?.join("ipc-test-sync");
    std::fs::create_dir_all(&path).map_err(|_| "无法创建 IPC 测试同步目录".to_string())?;
    Ok(path)
}

fn allowed_marker(marker: &str) -> bool {
    matches!(
        marker,
        "fixture-ready"
            | "query-lock-held"
            | "query-attempt-done"
            | "query-lock-released"
            | "query-released-observed"
            | "media-lock-held"
            | "media-attempt-done"
            | "media-lock-released"
            | "worker-final-done"
            | "crash-lock-held"
            | "crash-kill-requested"
            | "crash-owner-killed"
    )
}

fn marker_path(app: &AppHandle, marker: &str) -> Result<PathBuf, String> {
    if !allowed_marker(marker) {
        return Err("IPC 测试同步标记无效".to_string());
    }
    Ok(sync_dir(app)?.join(marker))
}

fn write_marker(app: &AppHandle, marker: &str) -> Result<(), String> {
    let path = marker_path(app, marker)?;
    std::fs::write(path, b"ok").map_err(|_| "无法写入 IPC 测试同步标记".to_string())
}

fn write_report(path: &Path, report: &Value) -> Result<(), String> {
    let bytes =
        serde_json::to_vec_pretty(report).map_err(|_| "无法序列化 IPC 测试结果".to_string())?;
    if bytes.len() > 256 * 1024 {
        return Err("IPC 测试结果超过 256 KiB 限制".to_string());
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, bytes).map_err(|_| "无法写入 IPC 测试结果".to_string())?;
    std::fs::rename(&temporary, path).map_err(|_| "无法提交 IPC 测试结果".to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcTestBootstrap {
    pub role: String,
    pub app_data_dir: String,
    pub schema_version: i64,
}

#[derive(Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcTestFixture {
    pub item_id: String,
    pub item_input: String,
    pub workspace_dir: String,
}

#[tauri::command]
pub fn ipc_test_bootstrap(app: AppHandle) -> Result<IpcTestBootstrap, String> {
    let role = role()?;
    let local = local_data::initialize(&app)?;
    let result_dir = result_dir()?;
    std::fs::write(
        result_dir.join("app-data-dir.txt"),
        local.app_data_dir.as_bytes(),
    )
    .map_err(|_| "无法记录隔离 IPC 测试数据目录".to_string())?;

    Ok(IpcTestBootstrap {
        role,
        app_data_dir: local.app_data_dir,
        schema_version: local.schema_version,
    })
}

#[tauri::command]
pub fn ipc_test_prepare(app: AppHandle) -> Result<IpcTestFixture, String> {
    if role()? != "controller" {
        return Err("只有控制进程可以准备 IPC 测试数据".to_string());
    }

    let local = local_data::initialize(&app)?;
    if local.schema_version != 7 {
        return Err(format!(
            "IPC 测试数据库版本应为 7，实际为 {}",
            local.schema_version
        ));
    }

    let item = TaobaoItem {
        item_id: TEST_ITEM_ID.to_string(),
        platform: "taobao",
    };
    // The test app has a dedicated bundle identifier and its data directory is
    // removed before the controller starts. This also makes retries idempotent.
    crate::taobao_media::delete_review_history(Path::new(&local.app_data_dir), &item)?;

    let review = ReviewRecord {
        item_id: Some(TEST_ITEM_ID.to_string()),
        sku_text: Some("IPC integration fixture".to_string()),
        review_word_content: Some("Synthetic fixture used only by desktop IPC tests".to_string()),
        user_nick: Some("synthetic-test-user".to_string()),
        head_pic_url: None,
        review_date: Some("2026-12-05".to_string()),
        review_pic_path_list: Some(vec![
            "https://img.alicdn.com/ipc-test-fixture.jpg".to_string(),
        ]),
        append: None,
        video_list: None,
    };
    review_store::save_success(
        Path::new(&local.app_data_dir),
        &item,
        &format!("https://item.taobao.com/item.htm?id={TEST_ITEM_ID}"),
        &[review],
    )?;

    let workspace = result_dir()?.join("workspace");
    std::fs::create_dir_all(&workspace)
        .map_err(|_| "无法创建 IPC 测试自定义素材目录".to_string())?;
    let workspace = std::fs::canonicalize(&workspace)
        .map_err(|_| "无法解析 IPC 测试自定义素材目录".to_string())?;

    let fixture = IpcTestFixture {
        item_id: TEST_ITEM_ID.to_string(),
        item_input: format!("https://item.taobao.com/item.htm?id={TEST_ITEM_ID}"),
        workspace_dir: workspace.to_string_lossy().into_owned(),
    };
    let fixture_bytes =
        serde_json::to_vec(&fixture).map_err(|_| "无法序列化 IPC 测试夹具".to_string())?;
    std::fs::write(result_dir()?.join("fixture.json"), fixture_bytes)
        .map_err(|_| "无法保存 IPC 测试夹具".to_string())?;
    Ok(fixture)
}

#[tauri::command]
pub fn ipc_test_get_fixture() -> Result<IpcTestFixture, String> {
    if role()? != "worker" {
        return Err("只有工作进程可以读取 IPC 测试夹具".to_string());
    }
    let bytes = std::fs::read(result_dir()?.join("fixture.json"))
        .map_err(|_| "IPC 测试夹具尚未准备好".to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "IPC 测试夹具格式无效".to_string())
}

#[tauri::command]
pub fn ipc_test_signal(app: AppHandle, marker: String) -> Result<(), String> {
    write_marker(&app, &marker)
}

#[tauri::command]
pub async fn ipc_test_wait_for_marker(
    app: AppHandle,
    marker: String,
    timeout_ms: Option<u64>,
) -> Result<(), String> {
    let path = marker_path(&app, &marker)?;
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(60_000).clamp(100, 120_000));
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if path.is_file() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Err(format!("等待 IPC 测试同步标记超时：{marker}"))
}

#[tauri::command]
pub fn ipc_test_hold_lock(app: AppHandle, domain: String) -> Result<(), String> {
    let local = local_data::initialize(&app)?;
    let mut held = held_permit()
        .lock()
        .map_err(|_| "IPC 测试锁状态不可用".to_string())?;
    if held.is_some() {
        return Err("当前测试进程已经持有 IPC 测试锁".to_string());
    }

    let (permit, marker) = match domain.as_str() {
        "query" => (
            HeldPermit::Query(TopQueryPermit::acquire(Path::new(&local.app_data_dir))?),
            "query-lock-held",
        ),
        "media" => (
            HeldPermit::Media(MediaMutationPermit::acquire(Path::new(
                &local.app_data_dir,
            ))?),
            "media-lock-held",
        ),
        _ => return Err("IPC 测试锁类型无效".to_string()),
    };
    *held = Some(permit);
    if let Err(error) = write_marker(&app, marker) {
        held.take();
        return Err(error);
    }
    Ok(())
}

#[tauri::command]
pub fn ipc_test_release_lock(app: AppHandle, domain: String) -> Result<(), String> {
    let mut held = held_permit()
        .lock()
        .map_err(|_| "IPC 测试锁状态不可用".to_string())?;
    let permit = held
        .take()
        .ok_or_else(|| "当前测试进程没有持有 IPC 测试锁".to_string())?;
    let marker = match (&permit, domain.as_str()) {
        (HeldPermit::Query(_), "query") => "query-lock-released",
        (HeldPermit::Media(_), "media") => "media-lock-released",
        _ => {
            *held = Some(permit);
            return Err("释放的 IPC 测试锁类型与持有类型不一致".to_string());
        }
    };
    drop(permit);
    write_marker(&app, marker)
}

#[tauri::command]
pub fn ipc_test_checkpoint(report: Value) -> Result<(), String> {
    if role()? != "controller" {
        return Err("只有控制进程可以写入阶段验收记录".to_string());
    }
    let path = result_dir()?.join("controller-checkpoint.json");
    write_report(&path, &report)
}

#[tauri::command]
pub fn ipc_test_finish(app: AppHandle, report: Value) -> Result<(), String> {
    let role = role()?;
    let success = report.get("success").and_then(Value::as_bool) == Some(true);
    let path = result_dir()?.join(format!("{role}.json"));
    write_report(&path, &report)?;
    app.exit(if success { 0 } else { 1 });
    Ok(())
}
