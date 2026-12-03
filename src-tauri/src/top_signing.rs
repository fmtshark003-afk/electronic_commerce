use chrono::{FixedOffset, Utc};
use md5::Digest;
use serde::Serialize;
use std::collections::BTreeMap;

pub const TOP_GATEWAY_URL: &str = "https://gw.api.taobao.com/router/rest";
const MAX_SECRET_BYTES: usize = 16 * 1024;
const MAX_CANONICAL_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignMethod {
    Md5,
    HmacMd5,
}

#[derive(Serialize)]
struct SeoReviewRequest<'a> {
    item_id: &'a str,
    source: &'a str,
}

fn canonical_payload(params: &BTreeMap<String, String>) -> Result<Vec<u8>, String> {
    let mut payload = Vec::new();
    for (name, value) in params {
        if name == "sign" {
            continue;
        }
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        {
            return Err("TOP 参数名称格式无效".to_string());
        }
        if payload.len() + name.len() + value.len() > MAX_CANONICAL_BYTES {
            return Err("TOP 请求参数超过 1 MiB 限制".to_string());
        }
        payload.extend_from_slice(name.as_bytes());
        payload.extend_from_slice(value.as_bytes());
    }
    Ok(payload)
}

fn hmac_md5(key: &[u8], message: &[u8]) -> [u8; 16] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0_u8; BLOCK_SIZE];

    if key.len() > BLOCK_SIZE {
        let digest = md5::compute(key);
        key_block[..16].copy_from_slice(&digest.0);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut inner = Vec::with_capacity(BLOCK_SIZE + message.len());
    let mut outer = Vec::with_capacity(BLOCK_SIZE + 16);
    for byte in key_block {
        inner.push(byte ^ 0x36);
        outer.push(byte ^ 0x5c);
    }
    inner.extend_from_slice(message);
    let inner_digest = md5::compute(inner);
    outer.extend_from_slice(&inner_digest.0);
    md5::compute(outer).0
}

/// TOP-compatible signature. MD5/HMAC-MD5 is used only because this TOP API
/// documents those legacy algorithms; requests must still use HTTPS.
pub fn sign_params(
    params: &BTreeMap<String, String>,
    secret: &str,
    method: SignMethod,
) -> Result<String, String> {
    if secret.is_empty() || secret.len() > MAX_SECRET_BYTES {
        return Err("TOP AppSecret 为空或超过 16 KiB 限制".to_string());
    }

    let payload = canonical_payload(params)?;
    let digest = match method {
        SignMethod::Md5 => {
            let mut input = Vec::with_capacity(secret.len() * 2 + payload.len());
            input.extend_from_slice(secret.as_bytes());
            input.extend_from_slice(&payload);
            input.extend_from_slice(secret.as_bytes());
            md5::compute(input)
        }
        SignMethod::HmacMd5 => Digest(hmac_md5(secret.as_bytes(), &payload)),
    };

    Ok(format!("{digest:x}").to_ascii_uppercase())
}

fn validate_timestamp(timestamp: &str) -> Result<(), String> {
    let bytes = timestamp.as_bytes();
    if bytes.len() != 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b' '
        || bytes[13] != b':'
        || bytes[16] != b':'
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7 | 10 | 13 | 16) || byte.is_ascii_digit())
    {
        return Err("时间戳必须采用 YYYY-MM-DD HH:MM:SS 格式".to_string());
    }

    let year = timestamp[0..4].parse::<u32>().unwrap_or(0);
    let month = timestamp[5..7].parse::<u32>().unwrap_or(0);
    let day = timestamp[8..10].parse::<u32>().unwrap_or(0);
    let hour = timestamp[11..13].parse::<u32>().unwrap_or(99);
    let minute = timestamp[14..16].parse::<u32>().unwrap_or(99);
    let second = timestamp[17..19].parse::<u32>().unwrap_or(99);
    if year == 0
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err("时间戳日期或时间超出有效范围".to_string());
    }
    Ok(())
}

fn validate_text_field(value: &str, field: &str, max_bytes: usize) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > max_bytes || value.chars().any(char::is_control) {
        return Err(format!("{field}为空或格式无效"));
    }
    Ok(())
}

/// TOP timestamps are expressed in GMT+8 regardless of the host machine timezone.
pub fn current_top_timestamp() -> String {
    let offset = FixedOffset::east_opt(8 * 60 * 60).expect("valid GMT+8 offset");
    Utc::now()
        .with_timezone(&offset)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// Builds the exact signed parameter map for taobao.pc.seo.review.query.
/// No HTTP request is made here; the function is safe for deterministic offline tests.
pub fn build_review_request(
    app_key: &str,
    app_secret: &str,
    item_input: &str,
    source: &str,
    timestamp: &str,
) -> Result<BTreeMap<String, String>, String> {
    validate_text_field(app_key, "AppKey", 128)?;
    validate_text_field(source, "source", 256)?;
    validate_timestamp(timestamp)?;

    let item = crate::taobao_item::parse(item_input)?;
    let request = SeoReviewRequest {
        item_id: &item.item_id,
        source,
    };
    let request_json =
        serde_json::to_string(&request).map_err(|_| "无法生成 TOP 评价请求参数".to_string())?;

    let mut params = BTreeMap::new();
    params.insert("app_key".to_string(), app_key.to_string());
    params.insert("format".to_string(), "json".to_string());
    params.insert(
        "method".to_string(),
        "taobao.pc.seo.review.query".to_string(),
    );
    params.insert("req".to_string(), request_json);
    params.insert("sign_method".to_string(), "hmac".to_string());
    params.insert("timestamp".to_string(), timestamp.to_string());
    params.insert("v".to_string(), "2.0".to_string());

    let signature = sign_params(&params, app_secret, SignMethod::HmacMd5)?;
    params.insert("sign".to_string(), signature);
    Ok(params)
}

/// Builds a review request using credentials kept exclusively in the OS credential store.
pub fn build_review_request_from_saved_credentials(
    item_input: &str,
    timestamp: &str,
) -> Result<BTreeMap<String, String>, String> {
    crate::credential_store::with_secret("taobao", "app_key", |app_key| {
        crate::credential_store::with_secret("taobao", "source", |source| {
            crate::credential_store::with_secret("taobao", "app_secret", |app_secret| {
                build_review_request(app_key, app_secret, item_input, source, timestamp)
            })
        })
    })
}

/// Encodes signed parameters as application/x-www-form-urlencoded UTF-8.
pub fn encode_form(params: &BTreeMap<String, String>) -> String {
    fn encode(value: &str) -> String {
        let mut output = String::with_capacity(value.len());
        for byte in value.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                    output.push(byte as char);
                }
                b' ' => output.push('+'),
                _ => output.push_str(&format!("%{byte:02X}")),
            }
        }
        output
    }

    params
        .iter()
        .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::{
        SignMethod, build_review_request, canonical_payload, encode_form, hmac_md5, sign_params,
    };
    use std::collections::BTreeMap;

    #[test]
    fn md5_matches_known_digest_and_top_wrapping_rule() {
        let mut params = BTreeMap::new();
        params.insert("payload".to_string(), "abc".to_string());
        assert_eq!(
            format!("{:x}", md5::compute("abc")),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            sign_params(&params, "secret", SignMethod::Md5).unwrap(),
            "F901AC2F690836C6367149557AC36B53"
        );
    }

    #[test]
    fn hmac_md5_matches_rfc_2202_vectors() {
        assert_eq!(
            format!(
                "{:x}",
                md5::Digest(hmac_md5(
                    b"key",
                    b"The quick brown fox jumps over the lazy dog"
                ))
            ),
            "80070713463e7749b90c2dc24911e275"
        );
        assert_eq!(
            format!(
                "{:x}",
                md5::Digest(hmac_md5(b"Jefe", b"what do ya want for nothing?"))
            ),
            "750c783e6ab0b503eaa86e310a5db738"
        );

        let mut params = BTreeMap::new();
        params.insert(
            "payload".to_string(),
            "The quick brown fox jumps over the lazy dog".to_string(),
        );
        assert_eq!(
            sign_params(&params, "key", SignMethod::HmacMd5).unwrap(),
            "C1FEE05431EAF94CA18F78556A06FE17"
        );
    }

    #[test]
    fn sorts_names_and_excludes_sign() {
        let mut params = BTreeMap::new();
        params.insert("foo".to_string(), "1".to_string());
        params.insert("bar".to_string(), "2".to_string());
        params.insert("sign".to_string(), "must-not-be-signed".to_string());
        assert_eq!(canonical_payload(&params).unwrap(), b"bar2foo1");
    }

    #[test]
    fn rejects_invalid_parameter_names_and_oversized_payloads() {
        let mut invalid = BTreeMap::new();
        invalid.insert("bad name".to_string(), "x".to_string());
        assert!(canonical_payload(&invalid).is_err());

        let mut oversized = BTreeMap::new();
        oversized.insert("req".to_string(), "x".repeat(1024 * 1024));
        assert!(canonical_payload(&oversized).is_err());
    }

    #[test]
    fn builds_signed_review_request_with_nested_json() {
        let params = build_review_request(
            "12345678",
            "test-secret",
            "https://item.taobao.com/item.htm?id=123456789",
            "assigned-source",
            "2026-12-03 09:44:00",
        )
        .unwrap();

        assert_eq!(params.get("method").unwrap(), "taobao.pc.seo.review.query");
        assert_eq!(params.get("sign_method").unwrap(), "hmac");
        assert_eq!(
            params.get("req").unwrap(),
            r#"{"item_id":"123456789","source":"assigned-source"}"#
        );
        assert_eq!(params.get("sign").unwrap().len(), 32);
    }

    #[test]
    fn rejects_invalid_request_metadata() {
        assert!(
            build_review_request("12345678", "secret", "123", "source", "2026-99-99 25:61:61")
                .is_err()
        );
        assert!(
            build_review_request("12345678", "secret", "0", "source", "2026-12-03 09:44:00")
                .is_err()
        );
        assert!(
            build_review_request("12345678", "secret", "123", " ", "2026-12-03 09:44:00").is_err()
        );
    }

    #[test]
    fn form_encoding_preserves_utf8_and_escapes_json() {
        let mut params = BTreeMap::new();
        params.insert("format".to_string(), "json".to_string());
        params.insert(
            "req".to_string(),
            r#"{"item_id":"123","source":"测试"}"#.to_string(),
        );
        let body = encode_form(&params);
        assert!(body.starts_with("format=json&req="));
        assert!(body.contains("%7B%22item_id%22%3A%22123%22"));
        assert!(body.contains("%E6%B5%8B%E8%AF%95"));
    }
}
