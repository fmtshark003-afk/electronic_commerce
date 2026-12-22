use serde::Serialize;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const ADAPTER_ID: &str = "social-auto-upload";
const UPSTREAM_ACCOUNT_ID: &str = "default";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterSessionStatus {
    pub adapter: &'static str,
    pub platform: String,
    pub account_alias: String,
    pub ready: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct SessionLayout {
    pub session_dir: PathBuf,
    pub config_dir: PathBuf,
    pub cookie_dir: PathBuf,
    pub upstream_account_id: &'static str,
}

/// Creates an isolated, private session root for one user-defined account alias.
///
/// The alias must be a non-sensitive local label (for example "shop-a"), not a
/// platform username, phone number, or other personal identifier. The upstream
/// CLI receives the constant account id "default"; its BASE_DIR is redirected
/// through a private PYTHONPATH overlay to this account's directory.
pub(crate) fn prepare_social_auto_upload_session(
    app_data_dir: &Path,
    platform: &str,
    account_alias: &str,
) -> Result<SessionLayout, String> {
    validate_platform(platform)?;
    validate_account_alias(account_alias)?;

    let root_metadata =
        fs::symlink_metadata(app_data_dir).map_err(|_| "应用数据目录不可用".to_string())?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err("应用数据目录必须是实际目录".to_string());
    }
    let app_data_dir =
        fs::canonicalize(app_data_dir).map_err(|_| "无法解析应用数据目录".to_string())?;

    let sessions_dir = app_data_dir.join("adapter-sessions");
    ensure_private_dir(&sessions_dir).map_err(|_| "无法创建适配器会话目录".to_string())?;

    let adapter_dir = sessions_dir.join(ADAPTER_ID);
    ensure_private_dir(&adapter_dir).map_err(|_| "无法创建发布适配器目录".to_string())?;

    let platform_dir = adapter_dir.join(platform);
    ensure_private_dir(&platform_dir).map_err(|_| "无法创建平台会话目录".to_string())?;

    let session_dir = platform_dir.join(account_alias);
    ensure_private_dir(&session_dir).map_err(|_| "无法创建账号隔离目录".to_string())?;

    let canonical_session_dir =
        fs::canonicalize(&session_dir).map_err(|_| "无法解析账号隔离目录".to_string())?;
    if !canonical_session_dir.starts_with(&app_data_dir) {
        return Err("账号隔离目录超出应用数据范围".to_string());
    }

    let config_dir = canonical_session_dir.join("config");
    let cookie_dir = canonical_session_dir.join("cookies");
    ensure_private_dir(&config_dir).map_err(|_| "无法创建账号配置目录".to_string())?;
    ensure_private_dir(&cookie_dir).map_err(|_| "无法创建账号 Cookie 目录".to_string())?;

    apply_private_tree_permissions(&canonical_session_dir)
        .map_err(|_| "无法设置账号会话目录的私有权限".to_string())?;
    write_upstream_config(&config_dir, &canonical_session_dir)
        .map_err(|_| "无法写入账号隔离配置".to_string())?;
    apply_private_tree_permissions(&canonical_session_dir)
        .map_err(|_| "无法验证账号会话文件权限".to_string())?;

    Ok(SessionLayout {
        session_dir: canonical_session_dir,
        config_dir,
        cookie_dir,
        upstream_account_id: UPSTREAM_ACCOUNT_ID,
    })
}

fn validate_platform(platform: &str) -> Result<(), String> {
    match platform {
        "douyin" => Ok(()),
        "xiaohongshu" => Err("小红书签名服务尚未完成隔离接入，当前暂不支持".to_string()),
        _ => Err("当前发布适配器不支持该平台".to_string()),
    }
}

fn validate_account_alias(alias: &str) -> Result<(), String> {
    if alias.is_empty()
        || alias.len() > 48
        || alias == "."
        || alias == ".."
        || !alias.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        })
    {
        return Err("账号别名仅允许 1–48 位小写字母、数字、点、下划线和连字符".to_string());
    }
    Ok(())
}

fn ensure_private_dir(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "private session path must be a real directory",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(path)?;
            let metadata = fs::symlink_metadata(path)?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "private session path must be a real directory",
                ));
            }
        }
        Err(error) => return Err(error),
    }

    apply_private_directory_permissions(path)
}

fn apply_private_directory_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    {
        apply_windows_acl(path, false)?;
    }
    Ok(())
}

fn apply_private_tree_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fn visit(path: &Path) -> io::Result<()> {
            use std::os::unix::fs::PermissionsExt;
            let metadata = fs::symlink_metadata(path)?;
            if metadata.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "symbolic links are not allowed in private session data",
                ));
            }
            if metadata.is_dir() {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
                for entry in fs::read_dir(path)? {
                    visit(&entry?.path())?;
                }
                Ok(())
            } else if metadata.is_file() {
                fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unsupported entry in private session data",
                ))
            }
        }

        visit(path)?;
    }
    #[cfg(windows)]
    {
        apply_windows_acl(path, true)?;
    }
    Ok(())
}

#[cfg(windows)]
fn apply_windows_acl(path: &Path, recursive: bool) -> io::Result<()> {
    use std::process::Command;

    fn system_tool(name: &str) -> io::Result<PathBuf> {
        let root = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Windows system root missing")
            })?;
        Ok(PathBuf::from(root).join("System32").join(name))
    }

    fn current_user_sid() -> io::Result<String> {
        let output = Command::new(system_tool("whoami.exe")?)
            .args(["/user", "/fo", "csv", "/nh"])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("unable to identify current Windows user"));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let sid = stdout
            .split(',')
            .map(|field| {
                field
                    .trim()
                    .trim_matches('"')
                    .trim_start_matches('\u{feff}')
            })
            .find(|field| field.starts_with("S-1-"))
            .ok_or_else(|| io::Error::other("current Windows user SID missing"))?;
        if !sid
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-' || byte == b'S')
        {
            return Err(io::Error::other("invalid current Windows user SID"));
        }
        Ok(sid.to_string())
    }

    fn run_icacls(path: &Path, sid: &str) -> io::Result<()> {
        let output = Command::new(system_tool("icacls.exe")?)
            .arg(path)
            .arg("/inheritance:r")
            .arg("/grant:r")
            .arg(format!("*{sid}:(OI)(CI)F"))
            .arg("*S-1-5-18:(OI)(CI)F")
            .arg("*S-1-5-32-544:(OI)(CI)F")
            .arg("/q")
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("unable to apply private Windows ACL"));
        }
        Ok(())
    }

    let sid = current_user_sid()?;
    let mut reset = Command::new(system_tool("icacls.exe")?);
    reset.arg(path).arg("/reset");
    if recursive {
        reset.args(["/t", "/c", "/q"]);
    } else {
        reset.arg("/q");
    }
    let output = reset.output()?;
    if !output.status.success() {
        return Err(io::Error::other("unable to reset Windows ACL"));
    }

    run_icacls(path, &sid)
}

fn write_upstream_config(config_dir: &Path, session_dir: &Path) -> io::Result<()> {
    let config_path = config_dir.join("conf.py");
    if let Ok(metadata) = fs::symlink_metadata(&config_path)
        && (metadata.file_type().is_symlink() || !metadata.is_file())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "upstream config must be a regular file",
        ));
    }

    let base_dir = serde_json::to_string(&session_dir.to_string_lossy())
        .map_err(|error| io::Error::other(error.to_string()))?;
    // Keep the generated account overlay aligned with conf.example.py at the pinned
    // social-auto-upload revision. Only BASE_DIR differs between local accounts.
    let contents = format!(
        "import os\nfrom pathlib import Path\nBASE_DIR = Path({base_dir}).resolve()\nXHS_SERVER = \"\"\nLOCAL_CHROME_PATH = os.environ.get(\"ECW_CHROMIUM_EXECUTABLE\", \"\")\nLOCAL_CHROME_HEADLESS = True\nDEBUG_MODE = False\nYT_PROXY = None\nBROWSER_LAUNCH_ARGS = []\n"
    );

    let mut temporary = NamedTempFile::new_in(config_dir)?;
    temporary.write_all(contents.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(&config_path)
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{prepare_social_auto_upload_session, validate_account_alias};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn creates_stable_isolated_sessions_per_platform_and_alias() {
        let app_data = tempdir().expect("app data");
        let first = prepare_social_auto_upload_session(app_data.path(), "douyin", "shop-a")
            .expect("prepare first account");
        let first_again = prepare_social_auto_upload_session(app_data.path(), "douyin", "shop-a")
            .expect("prepare first account again");
        let second = prepare_social_auto_upload_session(app_data.path(), "douyin", "shop-b")
            .expect("prepare second account");
        assert_eq!(first.session_dir, first_again.session_dir);
        assert_ne!(first.session_dir, second.session_dir);
        assert_ne!(first.cookie_dir, second.cookie_dir);
        assert!(first.cookie_dir.is_dir());
        assert!(second.cookie_dir.is_dir());
        assert!(first.config_dir.join("conf.py").is_file());
        assert_eq!(first.upstream_account_id, "default");

        let config =
            fs::read_to_string(first.config_dir.join("conf.py")).expect("read generated config");
        assert!(config.contains("BASE_DIR = Path("));
        assert!(config.contains("XHS_SERVER = \"\""));
        assert!(
            config
                .contains("LOCAL_CHROME_PATH = os.environ.get(\"ECW_CHROMIUM_EXECUTABLE\", \"\")")
        );
        assert!(config.contains("LOCAL_CHROME_HEADLESS = True"));
        assert!(config.contains("DEBUG_MODE = False"));
        assert!(config.contains("YT_PROXY = None"));
        assert!(config.contains("BROWSER_LAUNCH_ARGS = []"));
        let expected_base_dir = serde_json::to_string(&first.session_dir.to_string_lossy())
            .expect("serialize session path");
        assert!(config.contains(&expected_base_dir));
        assert!(!config.contains("cookie"));
        assert!(!config.contains("secret"));
    }

    #[test]
    fn rejects_unsupported_platforms_and_unsafe_aliases() {
        let app_data = tempdir().expect("app data");
        assert!(
            prepare_social_auto_upload_session(app_data.path(), "instagram", "shop-a").is_err()
        );
        assert!(
            prepare_social_auto_upload_session(app_data.path(), "xiaohongshu", "shop-a").is_err()
        );
        assert!(
            prepare_social_auto_upload_session(app_data.path(), "douyin", "../shop-a").is_err()
        );
        assert!(prepare_social_auto_upload_session(app_data.path(), "douyin", "Shop-A").is_err());
        assert!(validate_account_alias("").is_err());
        assert!(validate_account_alias("..").is_err());
        assert!(validate_account_alias("shop a").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn session_tree_uses_private_unix_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let app_data = tempdir().expect("app data");
        let session = prepare_social_auto_upload_session(app_data.path(), "douyin", "shop-a")
            .expect("prepare session");

        for directory in [
            session.session_dir.as_path(),
            session.config_dir.as_path(),
            session.cookie_dir.as_path(),
        ] {
            let mode = fs::metadata(directory)
                .expect("directory metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }

        let config_mode = fs::metadata(session.config_dir.join("conf.py"))
            .expect("config metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(config_mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_account_session_directory() {
        use std::os::unix::fs::symlink;

        let app_data = tempdir().expect("app data");
        let outside = tempdir().expect("outside directory");
        let symlink_parent = app_data
            .path()
            .join("adapter-sessions/social-auto-upload/douyin");
        fs::create_dir_all(&symlink_parent).expect("create session parents");
        symlink(outside.path(), symlink_parent.join("shop-a")).expect("create symlink");

        assert!(prepare_social_auto_upload_session(app_data.path(), "douyin", "shop-a").is_err());
        assert!(!outside.path().join("config").exists());
    }

    #[cfg(windows)]
    #[test]
    fn applies_private_windows_acl_to_session_tree() {
        let app_data = tempdir().expect("app data");
        let session = prepare_social_auto_upload_session(app_data.path(), "douyin", "shop-a")
            .expect("prepare session");

        assert!(session.session_dir.is_dir());
        assert!(session.config_dir.join("conf.py").is_file());
        let config = fs::read_to_string(session.config_dir.join("conf.py"))
            .expect("private config remains readable after ACL hardening");
        assert!(config.contains("BASE_DIR = Path("));
    }
}
