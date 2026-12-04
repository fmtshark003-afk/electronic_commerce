use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;

const MAX_ATOMIC_WRITE_BYTES: usize = 64 * 1024 * 1024;
const ATOMIC_TEMP_PREFIX: &str = ".ecom-workbench-atomic-";
const ATOMIC_TEMP_SUFFIX: &str = ".tmp";
const MAX_TEMP_CLEANUP_ENTRIES: usize = 10_000;
const MAX_TEMP_CLEANUP_DEPTH: usize = 6;

pub fn atomic_write(
    workspace_root: &Path,
    relative_path: &str,
    contents: &[u8],
) -> Result<PathBuf, String> {
    atomic_write_inner(workspace_root, relative_path, contents, false)
}

pub fn atomic_replace(
    workspace_root: &Path,
    relative_path: &str,
    contents: &[u8],
) -> Result<PathBuf, String> {
    atomic_write_inner(workspace_root, relative_path, contents, true)
}

/// Removes only stale temporary files created by this module. This recovers
/// disk space after an abrupt process exit that bypassed NamedTempFile::drop.
pub fn cleanup_stale_atomic_temps(
    workspace_root: &Path,
    older_than: Duration,
) -> Result<usize, String> {
    let root_metadata = fs::symlink_metadata(workspace_root)
        .map_err(|_| "无法检查工作目录中的临时文件".to_string())?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err("工作目录必须是普通文件夹".to_string());
    }
    let root = fs::canonicalize(workspace_root)
        .map_err(|_| "无法解析工作目录中的临时文件路径".to_string())?;
    let cutoff = SystemTime::now()
        .checked_sub(older_than)
        .unwrap_or(UNIX_EPOCH);
    let mut pending = vec![
        (root.join("assets"), 0_usize),
        (root.join("exports"), 0_usize),
        (root.join("temp"), 0_usize),
    ];
    let mut scanned = 0_usize;
    let mut removed = 0_usize;

    while let Some((directory, depth)) = pending.pop() {
        let directory_metadata = match fs::symlink_metadata(&directory) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err("无法检查素材目录中的临时文件".to_string()),
        };
        if directory_metadata.file_type().is_symlink() || !directory_metadata.is_dir() {
            continue;
        }
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err("无法读取素材目录中的临时文件".to_string()),
        };
        for entry in entries {
            if scanned >= MAX_TEMP_CLEANUP_ENTRIES {
                return Ok(removed);
            }
            scanned += 1;
            let entry = entry.map_err(|_| "无法枚举素材目录中的临时文件".to_string())?;
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err("无法检查素材目录中的临时文件".to_string()),
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                if depth < MAX_TEMP_CLEANUP_DEPTH {
                    pending.push((path, depth + 1));
                }
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !name.starts_with(ATOMIC_TEMP_PREFIX) || !name.ends_with(ATOMIC_TEMP_SUFFIX) {
                continue;
            }
            let modified = metadata
                .modified()
                .map_err(|_| "无法读取临时文件时间".to_string())?;
            if modified <= cutoff {
                match fs::remove_file(&path) {
                    Ok(()) => removed += 1,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err("无法清理过期临时文件".to_string()),
                }
            }
        }
    }

    Ok(removed)
}

fn atomic_write_inner(
    workspace_root: &Path,
    relative_path: &str,
    contents: &[u8],
    replace_existing: bool,
) -> Result<PathBuf, String> {
    atomic_write_inner_with(
        workspace_root,
        relative_path,
        contents,
        replace_existing,
        |temporary, bytes| temporary.write_all(bytes),
        |temporary| temporary.as_file().sync_all(),
    )
}

// Keep the write/sync boundary injectable so tests can deterministically simulate
// ENOSPC/short-write and fsync failures without filling the CI runner's disk.
// Production always supplies the real file operations above.
fn atomic_write_inner_with<W, S>(
    workspace_root: &Path,
    relative_path: &str,
    contents: &[u8],
    replace_existing: bool,
    write_temp: W,
    sync_temp: S,
) -> Result<PathBuf, String>
where
    W: FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    S: FnOnce(&NamedTempFile) -> std::io::Result<()>,
{
    if relative_path.trim().is_empty()
        || relative_path.contains('\\')
        || relative_path.contains(':')
    {
        return Err("文件路径必须是工作目录内的相对路径".to_string());
    }

    if contents.len() > MAX_ATOMIC_WRITE_BYTES {
        return Err("文件超过本地安全写入大小限制".to_string());
    }

    let relative = Path::new(relative_path);
    if relative.is_absolute()
        || !relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err("文件路径包含不允许的路径片段".to_string());
    }

    ensure_workspace_root(workspace_root)?;
    let canonical_root =
        fs::canonicalize(workspace_root).map_err(|_| "无法解析工作目录".to_string())?;
    let parent_relative = relative.parent().unwrap_or(Path::new(""));
    let canonical_parent = ensure_descendant_directories(&canonical_root, parent_relative)?;

    if !canonical_parent.starts_with(&canonical_root) {
        return Err("目标路径超出工作目录范围".to_string());
    }

    let file_name = relative
        .file_name()
        .ok_or_else(|| "目标文件名无效".to_string())?;
    let target = canonical_parent.join(file_name);

    match fs::symlink_metadata(&target) {
        Ok(_) if !replace_existing => {
            return Err("目标文件已存在，为避免覆盖已拒绝写入".to_string());
        }
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err("目标文件不是普通文件，拒绝替换".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("无法检查目标文件".to_string()),
    }

    let mut temporary = tempfile::Builder::new()
        .prefix(ATOMIC_TEMP_PREFIX)
        .suffix(ATOMIC_TEMP_SUFFIX)
        .tempfile_in(&canonical_parent)
        .map_err(|_| "无法创建临时文件".to_string())?;
    write_temp(&mut temporary, contents).map_err(|_| "无法写入临时文件".to_string())?;
    sync_temp(&temporary).map_err(|_| "无法完成临时文件落盘".to_string())?;

    if replace_existing {
        temporary
            .persist(&target)
            .map_err(|_| "无法原子替换目标文件".to_string())?;
    } else {
        temporary
            .persist_noclobber(&target)
            .map_err(|_| "无法原子提交文件，目标可能已存在".to_string())?;
    }

    Ok(target)
}

fn ensure_workspace_root(root: &Path) -> Result<(), String> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err("工作目录不能是符号链接".to_string());
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err("工作目录必须是文件夹".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(root).map_err(|_| "无法创建工作目录".to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(root, fs::Permissions::from_mode(0o700))
                    .map_err(|_| "无法设置工作目录权限".to_string())?;
            }
        }
        Err(_) => return Err("无法检查工作目录".to_string()),
    }
    Ok(())
}

fn ensure_descendant_directories(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let mut current = root.to_path_buf();

    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err("目标路径包含不允许的目录片段".to_string());
        };
        current.push(name);

        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("目标路径不能经过符号链接".to_string());
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err("目标路径中的父级必须是文件夹".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|_| "无法创建目标子目录".to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&current, fs::Permissions::from_mode(0o700))
                        .map_err(|_| "无法设置目标子目录权限".to_string())?;
                }
            }
            Err(_) => return Err("无法检查目标子目录".to_string()),
        }
    }

    let canonical = fs::canonicalize(&current).map_err(|_| "无法解析目标父目录".to_string())?;
    if !canonical.starts_with(root) {
        return Err("目标路径超出工作目录范围".to_string());
    }

    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::{atomic_write, cleanup_stale_atomic_temps};
    use std::fs;
    use std::time::{Duration, SystemTime};
    use tempfile::tempdir;

    #[test]
    fn partial_write_failure_never_exposes_target_and_cleans_temporary_file() {
        use std::io::{Error, ErrorKind, Write};

        let directory = tempdir().expect("temporary workspace");
        let result = super::atomic_write_inner_with(
            directory.path(),
            "exports/result.bin",
            b"complete-payload",
            false,
            |temporary, bytes| {
                temporary.write_all(&bytes[..4])?;
                Err(Error::new(ErrorKind::StorageFull, "injected disk full"))
            },
            |temporary| temporary.as_file().sync_all(),
        );

        assert_eq!(result.unwrap_err(), "无法写入临时文件");
        let target_dir = directory.path().join("exports");
        assert!(target_dir.is_dir());
        assert!(
            fs::read_dir(&target_dir)
                .expect("read target directory")
                .next()
                .is_none(),
            "failed partial write must leave no target or temporary file"
        );
    }

    #[test]
    fn sync_failure_preserves_existing_file_and_cleans_temporary_file() {
        use std::io::{Error, ErrorKind, Write};

        let directory = tempdir().expect("temporary workspace");
        let target = atomic_write(directory.path(), "assets/media.bin", b"original")
            .expect("write original");
        let result = super::atomic_write_inner_with(
            directory.path(),
            "assets/media.bin",
            b"replacement",
            true,
            |temporary, bytes| temporary.write_all(bytes),
            |_temporary| Err(Error::new(ErrorKind::Other, "injected fsync failure")),
        );

        assert_eq!(result.unwrap_err(), "无法完成临时文件落盘");
        assert_eq!(fs::read(&target).expect("read original"), b"original");
        let target_dir = directory.path().join("assets");
        let entries = fs::read_dir(&target_dir)
            .expect("read target directory")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect entries");
        assert_eq!(entries.len(), 1, "temporary file must be cleaned up");
        assert_eq!(
            entries[0].file_name(),
            target.file_name().expect("target name")
        );
    }

    #[test]
    fn failed_replacement_write_keeps_original_bytes_intact() {
        use std::io::{Error, ErrorKind, Write};

        let directory = tempdir().expect("temporary workspace");
        let target = atomic_write(directory.path(), "assets/media.bin", b"original")
            .expect("write original");
        let result = super::atomic_write_inner_with(
            directory.path(),
            "assets/media.bin",
            b"new-payload",
            true,
            |temporary, bytes| {
                temporary.write_all(&bytes[..3])?;
                Err(Error::new(ErrorKind::StorageFull, "injected partial write"))
            },
            |temporary| temporary.as_file().sync_all(),
        );

        assert_eq!(result.unwrap_err(), "无法写入临时文件");
        assert_eq!(fs::read(&target).expect("read original"), b"original");
        let entries = fs::read_dir(target.parent().expect("target parent"))
            .expect("read target directory")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect entries");
        assert_eq!(entries.len(), 1, "partial temp file must be cleaned up");
        assert_eq!(
            entries[0].file_name(),
            target.file_name().expect("target name")
        );
    }

    #[test]
    fn cleanup_removes_only_stale_app_owned_temp_files() {
        let workspace = tempdir().expect("workspace");
        let nested = workspace.path().join("assets/taobao/123");
        fs::create_dir_all(&nested).expect("nested asset directory");
        let stale = nested.join(".ecom-workbench-atomic-crash.tmp");
        fs::write(&stale, b"partial bytes from interrupted process").expect("stale temp");
        let stale_file = fs::OpenOptions::new()
            .write(true)
            .open(&stale)
            .expect("open stale temp for timestamp update");
        stale_file
            .set_times(
                fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(3600)),
            )
            .expect("age stale temp");
        let fresh = nested.join(".ecom-workbench-atomic-active.tmp");
        fs::write(&fresh, b"active temp").expect("fresh temp");
        let unrelated = nested.join("user-notes.tmp");
        fs::write(&unrelated, b"do not delete").expect("unrelated file");

        let removed = cleanup_stale_atomic_temps(workspace.path(), Duration::from_secs(600))
            .expect("cleanup stale temp files");

        assert_eq!(removed, 1);
        assert!(!stale.exists());
        assert!(fresh.exists(), "fresh temp must not be removed");
        assert!(
            unrelated.exists(),
            "unrelated user file must not be removed"
        );
    }

    #[test]
    fn cleanup_recovers_temp_file_left_by_abrupt_process_exit() {
        const WORKSPACE_ENV: &str = "E_COMMERCE_CRASH_TEST_WORKSPACE";

        if let Ok(workspace) = std::env::var(WORKSPACE_ENV) {
            use std::io::Write;

            let parent = std::path::Path::new(&workspace).join("assets/taobao/123");
            fs::create_dir_all(&parent).expect("create archive directory");
            let mut temporary = tempfile::Builder::new()
                .prefix(super::ATOMIC_TEMP_PREFIX)
                .suffix(super::ATOMIC_TEMP_SUFFIX)
                .tempfile_in(&parent)
                .expect("create atomic temp file");
            temporary
                .write_all(b"partial archive left by a terminated process")
                .expect("write partial archive");
            temporary
                .as_file()
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(SystemTime::now() - Duration::from_secs(3600)),
                )
                .expect("age interrupted temp file");

            // Deliberately bypass all Rust destructors, matching abrupt process
            // termination after a temporary archive has been written.
            std::process::exit(0);
        }

        let workspace = tempdir().expect("workspace");
        let mut child =
            std::process::Command::new(std::env::current_exe().expect("current test executable"))
                .arg("--exact")
                .arg("file_store::tests::cleanup_recovers_temp_file_left_by_abrupt_process_exit")
                .arg("--nocapture")
                .env(WORKSPACE_ENV, workspace.path())
                .spawn()
                .expect("spawn crash simulation process");
        let status = child.wait().expect("wait for crash simulation process");
        assert!(
            status.success(),
            "crash simulation child must exit successfully"
        );

        let removed = cleanup_stale_atomic_temps(workspace.path(), Duration::from_secs(600))
            .expect("recover stale temp file after child exit");
        assert_eq!(removed, 1);
        let archive_dir = workspace.path().join("assets/taobao/123");
        assert!(
            fs::read_dir(&archive_dir)
                .expect("read archive directory")
                .next()
                .is_none(),
            "stale temp file from terminated child must be removed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_never_follows_symlinked_workspace_subdirectories() {
        use std::os::unix::fs::symlink;

        let workspace = tempdir().expect("workspace");
        let outside = tempdir().expect("outside");
        let stale = outside.path().join(".ecom-workbench-atomic-outside.tmp");
        fs::write(&stale, b"outside data").expect("outside temp");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&stale)
            .expect("open outside temp for timestamp update");
        file.set_times(
            fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(3600)),
        )
        .expect("age outside temp");
        symlink(outside.path(), workspace.path().join("assets")).expect("assets symlink");

        let removed = cleanup_stale_atomic_temps(workspace.path(), Duration::from_secs(600))
            .expect("cleanup");

        assert_eq!(removed, 0);
        assert!(
            stale.exists(),
            "cleanup must not traverse symlinked directories"
        );
    }

    #[test]
    fn writes_new_file_atomically_and_refuses_overwrite() {
        let directory = tempdir().expect("temporary workspace");
        let path = atomic_write(directory.path(), "exports/result.txt", b"first")
            .expect("write first file");
        assert_eq!(fs::read(&path).expect("read result"), b"first");

        assert!(atomic_write(directory.path(), "exports/result.txt", b"second").is_err());
        assert_eq!(fs::read(&path).expect("read unchanged result"), b"first");
    }

    #[test]
    fn atomically_replaces_an_existing_regular_file_only_when_explicitly_requested() {
        let directory = tempdir().expect("temporary workspace");
        let path = atomic_write(directory.path(), "assets/media.bin", b"corrupt")
            .expect("write original file");

        assert!(atomic_write(directory.path(), "assets/media.bin", b"new").is_err());
        assert_eq!(fs::read(&path).expect("read unchanged file"), b"corrupt");

        super::atomic_replace(directory.path(), "assets/media.bin", b"repaired")
            .expect("replace corrupt file");
        assert_eq!(fs::read(&path).expect("read repaired file"), b"repaired");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_replace_refuses_to_follow_a_symlink_target() {
        use std::os::unix::fs::symlink;

        let workspace = tempdir().expect("workspace");
        let outside = tempdir().expect("outside");
        fs::write(outside.path().join("secret.bin"), b"outside").expect("outside file");
        symlink(
            outside.path().join("secret.bin"),
            workspace.path().join("link.bin"),
        )
        .expect("symlink target");

        assert!(super::atomic_replace(workspace.path(), "link.bin", b"replacement").is_err());
        assert_eq!(
            fs::read(outside.path().join("secret.bin")).expect("read outside file"),
            b"outside"
        );
    }

    #[test]
    fn rejects_parent_traversal_and_absolute_paths() {
        let directory = tempdir().expect("temporary workspace");
        assert!(atomic_write(directory.path(), "../outside.txt", b"x").is_err());
        assert!(atomic_write(directory.path(), "/tmp/outside.txt", b"x").is_err());
        assert!(atomic_write(directory.path(), "folder/../../outside.txt", b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_symlink_as_the_workspace_root() {
        use std::os::unix::fs::symlink;

        let parent = tempdir().expect("temporary parent");
        let outside = tempdir().expect("outside directory");
        let workspace_link = parent.path().join("workspace-link");
        symlink(outside.path(), &workspace_link).expect("create symlink");

        assert!(atomic_write(&workspace_link, "result.txt", b"x").is_err());
        assert!(!outside.path().join("result.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_symlink_inside_the_workspace() {
        use std::os::unix::fs::symlink;

        let workspace = tempdir().expect("workspace");
        let outside = tempdir().expect("outside directory");
        symlink(outside.path(), workspace.path().join("escape")).expect("create symlink");

        assert!(atomic_write(workspace.path(), "escape/result.txt", b"x").is_err());
        assert!(!outside.path().join("result.txt").exists());
    }
}
