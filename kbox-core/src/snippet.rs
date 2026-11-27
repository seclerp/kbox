use std::fs;
use std::io;

use crate::paths::last_snippet_file_path;

/// Loads the last saved Kotlin snippet from disk.
///
/// Returns `Ok(None)` if the snippet file does not exist.
pub fn load_last_snippet() -> io::Result<Option<String>> {
    let path = last_snippet_file_path();
    if !path.exists() {
        return Ok(None);
    }
    let snippet = fs::read_to_string(path)?;
    Ok(Some(snippet))
}

/// Saves the given snippet to the snippet file on disk.
///
/// Ensures all parent directories exist before writing.
pub fn save_last_snippet(snippet: &str) -> io::Result<()> {
    let path = last_snippet_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, snippet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::KBOX_SNIPPET_FILE;
    use std::sync::Mutex;
    use tempfile::tempdir;

    static ENV_MUTEX: Mutex<()> = Mutex::new(());

    #[test]
    fn load_non_existent_snippet_returns_none() {
        let _guard = ENV_MUTEX.lock().unwrap();
        let dir = tempdir().unwrap();
        let snippet_path = dir.path().join("non_existent_snippet");
        unsafe {
            std::env::set_var(KBOX_SNIPPET_FILE, &snippet_path);
        }

        let loaded = load_last_snippet().unwrap();
        assert_eq!(loaded, None);

        unsafe {
            std::env::remove_var(KBOX_SNIPPET_FILE);
        }
    }

    #[test]
    fn save_and_load_snippet_roundtrip() {
        let _guard = ENV_MUTEX.lock().unwrap();
        let dir = tempdir().unwrap();
        let snippet_path = dir.path().join("nested").join("snippet");
        unsafe {
            std::env::set_var(KBOX_SNIPPET_FILE, &snippet_path);
        }

        let code = "fun main() {\n    println(\"kbox test\")\n}";
        save_last_snippet(code).unwrap();

        let loaded = load_last_snippet().unwrap();
        assert_eq!(loaded, Some(code.to_string()));

        let updated_code = "fun main() {\n    println(\"updated\")\n}";
        save_last_snippet(updated_code).unwrap();

        let loaded_updated = load_last_snippet().unwrap();
        assert_eq!(loaded_updated, Some(updated_code.to_string()));

        unsafe {
            std::env::remove_var(KBOX_SNIPPET_FILE);
        }
    }
}
