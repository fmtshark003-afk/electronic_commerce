use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ADAPTER_ID: &str = "social-auto-upload";
const PINNED_UPSTREAM_COMMIT: &str = "ea113097bd14956975129f0008ecccd221d02218";
const MANIFEST_NAME: &str = "runtime-manifest.json";
const MAX_OUTPUT_BYTES: usize = 16 * 1024;
const MAX_OUTPUT_LINE_BYTES: usize = 8 * 1024;
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(90);
static TASK_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupervisorState {
    Stopped,
    Starting,
    Ready,
    Running,
    Stopping,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub available: bool,
    pub adapter: &'static str,
    pub upstream_commit: &'static str,
    pub python_version: Option<String>,
    pub browser_version: Option<String>,
    pub reason: Option<String>,
}

impl RuntimeStatus {
    pub(crate) fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            adapter: ADAPTER_ID,
            upstream_commit: PINNED_UPSTREAM_COMMIT,
            python_version: None,
            browser_version: None,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarTaskSnapshot {
    pub task_id: String,
    pub account_alias: String,
    pub operation: String,
    pub state: SupervisorState,
    pub pid: Option<u32>,
    pub started_at_ms: u128,
    pub finished_at_ms: Option<u128>,
    pub exit_code: Option<i32>,
    pub platform_status: Option<String>,
    pub message: String,
    pub output_preview: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeManifest {
    schema_version: u32,
    adapter: String,
    upstream_commit: String,
    python_version: String,
    browser_version: String,
    python_executable: String,
    site_packages: String,
    adapter_working_directory: String,
    browser_root: String,
    browser_executable: String,
    sha256: BTreeMap<String, String>,
}

struct ManagedRuntime {
    python_executable: PathBuf,
    site_packages: PathBuf,
    adapter_working_directory: PathBuf,
    browser_root: PathBuf,
    browser_executable: PathBuf,
    python_version: String,
    browser_version: String,
}

impl ManagedRuntime {
    fn discover(resource_dir: &Path) -> Result<Self, String> {
        Self::discover_with_browser_probe(resource_dir, probe_browser_version)
    }

    fn discover_with_browser_probe(
        resource_dir: &Path,
        browser_version_probe: impl FnOnce(&Path) -> Result<String, String>,
    ) -> Result<Self, String> {
        let resource_root =
            fs::canonicalize(resource_dir).map_err(|_| "无法解析应用资源目录。".to_string())?;
        let sidecars_dir = resource_root.join("sidecars");
        let sidecars_metadata = fs::symlink_metadata(&sidecars_dir)
            .map_err(|_| "未找到内置适配器资源目录。".to_string())?;
        if sidecars_metadata.file_type().is_symlink() || !sidecars_metadata.is_dir() {
            return Err("内置适配器资源目录无效，已拒绝启动。".to_string());
        }
        let requested_root = sidecars_dir.join(ADAPTER_ID);
        let root_metadata = fs::symlink_metadata(&requested_root).map_err(|_| {
            "未找到内置抖音运行环境。请安装包含完整适配器运行时的客户端版本。".to_string()
        })?;
        if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
            return Err("内置适配器运行目录无效，已拒绝启动。".to_string());
        }
        let root = fs::canonicalize(&requested_root)
            .map_err(|_| "无法验证内置适配器运行目录。".to_string())?;

        let manifest_path = root.join(MANIFEST_NAME);
        let manifest_metadata = fs::symlink_metadata(&manifest_path)
            .map_err(|_| "内置适配器缺少运行时清单。".to_string())?;
        if manifest_metadata.file_type().is_symlink() || !manifest_metadata.is_file() {
            return Err("内置适配器运行时清单不是普通文件。".to_string());
        }
        let manifest_bytes =
            fs::read(&manifest_path).map_err(|_| "无法读取内置适配器运行时清单。".to_string())?;
        let manifest: RuntimeManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|_| "内置适配器运行时清单格式无效。".to_string())?;

        if manifest.schema_version != 2
            || manifest.adapter != ADAPTER_ID
            || manifest.upstream_commit != PINNED_UPSTREAM_COMMIT
            || manifest.python_version.trim().is_empty()
            || manifest.browser_version.trim().is_empty()
        {
            return Err("内置适配器版本或运行时清单不匹配。".to_string());
        }

        let python_executable =
            resolve_verified_file(&root, &manifest.python_executable, &manifest.sha256)?;
        let site_packages = resolve_verified_directory(&root, &manifest.site_packages)?;
        let adapter_working_directory =
            resolve_verified_directory(&root, &manifest.adapter_working_directory)?;
        let browser_root = resolve_verified_directory(&root, &manifest.browser_root)?;
        let browser_executable =
            resolve_verified_file(&root, &manifest.browser_executable, &manifest.sha256)?;
        if !browser_executable.starts_with(&browser_root) {
            return Err("内置 Chromium 可执行文件不在受信任的浏览器目录内。".to_string());
        }
        let browser_version = browser_version_probe(&browser_executable)?;
        if browser_version != manifest.browser_version {
            return Err("内置 Chromium 版本与运行时清单不一致。".to_string());
        }

        Ok(Self {
            python_executable,
            site_packages,
            adapter_working_directory,
            browser_root,
            browser_executable,
            python_version: manifest.python_version,
            browser_version,
        })
    }

    fn status(&self) -> RuntimeStatus {
        RuntimeStatus {
            available: true,
            adapter: ADAPTER_ID,
            upstream_commit: PINNED_UPSTREAM_COMMIT,
            python_version: Some(self.python_version.clone()),
            browser_version: Some(self.browser_version.clone()),
            reason: None,
        }
    }

    fn environment(
        &self,
        session: &crate::adapter_sessions::SessionLayout,
    ) -> Result<Vec<(OsString, OsString)>, String> {
        let app_data_dir = &session.session_dir;
        let app_data = ensure_private_subdirectory(app_data_dir, "appdata")?;
        let local_app_data = ensure_private_subdirectory(app_data_dir, "localappdata")?;
        let temporary = ensure_private_subdirectory(app_data_dir, "tmp")?;

        let mut path_entries = Vec::new();
        if let Some(parent) = self.python_executable.parent() {
            path_entries.push(parent.to_path_buf());
            if let Some(runtime_root) = parent.parent() {
                path_entries.push(runtime_root.to_path_buf());
            }
        }
        if let Some(parent) = self.browser_executable.parent() {
            path_entries.push(parent.to_path_buf());
        }
        let python_path = env::join_paths([
            session.config_dir.as_path(),
            self.site_packages.as_path(),
            self.adapter_working_directory.as_path(),
        ])
        .map_err(|_| "无法构建受限的 Python 模块路径。".to_string())?;

        #[cfg(windows)]
        {
            let system_root = env::var_os("SystemRoot")
                .or_else(|| env::var_os("WINDIR"))
                .ok_or_else(|| "Windows 系统运行目录不可用。".to_string())?;
            path_entries.push(PathBuf::from(&system_root).join("System32"));
        }

        #[cfg(not(windows))]
        {
            path_entries.push(PathBuf::from("/usr/bin"));
            path_entries.push(PathBuf::from("/bin"));
        }

        let path = env::join_paths(path_entries)
            .map_err(|_| "无法构建受限的 Sidecar PATH。".to_string())?;

        let mut values = vec![
            (OsString::from("PATH"), path),
            (
                OsString::from("HOME"),
                app_data_dir.as_os_str().to_os_string(),
            ),
            (OsString::from("PYTHONPATH"), python_path),
            (OsString::from("PYTHONUTF8"), OsString::from("1")),
            (OsString::from("PYTHONIOENCODING"), OsString::from("utf-8")),
            (OsString::from("PYTHONNOUSERSITE"), OsString::from("1")),
            (
                OsString::from("PLAYWRIGHT_BROWSERS_PATH"),
                self.browser_root.as_os_str().to_os_string(),
            ),
            (
                OsString::from("PATCHRIGHT_BROWSERS_PATH"),
                self.browser_root.as_os_str().to_os_string(),
            ),
            (
                OsString::from("ECW_CHROMIUM_EXECUTABLE"),
                self.browser_executable.as_os_str().to_os_string(),
            ),
            (
                OsString::from("APPDATA"),
                app_data.as_os_str().to_os_string(),
            ),
            (
                OsString::from("LOCALAPPDATA"),
                local_app_data.as_os_str().to_os_string(),
            ),
            (OsString::from("TMP"), temporary.as_os_str().to_os_string()),
            (OsString::from("TEMP"), temporary.as_os_str().to_os_string()),
            (
                OsString::from("TMPDIR"),
                temporary.as_os_str().to_os_string(),
            ),
        ];

        #[cfg(windows)]
        {
            let system_root = env::var_os("SystemRoot")
                .or_else(|| env::var_os("WINDIR"))
                .ok_or_else(|| "Windows 系统运行目录不可用。".to_string())?;
            values.push((OsString::from("SystemRoot"), system_root.clone()));
            values.push((OsString::from("WINDIR"), system_root.clone()));
            values.push((
                OsString::from("USERPROFILE"),
                app_data_dir.as_os_str().to_os_string(),
            ));
        }

        #[cfg(not(windows))]
        {
            values.push((
                OsString::from("USERPROFILE"),
                app_data_dir.as_os_str().to_os_string(),
            ));
        }

        Ok(values)
    }
}

#[cfg(not(windows))]
fn probe_browser_version(browser_executable: &Path) -> Result<String, String> {
    let output = Command::new(browser_executable)
        .arg("--version")
        .output()
        .map_err(|_| "无法启动内置 Chromium 浏览器，请检查安装完整性。".to_string())?;
    if !output.status.success() {
        return Err("内置 Chromium 版本检查失败，请检查安装完整性。".to_string());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let version = if stdout.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    let version = version.lines().last().unwrap_or_default().trim();
    if version.is_empty()
        || !(version.contains("Chrome") || version.contains("Chromium") || version.contains("Edge"))
    {
        return Err("内置浏览器不是受支持的 Chromium 系浏览器。".to_string());
    }
    Ok(version.to_string())
}

#[cfg(windows)]
fn probe_browser_version(browser_executable: &Path) -> Result<String, String> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt};

    #[link(name = "version")]
    unsafe extern "system" {
        #[link_name = "GetFileVersionInfoSizeW"]
        fn get_file_version_info_size_w(file_name: *const u16, handle: *mut u32) -> u32;
        #[link_name = "GetFileVersionInfoW"]
        fn get_file_version_info_w(
            file_name: *const u16,
            handle: u32,
            length: u32,
            data: *mut c_void,
        ) -> i32;
        #[link_name = "VerQueryValueW"]
        fn ver_query_value_w(
            block: *const c_void,
            sub_block: *const u16,
            value: *mut *mut c_void,
            length: *mut u32,
        ) -> i32;
    }

    let file_name = browser_executable
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mut ignored_handle = 0u32;
    let size = unsafe { get_file_version_info_size_w(file_name.as_ptr(), &mut ignored_handle) };
    if size == 0 {
        return Err("无法读取内置 Chromium 的 Windows 文件版本资源。".to_string());
    }

    let mut version_data = vec![0u8; size as usize];
    let loaded = unsafe {
        get_file_version_info_w(
            file_name.as_ptr(),
            0,
            size,
            version_data.as_mut_ptr().cast::<c_void>(),
        )
    };
    if loaded == 0 {
        return Err("无法加载内置 Chromium 的 Windows 文件版本资源。".to_string());
    }

    let sub_block = [b'\\' as u16, 0];
    let mut value = std::ptr::null_mut::<c_void>();
    let mut value_length = 0u32;
    let queried = unsafe {
        ver_query_value_w(
            version_data.as_ptr().cast::<c_void>(),
            sub_block.as_ptr(),
            &mut value,
            &mut value_length,
        )
    };
    if queried == 0 || value.is_null() || value_length < std::mem::size_of::<[u32; 13]>() as u32 {
        return Err("内置 Chromium 的 Windows 文件版本资源格式无效。".to_string());
    }

    let fixed_info = unsafe { &*value.cast::<[u32; 13]>() };
    if fixed_info[0] != 0xFEEF04BD {
        return Err("内置 Chromium 的 Windows 文件版本签名无效。".to_string());
    }

    let file_version_ms = fixed_info[2];
    let file_version_ls = fixed_info[3];
    Ok(format!(
        "{}.{}.{}.{}",
        (file_version_ms >> 16) & 0xFFFF,
        file_version_ms & 0xFFFF,
        (file_version_ls >> 16) & 0xFFFF,
        file_version_ls & 0xFFFF,
    ))
}

fn validate_relative_path(raw: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() || raw.contains('\\') || raw.contains(':') {
        return Err("运行时清单包含不安全的相对路径。".to_string());
    }
    let relative = Path::new(raw);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("运行时清单包含路径穿越或绝对路径。".to_string());
    }
    Ok(relative.to_path_buf())
}

fn resolve_verified_file(
    root: &Path,
    raw: &str,
    hashes: &BTreeMap<String, String>,
) -> Result<PathBuf, String> {
    let relative = validate_relative_path(raw)?;
    let path = resolve_without_symlinks(root, &relative)?;
    let metadata = fs::metadata(&path).map_err(|_| "内置运行时文件不可用。".to_string())?;
    if !metadata.is_file() {
        return Err("内置运行时文件类型无效。".to_string());
    }
    let expected = hashes
        .get(raw)
        .ok_or_else(|| "运行时清单缺少可执行文件 SHA-256。".to_string())?;
    let actual = sha256_file(&path)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err("内置运行时文件 SHA-256 校验失败。".to_string());
    }
    Ok(path)
}

fn resolve_verified_directory(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let relative = validate_relative_path(raw)?;
    let path = resolve_without_symlinks(root, &relative)?;
    let metadata = fs::metadata(&path).map_err(|_| "内置运行时目录不可用。".to_string())?;
    if !metadata.is_dir() {
        return Err("内置运行时目录类型无效。".to_string());
    }
    Ok(path)
}

fn resolve_without_symlinks(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err("运行时路径包含不安全的目录项。".to_string());
        };
        current.push(part);
        let metadata =
            fs::symlink_metadata(&current).map_err(|_| "内置运行时文件或目录缺失。".to_string())?;
        if metadata.file_type().is_symlink() {
            return Err("内置运行时不允许使用符号链接。".to_string());
        }
    }

    let canonical =
        fs::canonicalize(&current).map_err(|_| "无法解析内置运行时路径。".to_string())?;
    if !canonical.starts_with(root) {
        return Err("内置运行时路径超出受信任目录。".to_string());
    }
    Ok(canonical)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|_| "无法读取内置运行时文件。".to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| "无法校验内置运行时文件。".to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest.iter() {
        let value = *byte;
        encoded.push(HEX[(value >> 4) as usize] as char);
        encoded.push(HEX[(value & 0x0f) as usize] as char);
    }
    Ok(encoded)
}

fn ensure_private_subdirectory(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err("账号私有运行目录类型无效。".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&path).map_err(|_| "无法创建账号私有运行目录。".to_string())?;
        }
        Err(_) => return Err("无法检查账号私有运行目录。".to_string()),
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
            .map_err(|_| "无法设置账号私有运行目录权限。".to_string())?;
    }

    Ok(path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Login,
    Check,
}

impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Login => "douyin_login",
            Self::Check => "douyin_check",
        }
    }
}

struct LaunchSpec {
    account_alias: String,
    operation: Operation,
    executable: PathBuf,
    arguments: Vec<OsString>,
    working_directory: PathBuf,
    environment: Vec<(OsString, OsString)>,
    timeout: Duration,
    sensitive_paths: Vec<String>,
}

struct ActiveTask {
    snapshot: SidecarTaskSnapshot,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct SupervisorInner {
    active: Option<ActiveTask>,
    last: Option<SidecarTaskSnapshot>,
}

#[derive(Default)]
pub struct SidecarSupervisor {
    inner: Arc<Mutex<SupervisorInner>>,
}

impl SidecarSupervisor {
    pub fn snapshot(&self) -> Option<SidecarTaskSnapshot> {
        let inner = lock(&self.inner);
        inner
            .active
            .as_ref()
            .map(|active| active.snapshot.clone())
            .or_else(|| inner.last.clone())
    }

    pub fn cancel(&self, task_id: &str) -> Result<SidecarTaskSnapshot, String> {
        let mut inner = lock(&self.inner);
        let active = inner
            .active
            .as_mut()
            .ok_or_else(|| "当前没有正在运行的抖音任务。".to_string())?;
        if active.snapshot.task_id != task_id {
            return Err("任务编号已变化，请刷新任务状态后重试。".to_string());
        }
        active.cancel.store(true, Ordering::SeqCst);
        active.snapshot.state = SupervisorState::Stopping;
        active.snapshot.message = "正在停止抖音适配器任务...".to_string();
        Ok(active.snapshot.clone())
    }

    pub fn start_douyin_login(
        &self,
        resource_dir: &Path,
        app_data_dir: &Path,
        account_alias: &str,
    ) -> Result<SidecarTaskSnapshot, String> {
        self.start_douyin_operation(resource_dir, app_data_dir, account_alias, Operation::Login)
    }

    pub fn start_douyin_check(
        &self,
        resource_dir: &Path,
        app_data_dir: &Path,
        account_alias: &str,
    ) -> Result<SidecarTaskSnapshot, String> {
        self.start_douyin_operation(resource_dir, app_data_dir, account_alias, Operation::Check)
    }

    fn start_douyin_operation(
        &self,
        resource_dir: &Path,
        app_data_dir: &Path,
        account_alias: &str,
        operation: Operation,
    ) -> Result<SidecarTaskSnapshot, String> {
        let runtime = ManagedRuntime::discover(resource_dir)?;
        let session = crate::adapter_sessions::prepare_social_auto_upload_session(
            app_data_dir,
            "douyin",
            account_alias,
        )?;
        if operation == Operation::Check {
            let cookie_file = session
                .cookie_dir
                .join(format!("douyin_{}.json", session.upstream_account_id));
            match fs::symlink_metadata(&cookie_file) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return self.record_missing_douyin_login(account_alias);
                }
                Err(_) => return Err("无法检查本机抖音登录态文件。".to_string()),
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                    return Err("本机抖音登录态文件类型无效，已拒绝读取。".to_string());
                }
                Ok(_) => {}
            }
        }
        let environment = runtime.environment(&session)?;
        let mut arguments = vec![OsString::from("-m"), OsString::from("sau_cli")];
        match operation {
            Operation::Login => arguments.extend([
                OsString::from("douyin"),
                OsString::from("login"),
                OsString::from("--account"),
                OsString::from(session.upstream_account_id),
                OsString::from("--headed"),
            ]),
            Operation::Check => arguments.extend([
                OsString::from("douyin"),
                OsString::from("check"),
                OsString::from("--account"),
                OsString::from(session.upstream_account_id),
            ]),
        }

        self.start_process(LaunchSpec {
            account_alias: account_alias.to_string(),
            operation,
            executable: runtime.python_executable,
            arguments,
            working_directory: runtime.adapter_working_directory,
            environment,
            timeout: if operation == Operation::Login {
                LOGIN_TIMEOUT
            } else {
                CHECK_TIMEOUT
            },
            sensitive_paths: vec![
                session.session_dir.to_string_lossy().into_owned(),
                session.cookie_dir.to_string_lossy().into_owned(),
            ],
        })
    }

    fn record_missing_douyin_login(
        &self,
        account_alias: &str,
    ) -> Result<SidecarTaskSnapshot, String> {
        let mut inner = lock(&self.inner);
        if inner.active.is_some() {
            return Err("已有抖音适配器任务正在运行，请先等待结束或停止当前任务。".to_string());
        }
        let timestamp = now_ms();
        let sequence = TASK_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let snapshot = SidecarTaskSnapshot {
            task_id: format!("douyin-{}-{timestamp}-{sequence}", std::process::id()),
            account_alias: account_alias.to_string(),
            operation: Operation::Check.label().to_string(),
            state: SupervisorState::Ready,
            pid: None,
            started_at_ms: timestamp,
            finished_at_ms: Some(timestamp),
            exit_code: None,
            platform_status: Some("not_authenticated".to_string()),
            message: "本机尚未保存该账号的抖音登录态，请先登录。".to_string(),
            output_preview: String::new(),
        };
        inner.last = Some(snapshot.clone());
        Ok(snapshot)
    }

    fn start_process(&self, spec: LaunchSpec) -> Result<SidecarTaskSnapshot, String> {
        let sequence = TASK_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let started_at_ms = now_ms();
        let task_id = format!("douyin-{}-{started_at_ms}-{sequence}", std::process::id());
        let cancel = Arc::new(AtomicBool::new(false));
        let starting = SidecarTaskSnapshot {
            task_id: task_id.clone(),
            account_alias: spec.account_alias.clone(),
            operation: spec.operation.label().to_string(),
            state: SupervisorState::Starting,
            pid: None,
            started_at_ms,
            finished_at_ms: None,
            exit_code: None,
            platform_status: None,
            message: "正在启动抖音适配器...".to_string(),
            output_preview: String::new(),
        };

        {
            let mut inner = lock(&self.inner);
            if inner.active.is_some() {
                return Err("已有抖音适配器任务正在运行，请先等待结束或停止当前任务。".to_string());
            }
            inner.active = Some(ActiveTask {
                snapshot: starting.clone(),
                cancel: Arc::clone(&cancel),
            });
        }

        let mut command = Command::new(&spec.executable);
        command
            .args(&spec.arguments)
            .current_dir(&spec.working_directory)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in &spec.environment {
            command.env(key, value);
        }
        configure_process_group(&mut command);

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => {
                let mut failed = starting;
                failed.state = SupervisorState::Failed;
                failed.finished_at_ms = Some(now_ms());
                failed.message = "无法启动内置抖音运行环境。请检查安装完整性后重试。".to_string();
                let mut inner = lock(&self.inner);
                inner.active = None;
                inner.last = Some(failed);
                return Err("无法启动内置抖音运行环境。请检查安装完整性后重试。".to_string());
            }
        };

        let pid = child.id();
        let output = Arc::new(Mutex::new(OutputBuffer::new(spec.sensitive_paths)));
        let stdout_reader = child
            .stdout
            .take()
            .map(|reader| spawn_output_reader(reader, Arc::clone(&output)));
        let stderr_reader = child
            .stderr
            .take()
            .map(|reader| spawn_output_reader(reader, Arc::clone(&output)));

        let running = {
            let mut inner = lock(&self.inner);
            let Some(active) = inner.active.as_mut() else {
                terminate_process_tree(pid);
                return Err("Sidecar 任务状态已丢失，已请求终止进程。".to_string());
            };
            active.snapshot.pid = Some(pid);
            active.snapshot.state = SupervisorState::Running;
            active.snapshot.message = match spec.operation {
                Operation::Login => "抖音登录窗口已启动，请在打开的浏览器中完成登录。".to_string(),
                Operation::Check => "正在检查抖音账号登录状态...".to_string(),
            };
            active.snapshot.clone()
        };

        let weak_inner = Arc::downgrade(&self.inner);
        let context = MonitorContext {
            pid,
            task_id,
            operation: spec.operation,
            cancel,
            timeout: spec.timeout,
            output,
            stdout_reader,
            stderr_reader,
        };
        thread::spawn(move || monitor_process(weak_inner, child, context));

        Ok(running)
    }
}

impl Drop for SidecarSupervisor {
    fn drop(&mut self) {
        let pid = {
            let inner = lock(&self.inner);
            if let Some(active) = inner.active.as_ref() {
                active.cancel.store(true, Ordering::SeqCst);
                active.snapshot.pid
            } else {
                None
            }
        };
        if let Some(pid) = pid {
            terminate_process_tree(pid);
        }
    }
}

struct MonitorContext {
    pid: u32,
    task_id: String,
    operation: Operation,
    cancel: Arc<AtomicBool>,
    timeout: Duration,
    output: Arc<Mutex<OutputBuffer>>,
    stdout_reader: Option<JoinHandle<()>>,
    stderr_reader: Option<JoinHandle<()>>,
}

fn monitor_process(
    weak_inner: Weak<Mutex<SupervisorInner>>,
    mut child: Child,
    context: MonitorContext,
) {
    let MonitorContext {
        pid,
        task_id,
        operation,
        cancel,
        timeout,
        output,
        stdout_reader,
        stderr_reader,
    } = context;
    let started = Instant::now();
    let mut terminal_reason = None;
    let exit_status = loop {
        if cancel.load(Ordering::SeqCst) {
            terminal_reason = Some("cancelled");
            terminate_process_tree(pid);
            break child.wait().ok();
        }
        if started.elapsed() >= timeout {
            terminal_reason = Some("timed_out");
            terminate_process_tree(pid);
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(_) => {
                terminal_reason = Some("process_wait_error");
                terminate_process_tree(pid);
                break child.wait().ok();
            }
        }
    };

    // The adapter must not leave a detached browser or helper process behind after
    // the CLI exits. Unix process groups and Windows process-tree termination are
    // both scoped to the process created for this task.
    if terminal_reason.is_none() {
        terminate_process_tree(pid);
    }

    if let Some(reader) = stdout_reader {
        let _ = reader.join();
    }
    if let Some(reader) = stderr_reader {
        let _ = reader.join();
    }

    let output_preview = lock(&output).text.clone();
    let exit_code = exit_status.as_ref().and_then(|status| status.code());
    let process_succeeded = exit_status.as_ref().is_some_and(|status| status.success());
    let platform_status = match operation {
        Operation::Login if process_succeeded => {
            Some("login_flow_completed_check_required".to_string())
        }
        Operation::Check
            if process_succeeded
                && parse_check_status(&output_preview) == Some("authenticated") =>
        {
            Some("authenticated".to_string())
        }
        Operation::Check
            if parse_check_status(&output_preview) == Some("unknown") || process_succeeded =>
        {
            Some("unknown".to_string())
        }
        Operation::Check => None,
        _ => None,
    };

    let (state, message) = match terminal_reason {
        Some("cancelled") => (SupervisorState::Stopped, "抖音任务已停止。".to_string()),
        Some("timed_out") => (SupervisorState::Failed, "抖音任务超过允许时限，已终止进程。".to_string()),
        Some(_) => (SupervisorState::Failed, "抖音任务进程异常，未能确认执行结果。".to_string()),
        None if operation == Operation::Check && platform_status.as_deref() == Some("unknown") => {
            (
                SupervisorState::Ready,
                "上游未能确认登录态；可能是会话失效，也可能是网络或浏览器检查异常，请重新登录后再检查。".to_string(),
            )
        }
        None if operation == Operation::Check && platform_status.as_deref() == Some("authenticated") && process_succeeded => {
            (SupervisorState::Ready, "抖音登录状态有效。".to_string())
        }
        None if operation == Operation::Login && process_succeeded => {
            (SupervisorState::Ready, "登录流程已结束；请再执行一次登录状态检查，不会仅凭退出码认定登录成功。".to_string())
        }
        None if process_succeeded => (SupervisorState::Ready, "抖音适配器任务已完成。".to_string()),
        None => (SupervisorState::Failed, "抖音适配器返回异常结果，登录状态未知。".to_string()),
    };

    let mut snapshot = SidecarTaskSnapshot {
        task_id: task_id.clone(),
        account_alias: String::new(),
        operation: operation.label().to_string(),
        state,
        pid: Some(pid),
        started_at_ms: 0,
        finished_at_ms: Some(now_ms()),
        exit_code,
        platform_status,
        message,
        output_preview,
    };

    if let Some(inner) = weak_inner.upgrade() {
        let mut inner = lock(&inner);
        if inner
            .active
            .as_ref()
            .is_some_and(|active| active.snapshot.task_id == task_id)
        {
            if let Some(active) = inner.active.take() {
                snapshot.account_alias = active.snapshot.account_alias;
                snapshot.started_at_ms = active.snapshot.started_at_ms;
            }
        } else if let Some(previous) = inner.last.as_ref() {
            snapshot.account_alias = previous.account_alias.clone();
            snapshot.started_at_ms = previous.started_at_ms;
        }
        inner.last = Some(snapshot);
    }
}

fn parse_check_status(output: &str) -> Option<&'static str> {
    for line in output.lines().rev() {
        match line.trim() {
            "valid" => return Some("authenticated"),
            "invalid" => return Some("unknown"),
            _ => {}
        }
    }
    None
}

#[derive(Default)]
struct OutputBuffer {
    text: String,
    truncated: bool,
    sensitive_paths: Vec<String>,
}

impl OutputBuffer {
    fn new(sensitive_paths: Vec<String>) -> Self {
        Self {
            text: String::new(),
            truncated: false,
            sensitive_paths,
        }
    }

    fn push_line(&mut self, line: &[u8]) {
        let decoded = String::from_utf8_lossy(line);
        let sanitized = redact_line(&decoded, &self.sensitive_paths);
        if self.text.len() + sanitized.len() + 1 > MAX_OUTPUT_BYTES {
            if !self.truncated {
                self.text.push_str("\n[后续输出已截断]");
                self.truncated = true;
            }
            return;
        }
        self.text.push_str(&sanitized);
        self.text.push('\n');
    }
}

fn redact_line(line: &str, sensitive_paths: &[String]) -> String {
    if sensitive_paths
        .iter()
        .any(|path| !path.is_empty() && line.contains(path))
    {
        return "[账号私有路径已脱敏]".to_string();
    }

    let lower = line.to_ascii_lowercase();
    let sensitive_markers = [
        "cookie",
        "authorization",
        "bearer ",
        "access_token",
        "refresh_token",
        "password",
        "app_secret",
        "appsecret",
        "verify_code",
        "verifycode",
        "sessionid",
        "session_id",
        "token=",
    ];
    if sensitive_markers
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return "[敏感输出已脱敏]".to_string();
    }

    line.split_whitespace()
        .map(redact_token)
        .collect::<Vec<_>>()
        .join(" ")
}

fn redact_token(token: &str) -> String {
    if token.contains('@') && token.rsplit_once('.').is_some() {
        return "[邮箱已脱敏]".to_string();
    }

    let (prefix, value) = token.split_once('=').unwrap_or(("", token));
    let value = value.trim_matches(|character| matches!(character, ',' | ';' | '.'));
    let digits = value.chars().filter(char::is_ascii_digit).count();
    if digits >= 10
        && value.chars().all(|character| {
            character.is_ascii_digit() || matches!(character, '+' | '-' | '(' | ')' | ':')
        })
    {
        return if prefix.is_empty() {
            "[手机号已脱敏]".to_string()
        } else {
            format!("{prefix}=[手机号已脱敏]")
        };
    }

    if let Some(index) = token.find("https://").or_else(|| token.find("http://")) {
        let prefix = &token[..index];
        let url = &token[index..];
        if let Some(query_index) = url.find(['?', '#']) {
            return format!("{prefix}{}?[查询参数已脱敏]", &url[..query_index]);
        }
    }
    token.to_string()
}

fn spawn_output_reader<R>(reader: R, output: Arc<Mutex<OutputBuffer>>) -> JoinHandle<()>
where
    R: Read + Send + 'static,
{
    thread::spawn(move || {
        let mut reader = reader;
        let mut chunk = [0_u8; 4096];
        let mut line = Vec::with_capacity(1024);
        let mut oversized = false;

        loop {
            let count = match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(count) => count,
            };

            for byte in &chunk[..count] {
                if *byte == b'\n' {
                    if oversized {
                        lock(&output).push_line("[超长输出行已省略]".as_bytes());
                    } else {
                        lock(&output).push_line(&line);
                    }
                    line.clear();
                    oversized = false;
                } else if !oversized {
                    if line.len() < MAX_OUTPUT_LINE_BYTES {
                        line.push(*byte);
                    } else {
                        line.clear();
                        oversized = true;
                    }
                }
            }
        }

        if oversized {
            lock(&output).push_line("[超长输出行已省略]".as_bytes());
        } else if !line.is_empty() {
            lock(&output).push_line(&line);
        }
    })
}

fn configure_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
}

#[cfg(unix)]
fn terminate_process_tree(pid: u32) {
    use std::os::raw::c_int;
    const SIGTERM: c_int = 15;
    const SIGKILL: c_int = 9;

    unsafe extern "C" {
        fn kill(pid: c_int, signal: c_int) -> c_int;
    }

    let process_group = -(pid as c_int);
    unsafe {
        let _ = kill(process_group, SIGTERM);
    }
    thread::sleep(Duration::from_millis(500));
    unsafe {
        let _ = kill(process_group, SIGKILL);
    }
}

#[cfg(windows)]
fn terminate_process_tree(pid: u32) {
    let system_root = env::var_os("SystemRoot")
        .or_else(|| env::var_os("WINDIR"))
        .unwrap_or_else(|| OsString::from(r"C:\Windows"));
    let taskkill = PathBuf::from(system_root)
        .join("System32")
        .join("taskkill.exe");
    let _ = Command::new(taskkill)
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(unix, windows)))]
fn terminate_process_tree(pid: u32) {
    let _ = pid;
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn runtime_status(resource_dir: &Path) -> RuntimeStatus {
    match ManagedRuntime::discover(resource_dir) {
        Ok(runtime) => runtime.status(),
        Err(reason) => RuntimeStatus::unavailable(reason),
    }
}

#[cfg(test)]
fn process_is_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        use std::os::raw::c_int;
        unsafe extern "C" {
            fn kill(pid: c_int, signal: c_int) -> c_int;
        }
        unsafe { kill(pid as c_int, 0) == 0 }
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        type Handle = *mut c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            #[link_name = "OpenProcess"]
            fn open_process(access: u32, inherit: i32, process_id: u32) -> Handle;
            #[link_name = "GetExitCodeProcess"]
            fn get_exit_code_process(process: Handle, exit_code: *mut u32) -> i32;
            #[link_name = "CloseHandle"]
            fn close_handle(object: Handle) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        unsafe {
            let handle = open_process(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut exit_code = 0;
            let success = get_exit_code_process(handle, &mut exit_code) != 0;
            let _ = close_handle(handle);
            success && exit_code == STILL_ACTIVE
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn file_hash(path: &Path) -> String {
        sha256_file(path).expect("hash test runtime file")
    }

    fn discover_test_runtime(resource_dir: &Path) -> Result<ManagedRuntime, String> {
        ManagedRuntime::discover_with_browser_probe(resource_dir, |_| {
            Ok("Chromium 131.0.6778.0".to_string())
        })
    }

    fn create_runtime(resource_dir: &Path) -> PathBuf {
        let root = resource_dir.join("sidecars").join(ADAPTER_ID);
        fs::create_dir_all(root.join("python")).expect("create python dir");
        fs::create_dir_all(root.join("site-packages")).expect("create site-packages dir");
        fs::create_dir_all(root.join("adapter")).expect("create adapter dir");
        fs::create_dir_all(root.join("browser")).expect("create browser dir");
        fs::write(root.join("python").join("python"), b"python-runtime").expect("write python");
        fs::write(root.join("browser").join("chromium"), b"chromium-runtime")
            .expect("write chromium");

        let mut sha256 = BTreeMap::new();
        for relative in ["python/python", "browser/chromium"] {
            sha256.insert(relative.to_string(), file_hash(&root.join(relative)));
        }

        let manifest = RuntimeManifest {
            schema_version: 2,
            adapter: ADAPTER_ID.to_string(),
            upstream_commit: PINNED_UPSTREAM_COMMIT.to_string(),
            python_version: "3.12.10".to_string(),
            browser_version: "Chromium 131.0.6778.0".to_string(),
            python_executable: "python/python".to_string(),
            site_packages: "site-packages".to_string(),
            adapter_working_directory: "adapter".to_string(),
            browser_root: "browser".to_string(),
            browser_executable: "browser/chromium".to_string(),
            sha256,
        };
        fs::write(
            root.join(MANIFEST_NAME),
            serde_json::to_vec_pretty(&manifest).expect("serialize runtime manifest"),
        )
        .expect("write runtime manifest");
        fs::canonicalize(root).expect("canonicalize test runtime root")
    }

    fn fake_process_spec(mode: &str, timeout: Duration, pid_file: Option<&Path>) -> LaunchSpec {
        let executable = env::current_exe().expect("current test executable");
        let working_directory = executable
            .parent()
            .expect("test executable directory")
            .to_path_buf();
        let mut environment = vec![(
            OsString::from("ECW_FAKE_SIDECAR_MODE"),
            OsString::from(mode),
        )];
        if let Some(path) = pid_file {
            environment.push((
                OsString::from("ECW_FAKE_SIDECAR_CHILD_PID_FILE"),
                path.as_os_str().to_os_string(),
            ));
        }
        LaunchSpec {
            account_alias: "test-account".to_string(),
            operation: Operation::Login,
            executable,
            arguments: vec![
                OsString::from("--exact"),
                OsString::from("sidecar::tests::fake_sidecar_child"),
                OsString::from("--nocapture"),
            ],
            working_directory,
            environment,
            timeout,
            sensitive_paths: Vec::new(),
        }
    }

    fn wait_for_terminal(supervisor: &SidecarSupervisor, task_id: &str) -> SidecarTaskSnapshot {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(snapshot) = supervisor.snapshot()
                && snapshot.task_id == task_id
                && matches!(
                    snapshot.state,
                    SupervisorState::Stopped | SupervisorState::Ready | SupervisorState::Failed
                )
            {
                return snapshot;
            }
            assert!(
                Instant::now() < deadline,
                "sidecar task did not reach a terminal state"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn fake_sidecar_child() {
        let Ok(mode) = env::var("ECW_FAKE_SIDECAR_MODE") else {
            return;
        };
        println!("Authorization: Bearer do-not-leak-this-token");
        println!("contact operator@example.invalid");
        println!("open https://example.invalid/path?account=private-value");

        if mode == "tree" || mode == "timeout-tree" || mode == "drop-tree" {
            let executable = env::current_exe().expect("current test executable");
            let pid_file = env::var_os("ECW_FAKE_SIDECAR_CHILD_PID_FILE").expect("child pid file");
            let mut child = Command::new(executable)
                .args([
                    "--exact",
                    "sidecar::tests::fake_sidecar_child",
                    "--nocapture",
                ])
                .env_clear()
                .env("ECW_FAKE_SIDECAR_MODE", "child")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn fake grandchild");
            fs::write(pid_file, child.id().to_string()).expect("write grandchild pid");
            loop {
                if child.try_wait().expect("poll fake grandchild").is_some() {
                    panic!("fake grandchild exited unexpectedly");
                }
                thread::sleep(Duration::from_secs(1));
            }
        }

        if mode == "short" {
            println!("valid");
            return;
        }

        loop {
            thread::sleep(Duration::from_secs(1));
        }
    }

    #[test]
    fn sha256_encoder_matches_the_standard_abc_vector() {
        let directory = tempdir().expect("sha256 test directory");
        let path = directory.path().join("abc.txt");
        fs::write(&path, b"abc").expect("write sha256 test vector");
        assert_eq!(
            sha256_file(&path).expect("hash abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_browser_version_probe_reads_pe_metadata_without_launching_the_binary() {
        let system_root = env::var_os("SystemRoot").expect("Windows system root");
        let kernel32 = PathBuf::from(system_root)
            .join("System32")
            .join("kernel32.dll");
        let version = probe_browser_version(&kernel32).expect("read Windows PE version resource");
        let parts = version.split('.').collect::<Vec<_>>();
        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|part| part.parse::<u32>().is_ok()));
    }

    #[test]
    fn runtime_requires_pinned_manifest_and_hashes() {
        let directory = tempdir().expect("resource directory");
        let root = create_runtime(directory.path());
        let runtime = discover_test_runtime(directory.path()).expect("discover runtime");
        assert_eq!(runtime.python_executable, root.join("python/python"));
        assert_eq!(runtime.site_packages, root.join("site-packages"));
        assert_eq!(runtime.browser_root, root.join("browser"));
        assert_eq!(runtime.python_version, "3.12.10");
        assert_eq!(runtime.browser_version, "Chromium 131.0.6778.0");
    }

    #[test]
    fn runtime_environment_is_allowlisted_and_uses_private_account_paths() {
        let directory = tempdir().expect("resource directory");
        let root = create_runtime(directory.path());
        let runtime = discover_test_runtime(directory.path()).expect("discover runtime");
        let app_data = tempdir().expect("app data directory");
        let session = crate::adapter_sessions::prepare_social_auto_upload_session(
            app_data.path(),
            "douyin",
            "test-account",
        )
        .expect("prepare isolated account session");
        let environment = runtime.environment(&session).expect("build environment");
        let value = |name: &str| {
            environment
                .iter()
                .find(|(key, _)| key.to_string_lossy() == name)
                .map(|(_, value)| value.to_string_lossy().into_owned())
        };

        assert_eq!(value("PYTHONUTF8").as_deref(), Some("1"));
        assert_eq!(value("PYTHONNOUSERSITE").as_deref(), Some("1"));
        let expected_python_path = env::join_paths([
            session.config_dir.as_path(),
            root.join("site-packages").as_path(),
            root.join("adapter").as_path(),
        ])
        .expect("join expected Python module paths");
        assert_eq!(
            value("PYTHONPATH").as_deref(),
            Some(expected_python_path.to_string_lossy().as_ref())
        );
        let expected_browser_root = fs::canonicalize(
            directory
                .path()
                .join("sidecars")
                .join(ADAPTER_ID)
                .join("browser"),
        )
        .expect("canonicalize expected browser root");
        assert_eq!(
            value("PLAYWRIGHT_BROWSERS_PATH").as_deref(),
            Some(expected_browser_root.to_string_lossy().as_ref())
        );
        assert_eq!(
            value("PATCHRIGHT_BROWSERS_PATH").as_deref(),
            Some(expected_browser_root.to_string_lossy().as_ref())
        );
        assert_eq!(
            value("ECW_CHROMIUM_EXECUTABLE").as_deref(),
            Some(root.join("browser/chromium").to_string_lossy().as_ref())
        );
        assert!(value("AWS_SECRET_ACCESS_KEY").is_none());
        assert!(value("DOUYIN_COOKIE").is_none());
    }

    #[test]
    fn missing_cookie_is_reported_as_not_authenticated_without_starting_a_process() {
        let supervisor = SidecarSupervisor::default();
        let snapshot = supervisor
            .record_missing_douyin_login("test-account")
            .expect("record missing login state");
        assert_eq!(snapshot.state, SupervisorState::Ready);
        assert_eq!(
            snapshot.platform_status.as_deref(),
            Some("not_authenticated")
        );
        assert!(snapshot.pid.is_none());
        assert!(snapshot.message.contains("尚未保存"));
    }

    #[test]
    fn runtime_rejects_hash_mismatch_and_path_traversal() {
        let directory = tempdir().expect("resource directory");
        let root = create_runtime(directory.path());
        fs::write(root.join("browser/chromium"), b"tampered-browser").expect("tamper browser");
        assert!(discover_test_runtime(directory.path()).is_err());

        let mut manifest: RuntimeManifest =
            serde_json::from_slice(&fs::read(root.join(MANIFEST_NAME)).expect("read manifest"))
                .expect("parse manifest");
        manifest.browser_executable = "../outside/chromium".to_string();
        fs::write(
            root.join(MANIFEST_NAME),
            serde_json::to_vec(&manifest).expect("serialize manifest"),
        )
        .expect("write traversal manifest");
        assert!(discover_test_runtime(directory.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn runtime_rejects_symlinked_executables() {
        use std::os::unix::fs::symlink;

        let directory = tempdir().expect("resource directory");
        let root = create_runtime(directory.path());
        let outside = directory.path().join("outside-python");
        fs::write(&outside, b"outside").expect("write outside file");
        fs::remove_file(root.join("python/python")).expect("remove python");
        symlink(&outside, root.join("python/python")).expect("create python symlink");
        assert!(discover_test_runtime(directory.path()).is_err());
    }

    #[test]
    fn output_redaction_removes_secrets_personal_identifiers_and_url_queries() {
        assert_eq!(
            redact_line("Authorization: Bearer private-token", &[]),
            "[敏感输出已脱敏]"
        );
        let email = redact_line("contact operator@example.invalid", &[]);
        assert!(!email.contains("operator@example.invalid"));
        assert!(email.contains("[邮箱已脱敏]"));
        let phone = redact_line("phone=+8613800138000", &[]);
        assert!(!phone.contains("13800138000"));
        assert!(phone.contains("[手机号已脱敏]"));
        let url = redact_line("open https://example.invalid/path?campaign=private", &[]);
        assert!(!url.contains("campaign=private"));
        assert!(url.contains("[查询参数已脱敏]"));
        let embedded_url = redact_line(
            "request_url=https://example.invalid/path?account=private",
            &[],
        );
        assert!(!embedded_url.contains("account=private"));
        assert!(embedded_url.contains("[查询参数已脱敏]"));
    }

    #[test]
    fn check_status_requires_an_explicit_upstream_result() {
        assert_eq!(
            parse_check_status("log line\nvalid\n"),
            Some("authenticated")
        );
        assert_eq!(parse_check_status("log line\ninvalid\n"), Some("unknown"));
        assert_eq!(parse_check_status("process exited 0\n"), None);
    }

    #[test]
    fn supervisor_rejects_duplicate_active_tasks() {
        let supervisor = SidecarSupervisor::default();
        let first = supervisor
            .start_process(fake_process_spec("sleep", Duration::from_secs(30), None))
            .expect("start first task");
        let second =
            supervisor.start_process(fake_process_spec("sleep", Duration::from_secs(30), None));
        assert!(second.is_err());
        supervisor
            .cancel(&first.task_id)
            .expect("cancel first task");
        let stopped = wait_for_terminal(&supervisor, &first.task_id);
        assert_eq!(stopped.state, SupervisorState::Stopped);
    }

    #[test]
    fn supervisor_timeout_terminates_process_tree_and_redacts_output() {
        let directory = tempdir().expect("test temp directory");
        let pid_file = directory.path().join("timeout-grandchild.pid");
        let supervisor = SidecarSupervisor::default();
        let task = supervisor
            .start_process(fake_process_spec(
                "timeout-tree",
                Duration::from_millis(700),
                Some(&pid_file),
            ))
            .expect("start timeout process tree");
        let pid_deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.is_file() {
            assert!(
                Instant::now() < pid_deadline,
                "timeout grandchild was not started"
            );
            thread::sleep(Duration::from_millis(25));
        }
        let child_pid: u32 = fs::read_to_string(&pid_file)
            .expect("read timeout child pid")
            .parse()
            .expect("parse timeout child pid");
        let finished = wait_for_terminal(&supervisor, &task.task_id);
        assert_eq!(finished.state, SupervisorState::Failed);
        assert!(finished.message.contains("超过允许时限"));
        assert!(!finished.output_preview.contains("do-not-leak-this-token"));
        assert!(!finished.output_preview.contains("operator@example.invalid"));
        assert!(finished.output_preview.contains("[敏感输出已脱敏]"));
        let child_deadline = Instant::now() + Duration::from_secs(5);
        while process_is_alive(child_pid) && Instant::now() < child_deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            !process_is_alive(child_pid),
            "timeout left a child process alive"
        );
    }

    #[test]
    fn dropping_supervisor_terminates_process_tree_on_application_shutdown() {
        let directory = tempdir().expect("test temp directory");
        let pid_file = directory.path().join("drop-grandchild.pid");
        let supervisor = SidecarSupervisor::default();
        let task = supervisor
            .start_process(fake_process_spec(
                "drop-tree",
                Duration::from_secs(30),
                Some(&pid_file),
            ))
            .expect("start shutdown process tree");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.is_file() {
            assert!(
                Instant::now() < deadline,
                "shutdown grandchild was not started"
            );
            thread::sleep(Duration::from_millis(25));
        }
        let child_pid: u32 = fs::read_to_string(&pid_file)
            .expect("read shutdown child pid")
            .parse()
            .expect("parse shutdown child pid");
        let parent_pid = task.pid.expect("sidecar parent pid");

        drop(supervisor);

        let exit_deadline = Instant::now() + Duration::from_secs(5);
        while (process_is_alive(parent_pid) || process_is_alive(child_pid))
            && Instant::now() < exit_deadline
        {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            !process_is_alive(parent_pid),
            "application shutdown left sidecar alive"
        );
        assert!(
            !process_is_alive(child_pid),
            "application shutdown left grandchild alive"
        );
    }

    #[test]
    fn supervisor_cancellation_terminates_parent_and_child_processes() {
        let directory = tempdir().expect("test temp directory");
        let pid_file = directory.path().join("grandchild.pid");
        let supervisor = SidecarSupervisor::default();
        let task = supervisor
            .start_process(fake_process_spec(
                "tree",
                Duration::from_secs(30),
                Some(&pid_file),
            ))
            .expect("start process tree");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.is_file() {
            assert!(
                Instant::now() < deadline,
                "fake child process was not started"
            );
            thread::sleep(Duration::from_millis(25));
        }
        let child_pid: u32 = fs::read_to_string(&pid_file)
            .expect("read child pid")
            .parse()
            .expect("parse child pid");

        supervisor
            .cancel(&task.task_id)
            .expect("cancel process tree");
        let finished = wait_for_terminal(&supervisor, &task.task_id);
        assert_eq!(finished.state, SupervisorState::Stopped);
        assert!(!process_is_alive(task.pid.expect("sidecar pid")));
        let child_deadline = Instant::now() + Duration::from_secs(5);
        while process_is_alive(child_pid) && Instant::now() < child_deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            !process_is_alive(child_pid),
            "sidecar grandchild remained alive"
        );
    }
}
