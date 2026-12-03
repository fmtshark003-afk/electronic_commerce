use serde::Serialize;

const MAX_ITEM_ID: u64 = i64::MAX as u64;
const MAX_INPUT_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaobaoItem {
    pub item_id: String,
    pub platform: &'static str,
}

fn validate_id(value: &str) -> Result<String, String> {
    if value.is_empty()
        || value.len() > 19
        || !value.bytes().all(|byte| byte.is_ascii_digit())
        || value.starts_with('0')
    {
        return Err("商品 ID 必须是有效的正整数。".to_string());
    }

    let parsed = value
        .parse::<u64>()
        .map_err(|_| "商品 ID 超出支持范围。".to_string())?;
    if parsed == 0 || parsed > MAX_ITEM_ID {
        return Err("商品 ID 超出支持范围。".to_string());
    }

    Ok(value.to_string())
}

/// Strictly validates a Taobao/Tmall product detail URL or a numeric item ID.
/// This is intentionally independent from frontend validation and performs no network requests.
pub fn parse(input: &str) -> Result<TaobaoItem, String> {
    if input.chars().any(|ch| ch.is_control()) {
        return Err("链接包含不支持的字符。".to_string());
    }

    let value = input.trim();
    if value.is_empty() || value.len() > MAX_INPUT_BYTES {
        return Err("请输入有效的商品链接或 ID。".to_string());
    }

    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok(TaobaoItem {
            item_id: validate_id(value)?,
            platform: "unknown",
        });
    }

    if value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return Err("链接包含不支持的字符。".to_string());
    }

    let (scheme, remainder) = value
        .split_once("://")
        .ok_or_else(|| "请粘贴完整商品详情链接或商品 ID。".to_string())?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err("仅支持 HTTP 或 HTTPS 商品详情链接。".to_string());
    }

    let path_start = remainder
        .find('/')
        .ok_or_else(|| "商品链接路径无效。".to_string())?;
    let authority = &remainder[..path_start];
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return Err("商品链接域名无效。".to_string());
    }

    let platform = if authority.eq_ignore_ascii_case("item.taobao.com") {
        "taobao"
    } else if authority.eq_ignore_ascii_case("detail.tmall.com")
        || authority.eq_ignore_ascii_case("detail.tmall.hk")
        || authority.eq_ignore_ascii_case("chaoshi.detail.tmall.com")
    {
        "tmall"
    } else {
        return Err("仅支持淘宝或天猫完整商品详情链接，不支持短链或其他页面。".to_string());
    };

    let path_and_query = &remainder[path_start..];
    let query_start = path_and_query
        .find('?')
        .ok_or_else(|| "商品链接缺少商品 ID。".to_string())?;
    let path = &path_and_query[..query_start];
    if path != "/item.htm" {
        return Err("仅支持淘宝或天猫商品详情页面。".to_string());
    }

    let query_fragment = &path_and_query[query_start + 1..];
    let query = query_fragment.split('#').next().unwrap_or_default();
    let mut item_id: Option<&str> = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == "id" {
            if item_id.is_some() {
                return Err("链接必须包含唯一的商品 ID。".to_string());
            }
            item_id = Some(value);
        }
    }

    let item_id = item_id.ok_or_else(|| "商品链接缺少商品 ID。".to_string())?;
    Ok(TaobaoItem {
        item_id: validate_id(item_id)?,
        platform,
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn accepts_plain_ids_and_supported_detail_urls() {
        let cases = [
            ("123456789012", "123456789012", "unknown"),
            (" 123456789012 ", "123456789012", "unknown"),
            (
                "https://item.taobao.com/item.htm?id=123456789012&skuId=99",
                "123456789012",
                "taobao",
            ),
            (
                "http://detail.tmall.com/item.htm?id=9876543210",
                "9876543210",
                "tmall",
            ),
            ("https://detail.tmall.hk/item.htm?id=8", "8", "tmall"),
            (
                "https://chaoshi.detail.tmall.com/item.htm?id=9",
                "9",
                "tmall",
            ),
            (
                "https://item.taobao.com/item.htm?skuId=2&id=9007199254740993#details",
                "9007199254740993",
                "taobao",
            ),
            ("9223372036854775807", "9223372036854775807", "unknown"),
        ];
        for (input, expected_id, expected_platform) in cases {
            let parsed = parse(input).expect(input);
            assert_eq!(parsed.item_id, expected_id, "{input}");
            assert_eq!(parsed.platform, expected_platform, "{input}");
        }
    }

    #[test]
    fn rejects_malformed_or_out_of_range_ids() {
        for input in [
            "",
            "0",
            "001",
            "-1",
            "1e3",
            "1.5",
            "１２３",
            "9223372036854775808",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn rejects_unsupported_hosts_schemes_and_paths() {
        for input in [
            "ftp://item.taobao.com/item.htm?id=1",
            "javascript:alert(1)",
            "https://item.taobao.com.evil.example/item.htm?id=1",
            "https://item.taobao.com@evil.example/item.htm?id=1",
            "https://user:pass@item.taobao.com/item.htm?id=1",
            "https://item.taobao.com:443/item.htm?id=1",
            "https://m.tb.cn/example",
            "https://item.taobao.com/search?id=1",
            "https://item.taobao.com/item.htm",
            "https://item.taobao.com/item.htm?id=1\\",
            "https://item.taobao.com/item.htm?id=1\n",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn rejects_duplicate_or_invalid_id_parameters() {
        for input in [
            "https://item.taobao.com/item.htm?id=1&id=2",
            "https://item.taobao.com/item.htm?id=1&id=1",
            "https://item.taobao.com/item.htm?id=",
            "https://item.taobao.com/item.htm?ID=1",
            "https://item.taobao.com/item.htm?id=1%0A",
            "https://item.taobao.com/item.htm?id=1.0",
            "https://item.taobao.com/item.htm?id=1;foo=bar",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn rejects_oversized_inputs() {
        let input = "1".repeat(4097);
        assert!(parse(&input).is_err());
    }
}
