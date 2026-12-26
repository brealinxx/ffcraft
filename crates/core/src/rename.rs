use std::path::{Path, PathBuf};

/// Rename the stem in the source directory. Preserve the original extension verbatim.
pub fn rename_source(source: &Path, stem: &str) -> crate::Result<PathBuf> {
    if stem.trim().is_empty()
        || crate::command::reserved_file_name(stem)
        || stem.ends_with([' ', '.'])
        || stem
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err("无效文件名 / Invalid file name".into());
    }
    let mut name = std::ffi::OsString::from(stem);
    if let Some(extension) = source.extension() {
        name.push(".");
        name.push(extension);
    }
    let dest = source.with_file_name(name);
    if dest == source {
        return Ok(dest);
    }
    #[cfg(windows)]
    let result = ffcraft_windows_process::rename_noreplace(source, &dest);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let result = {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, source, CWD, &dest, RenameFlags::NOREPLACE).map_err(std::io::Error::from)
    };
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let result: std::io::Result<()> = Err(std::io::ErrorKind::Unsupported.into());
    result.map_err(|e| format!("改名失败 / Rename failed: {e}"))?;
    Ok(dest)
}

#[test]
fn rename_preserves_extension_and_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("one.MP4");
    std::fs::write(&input, b"input").unwrap();
    std::fs::write(dir.path().join("two.MP4"), b"existing").unwrap();
    assert!(rename_source(&input, "two").is_err());
    assert!(rename_source(&input, "../escape").is_err());
    assert_eq!(
        std::fs::read(dir.path().join("two.MP4")).unwrap(),
        b"existing"
    );
    let renamed = rename_source(&input, "片段 3.1").unwrap();
    assert_eq!(renamed, dir.path().join("片段 3.1.MP4"));
    assert_eq!(std::fs::read(renamed).unwrap(), b"input");
    assert!(!input.exists());
}
