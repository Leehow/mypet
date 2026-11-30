use anyhow::{Context, Result};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneMethod {
    ApfsCopyOnWrite,
    FallbackCopy,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn clonefile(src: *const libc::c_char, dst: *const libc::c_char, flags: u32) -> libc::c_int;
}

/// Performs APFS zero-copy CoW cloning (`clonefile`) on macOS for instant shadow DB
/// and Cargo `target/` duplication (~10ms, zero extra disk space). Falls back to
/// regular recursive copy on non-APFS or cross-device paths.
pub fn apfs_clone(src: &Path, dst: &Path) -> Result<CloneMethod> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create parent dir {}", parent.display()))?;
    }
    if dst.exists() {
        if dst.is_dir() {
            std::fs::remove_dir_all(dst)?;
        } else {
            std::fs::remove_file(dst)?;
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let c_src = CString::new(src.as_os_str().as_bytes()).context("invalid src path")?;
        let c_dst = CString::new(dst.as_os_str().as_bytes()).context("invalid dst path")?;
        let rc = unsafe { clonefile(c_src.as_ptr(), c_dst.as_ptr(), 0) };
        if rc == 0 {
            return Ok(CloneMethod::ApfsCopyOnWrite);
        }
        let err = std::io::Error::last_os_error();
        tracing::debug!(
            src = %src.display(),
            dst = %dst.display(),
            error = %err,
            "clonefile fallback to recursive copy"
        );
    }

    copy_recursive(src, dst)?;
    Ok(CloneMethod::FallbackCopy)
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<()> {
    if src.is_file() {
        std::fs::copy(src, dst)
            .with_context(|| format!("copy {} -> {}", src.display(), dst.display()))?;
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let src_child = entry.path();
        let dst_child = dst.join(entry.file_name());
        if src_child.is_dir() {
            copy_recursive(&src_child, &dst_child)?;
        } else if src_child.is_file() {
            std::fs::copy(&src_child, &dst_child)?;
        }
    }
    Ok(())
}
