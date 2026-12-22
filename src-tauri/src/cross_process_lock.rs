use std::fs::{self, File, OpenOptions, TryLockError};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, Copy)]
pub(crate) enum LockDomain {
    DatabaseInitialization,
    ReviewQuery,
    MediaMutation,
}

impl LockDomain {
    fn file_name(self) -> &'static str {
        match self {
            Self::DatabaseInitialization => ".database-initialization.lock",
            Self::ReviewQuery => ".taobao-review-query.lock",
            Self::MediaMutation => ".taobao-media-mutation.lock",
        }
    }

    fn busy_message(self) -> &'static str {
        match self {
            Self::DatabaseInitialization => "另一个应用进程正在初始化本地数据库，请稍后重试",
            Self::ReviewQuery => "另一个应用进程正在查询或清除淘宝评价数据，请稍后重试",
            Self::MediaMutation => "另一个应用进程正在处理媒体或素材目录，请稍后重试",
        }
    }

    fn error_context(self) -> &'static str {
        match self {
            Self::DatabaseInitialization => "无法建立数据库初始化跨进程锁",
            Self::ReviewQuery => "无法建立淘宝评价数据跨进程锁",
            Self::MediaMutation => "无法建立媒体数据跨进程锁",
        }
    }
}

fn open_lock_file(app_data_dir: &Path, domain: LockDomain) -> Result<File, String> {
    let database_dir = app_data_dir.join("database");
    let metadata = fs::symlink_metadata(&database_dir)
        .map_err(|_| "应用数据库目录不可用，无法建立跨进程锁".to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("应用数据库目录必须是普通文件夹，无法建立跨进程锁".to_string());
    }

    let lock_path = database_dir.join(domain.file_name());
    match fs::symlink_metadata(&lock_path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err("跨进程锁文件必须是普通文件".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("无法检查跨进程锁文件".to_string()),
    }

    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);

    let file = options
        .open(&lock_path)
        .map_err(|_| format!("{}：无法打开锁文件", domain.error_context()))?;

    #[cfg(unix)]
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600))
        .map_err(|_| format!("{}：无法设置锁文件权限", domain.error_context()))?;

    Ok(file)
}

/// An OS-backed exclusive lock shared by all processes using the same app-data
/// directory. The lock file is intentionally never removed: unlinking a locked
/// file can let another process create a second inode and bypass the lock.
pub(crate) struct CrossProcessPermit {
    _file: File,
}

impl CrossProcessPermit {
    /// Acquires a lock without waiting. Use for user-triggered operations that
    /// should return a retryable busy message instead of blocking the UI.
    pub(crate) fn acquire(app_data_dir: &Path, domain: LockDomain) -> Result<Self, String> {
        Self::try_acquire(app_data_dir, domain)?.ok_or_else(|| domain.busy_message().to_string())
    }

    /// Attempts to acquire a lock without waiting and distinguishes contention
    /// from filesystem/OS errors so read-only callers can proceed safely.
    pub(crate) fn try_acquire(
        app_data_dir: &Path,
        domain: LockDomain,
    ) -> Result<Option<Self>, String> {
        let file = open_lock_file(app_data_dir, domain)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(format!("{}：{}", domain.error_context(), error.kind()))
            }
        }
    }

    /// Waits for a previous process to finish database initialization. This is
    /// only used for short startup/migration work, never for network requests.
    pub(crate) fn acquire_wait(app_data_dir: &Path, domain: LockDomain) -> Result<Self, String> {
        let file = open_lock_file(app_data_dir, domain)?;
        file.lock()
            .map_err(|error| format!("{}：{}", domain.error_context(), error.kind()))?;
        Ok(Self { _file: file })
    }
}

impl Drop for CrossProcessPermit {
    fn drop(&mut self) {
        let _ = self._file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::{CrossProcessPermit, LockDomain};
    use std::process::Command;
    use tempfile::tempdir;

    const CHILD_LOCK_TEST_DIR: &str = "ECW_CROSS_PROCESS_LOCK_TEST_DIR";

    #[test]
    fn file_lock_is_exclusive_across_processes_and_releases_on_drop() {
        if let Some(path) = std::env::var_os(CHILD_LOCK_TEST_DIR) {
            let directory = std::path::Path::new(&path);
            assert!(
                CrossProcessPermit::try_acquire(directory, LockDomain::ReviewQuery)
                    .expect("nonblocking lock attempt")
                    .is_none(),
                "a busy cross-process lock should be reported as contention"
            );
            let result = CrossProcessPermit::acquire(directory, LockDomain::ReviewQuery);
            let message = match result {
                Err(message) => message,
                Ok(_) => panic!("a child process must not bypass a held OS lock"),
            };
            assert!(
                message.contains("另一个应用进程"),
                "expected an OS lock conflict, got: {message}"
            );
            return;
        }

        let directory = tempdir().expect("app data directory");
        std::fs::create_dir_all(directory.path().join("database")).expect("database directory");
        let permit = CrossProcessPermit::acquire(directory.path(), LockDomain::ReviewQuery)
            .expect("parent process lock");

        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "cross_process_lock::tests::file_lock_is_exclusive_across_processes_and_releases_on_drop",
                "--nocapture",
            ])
            .env(CHILD_LOCK_TEST_DIR, directory.path())
            .output()
            .expect("spawn child test process");
        assert!(
            output.status.success(),
            "child process lock test failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "the child test must actually execute: {}",
            String::from_utf8_lossy(&output.stdout)
        );

        drop(permit);
        let second = CrossProcessPermit::acquire(directory.path(), LockDomain::ReviewQuery)
            .expect("lock should be released when the owning process drops its file handle");
        drop(second);
    }

    #[test]
    fn file_lock_is_released_when_the_owning_process_exits() {
        const CHILD_EXIT_LOCK_DIR: &str = "ECW_CROSS_PROCESS_LOCK_EXIT_DIR";
        const CHILD_EXIT_LOCK_SIGNAL: &str = "ECW_CROSS_PROCESS_LOCK_EXIT_SIGNAL";
        if let Some(path) = std::env::var_os(CHILD_EXIT_LOCK_DIR) {
            let _permit =
                CrossProcessPermit::acquire(std::path::Path::new(&path), LockDomain::MediaMutation)
                    .expect("child process lock");
            let signal = std::env::var_os(CHILD_EXIT_LOCK_SIGNAL).expect("child signal path");
            std::fs::write(signal, b"locked").expect("write child lock signal");
            // Deliberately bypass Rust Drop to verify the operating system
            // releases the file lock when the process exits.
            std::process::exit(0);
        }

        let directory = tempdir().expect("app data directory");
        std::fs::create_dir_all(directory.path().join("database")).expect("database directory");
        let signal = directory.path().join("child-locked");
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "cross_process_lock::tests::file_lock_is_released_when_the_owning_process_exits",
                "--nocapture",
            ])
            .env(CHILD_EXIT_LOCK_DIR, directory.path())
            .env(CHILD_EXIT_LOCK_SIGNAL, &signal)
            .output()
            .expect("spawn lock-owning child process");
        assert!(
            output.status.success(),
            "child lock owner failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            signal.exists(),
            "child process must acquire the lock before exit"
        );

        let permit = CrossProcessPermit::acquire(directory.path(), LockDomain::MediaMutation)
            .expect("OS must release the lock after child process exit");
        drop(permit);
    }

    #[test]
    fn database_initialization_waits_for_another_process() {
        const CHILD_INIT_LOCK_DIR: &str = "ECW_DATABASE_LOCK_WAIT_DIR";
        const CHILD_INIT_SIGNAL: &str = "ECW_DATABASE_LOCK_WAIT_SIGNAL";
        if let Some(path) = std::env::var_os(CHILD_INIT_LOCK_DIR) {
            let signal = std::env::var_os(CHILD_INIT_SIGNAL).expect("child signal path");
            std::fs::write(signal, b"waiting").expect("write child readiness signal");
            let _permit = CrossProcessPermit::acquire_wait(
                std::path::Path::new(&path),
                LockDomain::DatabaseInitialization,
            )
            .expect("wait for parent database initialization lock");
            return;
        }

        let directory = tempdir().expect("app data directory");
        std::fs::create_dir_all(directory.path().join("database")).expect("database directory");
        let signal = directory.path().join("child-waiting");
        let permit =
            CrossProcessPermit::acquire(directory.path(), LockDomain::DatabaseInitialization)
                .expect("parent initialization lock");

        let mut child = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "cross_process_lock::tests::database_initialization_waits_for_another_process",
                "--nocapture",
            ])
            .env(CHILD_INIT_LOCK_DIR, directory.path())
            .env(CHILD_INIT_SIGNAL, &signal)
            .spawn()
            .expect("spawn initialization child process");

        let mut signalled = false;
        for _ in 0..500 {
            if signal.exists() {
                signalled = true;
                break;
            }
            if let Some(status) = child.try_wait().expect("poll child process") {
                panic!("child exited before attempting the initialization lock: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !signalled {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child process did not reach the initialization lock");
        }

        for _ in 0..50 {
            if let Some(status) = child.try_wait().expect("poll blocked child process") {
                panic!("initialization lock should block the child process: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        drop(permit);
        let status = child.wait().expect("wait for initialization child");
        assert!(
            status.success(),
            "child failed after lock release: {status}"
        );
    }

    #[test]
    fn lock_domains_are_independent_and_release_after_drop() {
        let directory = tempdir().expect("app data directory");
        std::fs::create_dir_all(directory.path().join("database")).expect("database directory");

        let initialization =
            CrossProcessPermit::acquire(directory.path(), LockDomain::DatabaseInitialization)
                .expect("initialization lock");
        let query = CrossProcessPermit::acquire(directory.path(), LockDomain::ReviewQuery)
            .expect("query lock");
        let media = CrossProcessPermit::acquire(directory.path(), LockDomain::MediaMutation)
            .expect("media lock");

        assert!(
            CrossProcessPermit::acquire(directory.path(), LockDomain::DatabaseInitialization)
                .is_err()
        );
        assert!(CrossProcessPermit::acquire(directory.path(), LockDomain::ReviewQuery).is_err());
        assert!(CrossProcessPermit::acquire(directory.path(), LockDomain::MediaMutation).is_err());

        drop((initialization, query, media));
        assert!(
            CrossProcessPermit::acquire(directory.path(), LockDomain::DatabaseInitialization)
                .is_ok()
        );
        assert!(CrossProcessPermit::acquire(directory.path(), LockDomain::ReviewQuery).is_ok());
        assert!(CrossProcessPermit::acquire(directory.path(), LockDomain::MediaMutation).is_ok());
    }

    #[test]
    fn refuses_symlinked_database_directory() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let directory = tempdir().expect("app data directory");
            let target = tempdir().expect("database target");
            symlink(target.path(), directory.path().join("database"))
                .expect("create database directory symlink");
            assert!(
                CrossProcessPermit::acquire(directory.path(), LockDomain::ReviewQuery).is_err()
            );
        }
    }
}
