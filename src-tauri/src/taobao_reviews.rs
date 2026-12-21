use crate::cross_process_lock::{CrossProcessPermit, LockDomain};
use crate::top_signing::{
    TOP_GATEWAY_URL, build_review_request_from_saved_credentials, current_top_timestamp,
    encode_form,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
static TOP_QUERY_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

pub(crate) struct TopQueryPermit {
    _cross_process: CrossProcessPermit,
}

impl TopQueryPermit {
    pub(crate) fn acquire(app_data_dir: &Path) -> Result<Self, String> {
        TOP_QUERY_IN_FLIGHT
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| "已有淘宝评价查询正在进行，请稍后重试".to_string())?;

        match CrossProcessPermit::acquire(app_data_dir, LockDomain::ReviewQuery) {
            Ok(cross_process) => Ok(Self {
                _cross_process: cross_process,
            }),
            Err(error) => {
                TOP_QUERY_IN_FLIGHT.store(false, Ordering::Release);
                Err(error)
            }
        }
    }
}

impl Drop for TopQueryPermit {
    fn drop(&mut self) {
        TOP_QUERY_IN_FLIGHT.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub item_id: Option<String>,
    pub sku_text: Option<String>,
    pub review_word_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_nick: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_pic_url: Option<String>,
    pub review_date: Option<String>,
    pub review_pic_path_list: Option<Vec<String>>,
    pub append: Option<ReviewAppend>,
    pub video_list: Option<ReviewVideoList>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewAppend {
    pub appended_word_content: Option<String>,
    pub interval_day: Option<String>,
    pub review_pic_path_list: Option<Vec<String>>,
    pub video_list: Option<ReviewVideoList>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewVideoList {
    pub video: Option<Vec<ReviewVideo>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewVideo {
    pub url: Option<String>,
    pub conver_url: Option<String>,
    pub height: Option<String>,
    pub width: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TopEnvelope {
    pc_seo_review_query_response: Option<TopApiResponse>,
    error_response: Option<TopError>,
}

#[derive(Debug, Deserialize)]
struct TopApiResponse {
    result: Option<TopResult>,
}

#[derive(Debug, Deserialize)]
struct TopResult {
    code: Option<Value>,
    success: Option<bool>,
    message: Option<String>,
    data: Option<TopData>,
}

#[derive(Debug, Deserialize)]
struct TopData {
    seo_review_result: Option<Vec<ReviewRecord>>,
}

#[derive(Debug, Deserialize)]
struct TopError {
    code: Option<Value>,
    sub_code: Option<String>,
    msg: Option<String>,
    sub_msg: Option<String>,
}

fn safe_message(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control())
        .take(512)
        .collect()
}

fn value_as_code(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

/// Parses the official TOP JSON response envelope:
/// pc_seo_review_query_response.result.data.seo_review_result.
pub fn parse_review_response(body: &[u8]) -> Result<Vec<ReviewRecord>, String> {
    if body.is_empty() || body.len() > MAX_RESPONSE_BYTES {
        return Err("淘宝接口响应为空或超过 10 MiB 限制".to_string());
    }

    let envelope: TopEnvelope =
        serde_json::from_slice(body).map_err(|_| "淘宝接口返回的数据格式无法识别".to_string())?;

    if let Some(error) = envelope.error_response {
        let code = error.code.as_ref().and_then(value_as_code);
        let sub_code = error.sub_code.as_deref().map(safe_message);
        let code_label = match (code.as_deref(), sub_code.as_deref()) {
            (Some(code), Some(sub_code)) => format!("{code}/{sub_code}"),
            (Some(code), None) => code.to_string(),
            (None, Some(sub_code)) => sub_code.to_string(),
            (None, None) => "unknown".to_string(),
        };
        let message = error
            .sub_msg
            .as_deref()
            .or(error.msg.as_deref())
            .map(safe_message)
            .unwrap_or_else(|| "请求被淘宝开放平台拒绝".to_string());
        let guidance = match sub_code.as_deref() {
            Some("isv.1000") => "；请检查请求参数",
            Some("isv.1002") => "；请求并发过高，请降低并发并稍后重试",
            Some("isv.1003") => "；商品 ID 无效，请检查商品链接",
            Some("isv.1005") => "；平台服务暂时异常，请稍后重试",
            _ => "",
        };
        return Err(format!("淘宝接口错误 {code_label}: {message}{guidance}"));
    }

    let api_response = envelope
        .pc_seo_review_query_response
        .ok_or_else(|| "淘宝接口未返回 pc_seo_review_query_response 数据".to_string())?;
    let result = api_response
        .result
        .ok_or_else(|| "淘宝接口未返回 result 数据".to_string())?;

    let code = result.code.as_ref().and_then(value_as_code);
    if code.as_deref().is_some_and(|value| value != "200")
        || (code.is_none() && result.success != Some(true))
        || result.success == Some(false)
    {
        let message = result
            .message
            .as_deref()
            .map(safe_message)
            .unwrap_or_else(|| "商品评价查询失败".to_string());
        return Err(format!(
            "淘宝评价查询失败{}: {message}",
            code.map(|value| format!("（code {value}）"))
                .unwrap_or_default()
        ));
    }

    Ok(result
        .data
        .and_then(|data| data.seo_review_result)
        .unwrap_or_default())
}

fn http_status_error(status: reqwest::StatusCode) -> String {
    match status {
        reqwest::StatusCode::TOO_MANY_REQUESTS => {
            "淘宝开放平台请求频率受限（HTTP 429），请降低请求频率并稍后重试".to_string()
        }
        reqwest::StatusCode::SERVICE_UNAVAILABLE | reqwest::StatusCode::GATEWAY_TIMEOUT => {
            format!(
                "淘宝开放平台暂时不可用（HTTP {}），请稍后重试",
                status.as_u16()
            )
        }
        _ => format!("淘宝开放平台 HTTP 请求失败（状态码 {}）", status.as_u16()),
    }
}

/// The caller holds the query permit through persistence so a concurrent local
/// history deletion cannot race the gap between the HTTP response and DB commit.
pub(crate) async fn fetch_reviews_with_permit(
    item_input: &str,
    _permit: &TopQueryPermit,
) -> Result<Vec<ReviewRecord>, String> {
    let timestamp = current_top_timestamp();
    let params = build_review_request_from_saved_credentials(item_input, &timestamp)?;
    let body = encode_form(&params);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化 HTTPS 网络客户端".to_string())?;

    let mut response = client
        .post(TOP_GATEWAY_URL)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded;charset=utf-8",
        )
        .body(body)
        .send()
        .await
        .map_err(|_| "无法连接淘宝开放平台，请检查网络或代理设置".to_string())?;

    let status = response.status();
    if status.is_redirection() {
        return Err("淘宝开放平台返回重定向，已阻止自动跳转".to_string());
    }
    if !status.is_success() {
        return Err(http_status_error(status));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err("淘宝接口响应超过 10 MiB 限制".to_string());
    }

    let mut response_body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "读取淘宝接口响应失败".to_string())?
    {
        if response_body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("淘宝接口响应超过 10 MiB 限制".to_string());
        }
        response_body.extend_from_slice(&chunk);
    }

    parse_review_response(&response_body)
}

#[cfg(test)]
mod tests {
    use super::{MAX_RESPONSE_BYTES, TopQueryPermit, http_status_error, parse_review_response};
    use reqwest::StatusCode;

    static PERMIT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn parses_official_wrapped_main_review_append_photos_and_videos() {
        let body = r#"{
            "pc_seo_review_query_response": {
                "result": {
                    "code": 200,
                    "success": true,
                    "message": "OK",
                    "data": {
                        "seo_review_result": [{
                            "item_id": "123456789",
                            "sku_text": "蓝色 M",
                            "review_word_content": "做工不错",
                            "user_nick": "买家",
                            "review_date": "2026-12-01",
                            "review_pic_path_list": ["https://img.example/review.jpg"],
                            "video_list": {
                                "video": [{
                                    "url": "https://video.example/review.mp4",
                                    "conver_url": "https://img.example/cover.jpg",
                                    "height": "1080",
                                    "width": "720"
                                }]
                            },
                            "append": {
                                "appended_word_content": "使用一周后仍然满意",
                                "interval_day": "7",
                                "review_pic_path_list": ["https://img.example/append.jpg"],
                                "video_list": {"video": []}
                            }
                        }]
                    }
                }
            }
        }"#;

        let reviews = parse_review_response(body.as_bytes()).unwrap();
        assert_eq!(reviews.len(), 1);
        assert_eq!(reviews[0].item_id.as_deref(), Some("123456789"));
        assert_eq!(reviews[0].review_pic_path_list.as_ref().unwrap().len(), 1);
        assert_eq!(
            reviews[0]
                .video_list
                .as_ref()
                .unwrap()
                .video
                .as_ref()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            reviews[0]
                .append
                .as_ref()
                .unwrap()
                .appended_word_content
                .as_deref(),
            Some("使用一周后仍然满意")
        );
    }

    #[test]
    fn accepts_empty_data_and_missing_optional_media() {
        let body = r#"{"pc_seo_review_query_response":{"result":{"code":200,"data":{"seo_review_result":[]}}}}"#;
        assert!(parse_review_response(body.as_bytes()).unwrap().is_empty());

        let body = r#"{"pc_seo_review_query_response":{"result":{"code":200,"data":{"seo_review_result":[{"review_word_content":"只有文字"}]}}}}"#;
        let reviews = parse_review_response(body.as_bytes()).unwrap();
        assert_eq!(reviews[0].review_word_content.as_deref(), Some("只有文字"));
        assert!(reviews[0].review_pic_path_list.is_none());
    }

    #[test]
    fn surfaces_top_level_api_errors_without_dumping_raw_payloads() {
        let body = r#"{"error_response":{"code":50,"sub_code":"isv.1002","msg":"Remote service error","sub_msg":"并发请求过高"}}"#;
        let error = parse_review_response(body.as_bytes()).unwrap_err();
        assert!(error.contains("50/isv.1002"));
        assert!(error.contains("并发请求过高"));
        assert!(error.contains("降低并发"));
        assert!(!error.contains("Remote service error"));
    }

    #[test]
    fn reports_http_rate_limits_and_temporary_outages_clearly() {
        assert!(http_status_error(StatusCode::TOO_MANY_REQUESTS).contains("请求频率受限"));
        assert!(http_status_error(StatusCode::SERVICE_UNAVAILABLE).contains("暂时不可用"));
        assert!(http_status_error(StatusCode::BAD_REQUEST).contains("状态码 400"));
    }

    #[test]
    fn permits_only_one_top_query_at_a_time_and_releases_after_completion() {
        let _guard = PERMIT_TEST_LOCK.lock().expect("serialize TOP permit tests");
        let directory = tempfile::tempdir().expect("app data directory");
        std::fs::create_dir_all(directory.path().join("database")).expect("database directory");
        let first = TopQueryPermit::acquire(directory.path()).expect("first query permit");
        assert!(TopQueryPermit::acquire(directory.path()).is_err());
        drop(first);
        assert!(TopQueryPermit::acquire(directory.path()).is_ok());
    }

    #[test]
    fn rejects_non_success_result_codes() {
        let body = r#"{"pc_seo_review_query_response":{"result":{"code":401,"success":false,"message":"Invalid signature"}}}"#;
        assert!(
            parse_review_response(body.as_bytes())
                .unwrap_err()
                .contains("401")
        );
    }

    #[test]
    fn rejects_invalid_and_oversized_json() {
        assert!(parse_review_response(b"not-json").is_err());
        assert!(parse_review_response(&vec![b' '; MAX_RESPONSE_BYTES + 1]).is_err());
    }

    #[test]
    fn top_query_permit_blocks_a_second_process_using_the_same_app_data_dir() {
        let _guard = PERMIT_TEST_LOCK.lock().expect("serialize TOP permit tests");
        const CHILD_DIR: &str = "ECW_TOP_QUERY_CHILD_APP_DATA";
        const CHILD_SIGNAL: &str = "ECW_TOP_QUERY_CHILD_SIGNAL";
        if let Some(path) = std::env::var_os(CHILD_DIR) {
            let _permit = TopQueryPermit::acquire(std::path::Path::new(&path))
                .expect("child process acquires TOP query permit");
            let signal = std::env::var_os(CHILD_SIGNAL).expect("child signal path");
            std::fs::write(signal, b"top-query-held").expect("signal held query permit");
            std::thread::sleep(std::time::Duration::from_millis(700));
            return;
        }

        let directory = tempfile::tempdir().expect("shared app data directory");
        std::fs::create_dir_all(directory.path().join("database"))
            .expect("create shared database directory");
        let signal = directory.path().join("top-query-held");
        let executable = std::env::current_exe().expect("test executable");
        let mut child = std::process::Command::new(executable)
            .args([
                "--exact",
                "taobao_reviews::tests::top_query_permit_blocks_a_second_process_using_the_same_app_data_dir",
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
                panic!("child exited before acquiring TOP query permit: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(acquired, "child process did not acquire TOP query permit");

        let competing = TopQueryPermit::acquire(directory.path());
        assert!(
            competing.is_err(),
            "a second process must not start a TOP query while the first holds the permit"
        );
        let status = child.wait().expect("wait for child query process");
        assert!(status.success(), "child TOP query process failed: {status}");

        // On macOS, give the kernel a short bounded window to finish releasing
        // the child's advisory file lock after wait() observes process exit.
        // This still fails if the lock is genuinely leaked or remains held.
        let mut recovered = None;
        for _ in 0..200 {
            match TopQueryPermit::acquire(directory.path()) {
                Ok(permit) => {
                    recovered = Some(permit);
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
        drop(recovered.expect(
            "TOP query permit must become available shortly after child exits",
        ));
    }
}
