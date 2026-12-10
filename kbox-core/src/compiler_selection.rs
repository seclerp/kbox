use std::fs;
use std::io;

use crate::compiler_id::CompilerId;
use crate::paths::selected_compiler_file_path;

/// Loads the last compiler selected by the user from disk.
///
/// Returns `Ok(None)` if the selection file does not exist or holds an unknown id.
pub fn load_selected_compiler() -> io::Result<Option<CompilerId>> {
    let path = selected_compiler_file_path();
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path)?;
    Ok(text.trim().parse().ok())
}

/// Saves the given compiler id to the selection file on disk.
///
/// Ensures all parent directories exist before writing.
pub fn save_selected_compiler(id: &CompilerId) -> io::Result<()> {
    let path = selected_compiler_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler_id::KotlinVersion;
    use crate::env::KBOX_SELECTED_COMPILER_FILE;
    use std::sync::Mutex;
    use tempfile::tempdir;

    static ENV_MUTEX: Mutex<()> = Mutex::new(());

    #[test]
    fn save_then_load_round_trips_selected_compiler() {
        let _guard = ENV_MUTEX.lock().unwrap();
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("nested").join("selected-compiler");
        unsafe { std::env::set_var(KBOX_SELECTED_COMPILER_FILE, &file) };

        let id = CompilerId::Release(KotlinVersion::parse("2.2.0").expect("version"));
        save_selected_compiler(&id).expect("save");
        let loaded = load_selected_compiler().expect("load");

        unsafe { std::env::remove_var(KBOX_SELECTED_COMPILER_FILE) };
        assert_eq!(loaded, Some(id));
    }

    #[test]
    fn load_returns_none_when_file_is_missing() {
        let _guard = ENV_MUTEX.lock().unwrap();
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("selected-compiler");
        unsafe { std::env::set_var(KBOX_SELECTED_COMPILER_FILE, &file) };

        let loaded = load_selected_compiler().expect("load");

        unsafe { std::env::remove_var(KBOX_SELECTED_COMPILER_FILE) };
        assert_eq!(loaded, None);
    }

    #[test]
    fn load_returns_none_for_unknown_content() {
        let _guard = ENV_MUTEX.lock().unwrap();
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("selected-compiler");
        fs::write(&file, "garbage").expect("write");
        unsafe { std::env::set_var(KBOX_SELECTED_COMPILER_FILE, &file) };

        let loaded = load_selected_compiler().expect("load");

        unsafe { std::env::remove_var(KBOX_SELECTED_COMPILER_FILE) };
        assert_eq!(loaded, None);
    }
}
