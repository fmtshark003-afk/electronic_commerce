use keyring::Entry;
use zeroize::{Zeroize, Zeroizing};

const SERVICE_NAME: &str = "com.electroniccommerce.workbench";
const MAX_SECRET_BYTES: usize = 16 * 1024;

fn validate_identifier(value: &str, field: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 48
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        })
    {
        return Err(format!("{field} 格式无效"));
    }

    Ok(())
}

fn entry(platform: &str, credential_name: &str) -> Result<Entry, String> {
    validate_identifier(platform, "平台标识")?;
    validate_identifier(credential_name, "凭证名称")?;

    let account = format!("{platform}.{credential_name}");
    Entry::new(SERVICE_NAME, &account).map_err(|_| "无法访问操作系统安全凭证库".to_string())
}

/// Stores a secret in the native Windows Credential Manager or macOS Keychain.
/// The caller's mutable buffer is zeroized before this function returns.
pub fn set(platform: &str, credential_name: &str, secret: &mut String) -> Result<(), String> {
    let result = (|| {
        if secret.is_empty() {
            return Err("凭证内容不能为空".to_string());
        }
        if secret.len() > MAX_SECRET_BYTES {
            return Err("凭证内容超过 16 KiB 限制".to_string());
        }

        entry(platform, credential_name)?
            .set_password(secret.as_str())
            .map_err(|_| "无法将凭证写入操作系统安全凭证库".to_string())
    })();

    secret.zeroize();
    result
}


/// Executes an operation with a secret loaded from the native credential store.
/// The secret is zeroized on drop and is never returned to the frontend.
pub fn with_secret<T>(
    platform: &str,
    credential_name: &str,
    operation: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let secret = Zeroizing::new(
        entry(platform, credential_name)?
            .get_password()
            .map_err(|_| "凭证尚未配置或无法读取".to_string())?,
    );
    operation(secret.as_str())
}

/// Returns only whether an entry exists; it never returns the stored secret.
pub fn exists(platform: &str, credential_name: &str) -> Result<bool, String> {
    match entry(platform, credential_name)?.get_password() {
        Ok(mut secret) => {
            secret.zeroize();
            Ok(true)
        }
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(_) => Err("无法读取操作系统安全凭证库".to_string()),
    }
}

/// Deletes an entry and reports whether one existed.
pub fn delete(platform: &str, credential_name: &str) -> Result<bool, String> {
    match entry(platform, credential_name)?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(_) => Err("无法从操作系统安全凭证库删除凭证".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::validate_identifier;

    #[test]
    fn accepts_safe_identifiers() {
        assert!(validate_identifier("taobao", "platform").is_ok());
        assert!(validate_identifier("app_secret-v1", "credential").is_ok());
    }

    #[test]
    fn rejects_empty_traversal_and_unexpected_characters() {
        assert!(validate_identifier("", "platform").is_err());
        assert!(validate_identifier("../taobao", "platform").is_err());
        assert!(validate_identifier("Taobao", "platform").is_err());
        assert!(validate_identifier("taobao secret", "platform").is_err());
    }

    #[test]
    fn zeroizes_secret_buffer_even_when_validation_fails() {
        let mut secret = "not-a-real-secret".to_string();
        assert!(super::set("../invalid", "app_secret", &mut secret).is_err());
        assert!(secret.is_empty());
    }
}
