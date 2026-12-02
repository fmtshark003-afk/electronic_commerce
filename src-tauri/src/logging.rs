use serde_json::json;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

struct LogState {
    log_dir: PathBuf,
    day: u64,
    writer: BufWriter<File>,
}

static LOGGER: OnceLock<Mutex<LogState>> = OnceLock::new();

/// Initializes a daily-rotated JSON Lines log in the private app-data directory.
pub fn initialize(log_dir: &Path) -> Result<(), String> {
    if LOGGER.get().is_some() {
        return Ok(());
    }

    fs::create_dir_all(log_dir).map_err(|_| "无法创建本地日志目录".to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(log_dir, fs::Permissions::from_mode(0o700))
            .map_err(|_| "无法设置日志目录权限".to_string())?;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let day = now.as_secs() / 86_400;
    let file = open_log_file(log_dir, day)?;

    let state = LogState {
        log_dir: log_dir.to_path_buf(),
        day,
        writer: BufWriter::new(file),
    };

    let _ = LOGGER.set(Mutex::new(state));
    Ok(())
}

fn open_log_file(log_dir: &Path, day: u64) -> Result<File, String> {
    let log_path = log_dir.join(format!("workbench-{day}.jsonl"));
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|_| "无法打开本地日志文件".to_string())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&log_path, fs::Permissions::from_mode(0o600))
            .map_err(|_| "无法设置日志文件权限".to_string())?;
    }

    Ok(file)
}

/// Writes only static operational fields. Callers must never pass user content,
/// credentials, URLs, or raw platform responses to this function.
pub fn record(
    level: &'static str,
    event: &'static str,
    platform: &'static str,
    outcome: &'static str,
    error_code: Option<&'static str>,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let day = now.as_secs() / 86_400;
    let entry = json!({
        "timestampUnixMs": now.as_millis() as u64,
        "level": redact_value("level", level),
        "event": redact_value("event", event),
        "platform": redact_value("platform", platform),
        "outcome": redact_value("outcome", outcome),
        "errorCode": error_code.map(|value| redact_value("error_code", value))
    });

    if let Some(logger) = LOGGER.get() {
        if let Ok(mut state) = logger.lock() {
            if state.day != day {
                if let Ok(file) = open_log_file(&state.log_dir, day) {
                    state.writer = BufWriter::new(file);
                    state.day = day;
                }
            }

            if serde_json::to_writer(&mut state.writer, &entry).is_ok() {
                let _ = state.writer.write_all(b"\n");
                let _ = state.writer.flush();
            }
        }
    }
}

fn redact_value(field_name: &str, value: &str) -> String {
    let normalized = field_name
        .to_ascii_lowercase()
        .replace('_', "")
        .replace('-', "");
    let sensitive_markers = [
        "secret",
        "password",
        "cookie",
        "token",
        "authorization",
        "session",
        "signature",
        "apikey",
        "url",
        "query",
        "body",
        "content",
    ];

    if sensitive_markers
        .iter()
        .any(|marker| normalized.contains(marker))
    {
        "[REDACTED]".to_string()
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::redact_value;

    #[test]
    fn redacts_credentials_urls_and_user_content_fields() {
        assert_eq!(
            redact_value("app_secret", "not-a-real-secret"),
            "[REDACTED]"
        );
        assert_eq!(
            redact_value("access_token", "not-a-real-token"),
            "[REDACTED]"
        );
        assert_eq!(
            redact_value("source_url", "https://example.invalid"),
            "[REDACTED]"
        );
        assert_eq!(
            redact_value("review_content", "private text"),
            "[REDACTED]"
        );
    }

    #[test]
    fn preserves_non_sensitive_operational_fields() {
        assert_eq!(
            redact_value("event", "application_started"),
            "application_started"
        );
        assert_eq!(redact_value("outcome", "success"), "success");
    }
}
