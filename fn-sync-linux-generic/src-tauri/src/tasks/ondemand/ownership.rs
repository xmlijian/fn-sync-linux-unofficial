//! 按需同步挂载点的归属标记。
//!
//! 为什么需要它：按需同步把任务的 `pc_path` 直接当 FUSE 挂载点，并要求目录为空。
//! 卸载/崩溃/重装后，数据库可能还在、也可能丢，但目录本身还在。只靠数据库无法判断
//! “这个非空目录是不是我们上次留下的按需目录”，于是旧实现一律拒绝（提示重新建一个
//! 空文件夹），用户已有的按需目录在重装后永久不可用。
//!
//! 这里给目录本身加一条归属标记，**独立于数据库**：
//! - xattr `user.fnsync.ondemand`：最可靠，目录被保留就能读到；文件系统不支持时降级；
//! - 注册表 `app_data/ondemand/mountpoints.json`：xattr 不可用时的兜底与枚举来源。
//!
//! 标记只在“目录确认为空或已安全接管”之后才写入，避免把用户的普通目录误标成我们的。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::{CString, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

use super::{control_socket_alive, is_fuse_mount, recover_stale_mount};

pub const XATTR_KEY: &str = "user.fnsync.ondemand";
pub const REGISTRY_FILE: &str = "mountpoints.json";

/// 目录归属标记。字段全部带默认值，方便旧数据/将来字段演进。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub version: u32,
    #[serde(default)]
    pub identifier: String,
    #[serde(default)]
    pub nas_path: String,
    #[serde(default)]
    pub task_id: i64,
    #[serde(default)]
    pub owned_at: i64,
}

impl Marker {
    pub fn new(task_id: i64, identifier: &str, nas_path: &str) -> Self {
        Self {
            version: 1,
            identifier: identifier.to_string(),
            nas_path: nas_path.to_string(),
            task_id,
            owned_at: crate::service::database::now_ms(),
        }
    }
}

/// 一个路径相对于“按需同步”的身份。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathState {
    /// 没有标记、也不是 FUSE 挂载：普通目录。
    NotOurs,
    /// 有标记，当前未挂载（正常待挂载状态）。
    OursUnmounted,
    /// 有标记且挂载活着（控制 socket 有实例应答）。
    OursMounted,
    /// 有标记但挂载已死（崩溃/被 kill 残留）。
    OursStaleMount,
    /// 没有任何标记的其它 FUSE 挂载。
    ForeignFuse,
}

/// 规范化路径：解析软链与 `.`/`..`，用于稳定的注册表键与相等比较。
/// 路径不存在时退化为“绝对化”，保证仍能比较。
pub fn canonical(path: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn app_data_ondemand_dir() -> Option<PathBuf> {
    crate::platform::app_data_dir()
        .ok()
        .map(|d| d.join("ondemand"))
}

/// 控制 socket 的预期位置（由任务 id 推导缓存目录）。
fn control_socket_for(marker: &Marker) -> Option<PathBuf> {
    let dir = app_data_ondemand_dir()?;
    if marker.task_id <= 0 {
        return None;
    }
    Some(dir.join(marker.task_id.to_string()).join("control.sock"))
}

/// 一份目录的标记：xattr 优先（最贴近目录本身），注册表兜底。
pub fn lookup(path: &Path) -> Option<Marker> {
    if let Some(m) = lookup_xattr(path) {
        return Some(m);
    }
    lookup_registry(path)
}

/// 判断路径当前状态（是否我们的挂载点、是否活挂载等）。
pub fn probe(path: &Path) -> PathState {
    let marker = lookup(path);
    let fuse = is_fuse_mount(path);
    if fuse {
        return match &marker {
            Some(m) => {
                let alive = control_socket_for(m)
                    .map(|s| control_socket_alive(&s))
                    .unwrap_or(false);
                if alive {
                    PathState::OursMounted
                } else {
                    PathState::OursStaleMount
                }
            }
            None => PathState::ForeignFuse,
        };
    }
    if marker.is_some() {
        PathState::OursUnmounted
    } else {
        PathState::NotOurs
    }
}

/// 读取目录内容；目录不存在返回 `NotFound`，死挂载返回 `ENOTCONN` 等底层错误。
/// 与 `read_dir` 的区别：迭代中出现的错误会向上传播，而不是被当成“有内容/没内容”。
pub fn entries(path: &Path) -> io::Result<Vec<OsString>> {
    let rd = std::fs::read_dir(path)?;
    let mut out = Vec::new();
    for item in rd {
        out.push(item?.file_name());
    }
    Ok(out)
}

/// 回收残留挂载（死挂载）。
pub fn recover(path: &Path) {
    recover_stale_mount(path);
}

pub fn is_fuse(path: &Path) -> bool {
    is_fuse_mount(path)
}

/// 写入归属标记。xattr 尽力而为，注册表作为兜底。
/// 目录不存在时也会写注册表（xattr 失败被忽略），方便“先登记、后建目录”的流程。
pub fn register(path: &Path, marker: &Marker) -> Result<()> {
    match set_xattr(path, marker) {
        Ok(()) => {}
        Err(e) if is_xattr_unsupported(&e) => {
            tracing::debug!(path = %path.display(), error = %e, "xattr unsupported; relying on registry");
        }
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "write ondemand xattr failed");
        }
    }
    if let Some(dir) = app_data_ondemand_dir() {
        let _lock = RegistryLock::acquire(&dir)?;
        let mut map = load_registry(&dir);
        map.insert(canonical(path).to_string_lossy().into_owned(), marker.clone());
        save_registry(&dir, &map)?;
    }
    Ok(())
}

/// 清除归属标记（转换回普通同步/删除任务时调用）。
pub fn unregister(path: &Path) -> Result<()> {
    if let Err(e) = remove_xattr(path) {
        if !is_xattr_unsupported(&e) && e.raw_os_error() != Some(libc::ENODATA) {
            tracing::debug!(path = %path.display(), error = %e, "remove ondemand xattr failed");
        }
    }
    if let Some(dir) = app_data_ondemand_dir() {
        let _lock = RegistryLock::acquire(&dir)?;
        let mut map = load_registry(&dir);
        let key = canonical(path).to_string_lossy().into_owned();
        if map.remove(&key).is_some() {
            save_registry(&dir, &map)?;
        }
    }
    Ok(())
}

/// 把非空按需挂载点里的遗留文件整体移动到同级备份目录，**不删除任何数据**。
/// 返回备份目录路径。用于“目录确实是我们的，但里面有上次留下的副本”的自愈场景。
pub fn set_aside(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("invalid mountpoint: {}", path.display()))?;
    let name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("invalid mountpoint: {}", path.display()))?
        .to_string_lossy()
        .into_owned();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut dest = parent.join(format!("{name}.fnsync-leftover-{stamp}"));
    let mut suffix = 1;
    while dest.exists() {
        dest = parent.join(format!("{name}.fnsync-leftover-{stamp}-{suffix}"));
        suffix += 1;
    }
    std::fs::create_dir_all(&dest)
        .with_context(|| format!("创建备份目录失败：{}", dest.display()))?;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        std::fs::rename(&from, &to)
            .with_context(|| format!("移动遗留文件失败：{} → {}", from.display(), to.display()))?;
    }
    Ok(dest)
}

// ---------- xattr ----------

fn is_xattr_unsupported(e: &io::Error) -> bool {
    // Linux 上 ENOTSUP 与 EOPNOTSUPP 是同一个值，不能重复写进 match。
    matches!(e.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EPERM))
}

fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

fn lookup_xattr(path: &Path) -> Option<Marker> {
    let c = c_path(path).ok()?;
    let key = CString::new(XATTR_KEY).ok()?;
    // 先探测长度，再读取，避免任意大小截断。
    let len = unsafe { libc::getxattr(c.as_ptr(), key.as_ptr(), std::ptr::null_mut(), 0) };
    if len <= 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    let n = unsafe {
        libc::getxattr(
            c.as_ptr(),
            key.as_ptr(),
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len(),
        )
    };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    serde_json::from_slice(&buf).ok()
}

fn set_xattr(path: &Path, marker: &Marker) -> io::Result<()> {
    let c = c_path(path)?;
    let key = CString::new(XATTR_KEY).map_err(|_| io::Error::other("invalid key"))?;
    let value = serde_json::to_vec(marker).map_err(io::Error::other)?;
    let rc = unsafe {
        libc::setxattr(
            c.as_ptr(),
            key.as_ptr(),
            value.as_ptr() as *const libc::c_void,
            value.len(),
            0,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn remove_xattr(path: &Path) -> io::Result<()> {
    let c = c_path(path)?;
    let key = CString::new(XATTR_KEY).map_err(|_| io::Error::other("invalid key"))?;
    let rc = unsafe { libc::removexattr(c.as_ptr(), key.as_ptr()) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

// ---------- 注册表 ----------

fn registry_path(dir: &Path) -> PathBuf {
    dir.join(REGISTRY_FILE)
}

type Registry = BTreeMap<String, Marker>;

fn load_registry(dir: &Path) -> Registry {
    match std::fs::read(registry_path(dir)) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Registry::new(),
    }
}

fn save_registry(dir: &Path, map: &Registry) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = registry_path(dir);
    let tmp = dir.join(format!(".{REGISTRY_FILE}.tmp-{}", std::process::id()));
    let body = serde_json::to_vec_pretty(map)?;
    std::fs::write(&tmp, &body)?;
    std::fs::rename(&tmp, &path)
        .with_context(|| format!("写入注册表失败：{}", path.display()))?;
    Ok(())
}

fn lookup_registry(path: &Path) -> Option<Marker> {
    let dir = app_data_ondemand_dir()?;
    let map = load_registry(&dir);
    let key = canonical(path).to_string_lossy().into_owned();
    map.get(&key).cloned()
}

/// 注册表的原子读改写锁（跨线程/跨进程）。
struct RegistryLock(std::fs::File);

impl RegistryLock {
    fn acquire(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(dir.join(".mountpoints.lock"))
            .with_context(|| format!("打开注册表锁失败：{}", dir.display()))?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc != 0 {
            return Err(io::Error::last_os_error()).context("注册表加锁失败");
        }
        Ok(Self(file))
    }
}

impl Drop for RegistryLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// 单元测试隔离：把应用数据目录指向进程专属临时目录，
/// 避免测试把归属标记/注册表写进真实用户数据（可能影响正在运行的客户端）。
#[cfg(test)]
pub fn isolate_test_data_dir() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("FN_SYNC_APP_DATA_DIR").is_some() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("fnsync-test-data-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("FN_SYNC_APP_DATA_DIR", dir);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fnsync-own-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn canonical_normalizes_existing_paths() {
        let dir = temp("canon");
        let nested = dir.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        let via_dot = dir.join("a/./b/..").join("b");
        assert_eq!(canonical(&via_dot), canonical(&nested));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn marker_roundtrips_through_xattr() {
        isolate_test_data_dir();
        let dir = temp("xattr");
        let marker = Marker::new(7, "tieren.SyncFile-u-1.2.3.4:5667", "vol1/1000/docs");
        register(&dir, &marker).unwrap();
        assert_eq!(lookup_xattr(&dir), Some(marker.clone()));
        assert_eq!(lookup(&dir), Some(marker));
        unregister(&dir).unwrap();
        assert_eq!(lookup_xattr(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn set_aside_moves_everything_without_deleting() {
        let parent = temp("aside");
        let mountpoint = parent.join("A");
        std::fs::create_dir_all(&mountpoint).unwrap();
        std::fs::write(mountpoint.join("a.txt"), b"one").unwrap();
        std::fs::create_dir_all(mountpoint.join("sub")).unwrap();
        std::fs::write(mountpoint.join("sub/b.txt"), b"two").unwrap();
        let backup = set_aside(&mountpoint).unwrap();
        assert!(backup.starts_with(&parent));
        assert!(entries(&mountpoint).unwrap().is_empty(), "mountpoint must be empty");
        assert_eq!(std::fs::read(backup.join("a.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(backup.join("sub/b.txt")).unwrap(), b"two");
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn entries_reports_empty_and_missing() {
        let dir = temp("entries");
        assert!(entries(&dir).unwrap().is_empty());
        std::fs::write(dir.join("x"), b"1").unwrap();
        assert_eq!(entries(&dir).unwrap(), vec![OsString::from("x")]);
        let missing = dir.join("nope");
        assert_eq!(
            entries(&missing).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn probe_distinguishes_plain_dir() {
        let dir = temp("probe");
        assert_eq!(probe(&dir), PathState::NotOurs);
        let marker = Marker::new(1, "id", "nas");
        set_xattr(&dir, &marker).unwrap();
        assert_eq!(probe(&dir), PathState::OursUnmounted);
        remove_xattr(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
