//! Bytes of a file for the editor's image and PDF viewers (T-101). Same access rules as
//! `fs_read_text`: credential folders are refused.
use tcon_core::fsutil::bytes::{FileBytes, MAX_BYTES, read_bytes_sync};

#[tauri::command]
pub async fn fs_read_bytes(path: String) -> Result<FileBytes, String> {
    crate::security::check_fs_access(&path)?;
    tauri::async_runtime::spawn_blocking(move || read_bytes_sync(&path, MAX_BYTES))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn denied_paths_are_refused() {
        let home = crate::security::home().unwrap();
        let p = home.join(".ssh").join("x").to_string_lossy().into_owned();
        let r = tauri::async_runtime::block_on(super::fs_read_bytes(p));
        assert!(r.is_err());
    }
}
