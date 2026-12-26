use std::{env, ffi::OsString, io, path::Path};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use winreg::{
    HKCU, RegKey,
    enums::{KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ},
    transaction::Transaction,
    types::{FromRegValue, ToRegValue},
};

fn append_directory(environment: &RegKey, directory: &Path) -> io::Result<bool> {
    let (mut path, value_type) = match environment.get_raw_value("Path") {
        Ok(raw) if raw.vtype == REG_SZ || raw.vtype == REG_EXPAND_SZ => {
            (OsString::from_reg_value(&raw)?, raw.vtype)
        }
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported user Path registry value type",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (OsString::new(), REG_EXPAND_SZ),
        Err(e) => return Err(e),
    };
    let directory = dunce::canonicalize(directory)?;
    if env::split_paths(&path).any(|existing| {
        existing == directory
            || (existing.is_absolute()
                && dunce::canonicalize(existing).is_ok_and(|existing| existing == directory))
    }) {
        return Ok(false);
    }
    // Keep existing entries, quoting and %VARIABLE% references exactly as stored.
    if !path.is_empty() && !path.as_encoded_bytes().ends_with(b";") {
        path.push(";");
    }
    path.push(env::join_paths([&directory]).map_err(io::Error::other)?);
    let mut value = path.to_reg_value();
    value.vtype = value_type;
    environment.set_raw_value("Path", &value)?;
    Ok(true)
}

pub fn add_cli_to_user_path(executable: &Path) -> io::Result<bool> {
    if !executable.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "ffc.exe not found"));
    }
    let parent = executable
        .parent()
        .ok_or_else(|| io::Error::other("Missing CLI directory"))?;
    let transaction = Transaction::new()?;
    let (environment, _) = HKCU.create_subkey_transacted_with_flags(
        "Environment",
        &transaction,
        KEY_QUERY_VALUE | KEY_SET_VALUE,
    )?;
    let changed = append_directory(&environment, parent)?;
    drop(environment);
    transaction.commit()?;
    if changed {
        let environment_name: Vec<u16> = "Environment".encode_utf16().chain(Some(0)).collect();
        // SAFETY: the NUL-terminated UTF-16 buffer lives throughout this synchronous broadcast.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                environment_name.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                1000,
                std::ptr::null_mut(),
            );
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_preserves_expandable_path_and_is_idempotent() -> io::Result<()> {
        let _lock = crate::TEST_HANDLE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let transaction = Transaction::new()?;
        let (scratch, _) = HKCU.create_subkey_transacted(
            format!("Software\\FFCraft-PathTest-{}", std::process::id()),
            &transaction,
        )?;
        let directory = dunce::canonicalize(std::env::current_dir()?)?;
        let mut original = r"%SystemRoot%\System32".to_reg_value();
        original.vtype = REG_EXPAND_SZ;
        scratch.set_raw_value("Path", &original)?;
        assert!(append_directory(&scratch, &directory)?);
        assert!(!append_directory(&scratch, &directory)?);
        let path = scratch.get_raw_value("Path")?;
        assert_eq!(path.vtype, REG_EXPAND_SZ);
        assert_eq!(
            env::split_paths(&OsString::from_reg_value(&path)?).collect::<Vec<_>>(),
            [Path::new(r"%SystemRoot%\System32").to_owned(), directory]
        );
        drop(scratch);
        transaction.rollback()
    }
}
