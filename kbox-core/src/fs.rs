use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use anyhow::{Error, anyhow};

#[derive(Debug, PartialEq)]
pub enum FileSystemNode {
    Folder {
        name: String,
        path: PathBuf,
        children: Vec<FileSystemNode>,
    },
    File {
        name: String,
        path: PathBuf,
    },
}

impl FileSystemNode {
    pub fn name(&self) -> &str {
        match self {
            FileSystemNode::Folder { name, .. } => name,
            FileSystemNode::File { name, .. } => name,
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            FileSystemNode::Folder { path, .. } => path.deref(),
            FileSystemNode::File { path, .. } => path.deref(),
        }
    }
}

pub fn scan(dir: &Path) -> Option<FileSystemNode> {
    fn do_scan(dir: &Path, current_depth: i8, max_depth: i8) -> Option<FileSystemNode> {
        if current_depth >= max_depth {
            return None;
        }
        let entries = dir.read_dir().ok()?;
        let mut children: Vec<FileSystemNode> = Vec::new();

        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_symlink() {
                continue;
            } else if file_type.is_file() {
                children.push(FileSystemNode::File {
                    name: entry.file_name().to_string_lossy().to_string(),
                    path: entry.path(),
                });
            } else if file_type.is_dir() {
                let result = do_scan(entry.path().as_path(), current_depth + 1, max_depth);
                if let Some(dir) = result {
                    children.push(dir);
                }
            }
        }

        let dir_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| dir.to_string_lossy().to_string());
        // Making stable order of entries so they are more easily comparable later.
        children.sort_by(|a, b| {
            let a_is_file = matches!(a, FileSystemNode::File { .. });
            let b_is_file = matches!(b, FileSystemNode::File { .. });

            a_is_file
                .cmp(&b_is_file)
                .then_with(|| a.name().cmp(b.name()))
        });
        Some(FileSystemNode::Folder {
            name: dir_name,
            path: dir.to_path_buf(),
            children,
        })
    }

    do_scan(dir, 0, 8)
}

pub fn prepare_dirs(directories: &[&Path]) -> Result<(), Error> {
    for dir in directories {
        if dir.exists() {
            clean_directory(dir).map_err(|e| anyhow!("Can't clean output directory: {e}"))?;
        } else {
            create_directory(dir).map_err(|e| anyhow!("Can't create output directory: {e}"))?;
        }
    }

    Ok(())
}

pub fn path_to_str(path: &Path) -> Result<&str, Error> {
    path.to_str()
        .ok_or_else(|| anyhow!("Path is not valid UTF-8: {}", path.display()))
}

/// `paths` as UTF-8 strings, one compiler argument each.
///
/// # Errors
///
/// Returns an error when a path is not valid UTF-8.
pub fn path_args(paths: &[PathBuf]) -> Result<Vec<String>, Error> {
    paths
        .iter()
        .map(|path| path_to_str(path).map(str::to_string))
        .collect()
}

/// `paths` joined with the platform's path-list separator, as one UTF-8 compiler argument.
///
/// # Errors
///
/// Returns an error when a path contains the separator or is not valid UTF-8.
pub fn join_path_list(paths: &[PathBuf]) -> Result<String, Error> {
    env::join_paths(paths)?
        .into_string()
        .map_err(|bad| anyhow!("path is not valid UTF-8: {bad:?}"))
}

/// Canonicalizes `path` without the `\\?\` verbatim prefix Windows adds.
///
/// The result is safe to pass to external processes (the JVM, Node.js), which
/// reject verbatim paths. Symlinks are resolved on every platform, so a run
/// directory behind a symlink (macOS `$TMPDIR`) reaches the compiler under one
/// stable path. `\\?\UNC\` paths are returned unchanged.
///
/// # Errors
///
/// Returns the underlying I/O error when the path cannot be resolved, for
/// example because it does not exist.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path).map(|canonical| strip_verbatim_prefix(&canonical))
}

/// Removes the `\\?\` verbatim prefix that `canonicalize` adds on Windows.
///
/// `\\?\C:\a` becomes `C:\a`, which external tools accept as an argument.
/// `\\?\UNC\` paths and paths without the prefix are returned unchanged.
pub(crate) fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    if let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(rest);
    }

    path.to_path_buf()
}

pub fn clean_directory(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

pub fn create_directory(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    /// Depth of a node: a leaf counts 1, a folder 1 + its deepest child.
    fn depth(node: &FileSystemNode) -> usize {
        match node {
            FileSystemNode::File { .. } => 1,
            FileSystemNode::Folder { children, .. } => {
                children.iter().map(depth).max().unwrap_or(0) + 1
            }
        }
    }

    /// Names of `node`'s direct children, in tree order.
    fn child_names(node: &FileSystemNode) -> Vec<String> {
        match node {
            FileSystemNode::Folder { children, .. } => {
                children.iter().map(|c| c.name().to_string()).collect()
            }
            FileSystemNode::File { .. } => Vec::new(),
        }
    }

    /// Depth-first search for a node by absolute path.
    fn find<'a>(node: &'a FileSystemNode, path: &Path) -> Option<&'a FileSystemNode> {
        if node.path() == path {
            return Some(node);
        }
        match node {
            FileSystemNode::Folder { children, .. } => children.iter().find_map(|c| find(c, path)),
            FileSystemNode::File { .. } => None,
        }
    }

    #[test]
    fn missing_root_is_none() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("no-such-dir");
        assert_eq!(scan(&missing), None);
    }

    #[test]
    fn orders_dirs_first_then_files_alphabetically() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("b.txt"), "").expect("write b");
        fs::write(dir.path().join("a.txt"), "").expect("write a");
        fs::create_dir(dir.path().join("zdir")).expect("mkdir zdir");
        fs::create_dir(dir.path().join("adir")).expect("mkdir adir");

        let tree = scan(dir.path()).expect("scan");

        assert_eq!(child_names(&tree), ["adir", "zdir", "a.txt", "b.txt"]);
    }

    #[test]
    fn builds_nested_tree_with_absolute_paths() {
        let dir = tempdir().expect("tempdir");
        let klib = dir.path().join("build").join("klib");
        fs::create_dir_all(&klib).expect("create klib");
        fs::write(klib.join("a.js"), "").expect("write a.js");

        let tree = scan(dir.path()).expect("scan");

        let js = find(&tree, &klib.join("a.js")).expect("a.js in tree");
        assert_eq!(js.name(), "a.js");
        assert!(js.path().is_absolute());
        assert_eq!(js.path(), klib.join("a.js").as_path());

        let build = find(&tree, &dir.path().join("build")).expect("build in tree");
        assert_eq!(child_names(build), ["klib"]);
    }

    #[test]
    fn empty_dir_is_an_empty_folder() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir(dir.path().join("empty")).expect("mkdir empty");

        let tree = scan(dir.path()).expect("scan");

        let empty = find(&tree, &dir.path().join("empty")).expect("empty in tree");
        match empty {
            FileSystemNode::Folder { children, .. } => assert!(children.is_empty()),
            FileSystemNode::File { .. } => panic!("empty dir scanned as a file"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlinks() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("real.txt"), "").expect("write real");
        fs::create_dir(dir.path().join("adir")).expect("mkdir adir");
        std::os::unix::fs::symlink("real.txt", dir.path().join("link.txt"))
            .expect("symlink to file");
        std::os::unix::fs::symlink("adir", dir.path().join("linkdir")).expect("symlink to dir");

        let tree = scan(dir.path()).expect("scan");

        let mut got = child_names(&tree);
        got.sort();
        assert_eq!(got, vec!["adir", "real.txt"]);
    }

    #[test]
    fn scan_is_depth_bounded() {
        // fs-model-review.md: bounded depth ~8. Fixture is 12 levels deep,
        // so an unbounded scan fails this test. Root counts as depth 1.
        let dir = tempdir().expect("tempdir");
        let mut deep = dir.path().to_path_buf();
        for i in 0..12 {
            deep = deep.join(format!("d{i}"));
        }
        fs::create_dir_all(&deep).expect("create chain");

        let tree = scan(dir.path()).expect("scan");

        assert!(depth(&tree) <= 8, "scan returned depth {}", depth(&tree));
    }

    #[test]
    fn dotdot_suffixed_path_does_not_panic() {
        // "/tmp/foo/.." is a valid, scannable directory (the parent of foo),
        // but `Path::file_name()` of it is None — scan must not panic.
        let dir = tempdir().expect("tempdir");
        let odd = dir.path().join("..");

        let tree = scan(&odd);

        assert!(tree.is_some());
    }

    #[test]
    fn root_folder_carries_its_name() {
        let dir = tempdir().expect("tempdir");

        let tree = scan(dir.path()).expect("scan");

        let expected = dir
            .path()
            .file_name()
            .expect("tempdir has a name")
            .to_string_lossy()
            .to_string();
        assert_eq!(tree.name(), expected);
    }

    #[test]
    fn verbatim_prefix_is_stripped_only_for_drive_paths() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\run\out")),
            PathBuf::from(r"C:\run\out")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\out")),
            PathBuf::from(r"\\?\UNC\server\share\out")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"C:\run\out")),
            PathBuf::from(r"C:\run\out")
        );
    }

    #[test]
    fn clean_and_create_directories() {
        let dir = tempdir().expect("tempdir");
        let sources_dir = dir.path().join("sources");

        create_directory(&sources_dir).unwrap();
        let main_kt = sources_dir.join("main.kt");
        fs::write(&main_kt, "fun main() {}").unwrap();
        assert!(main_kt.exists());

        clean_directory(dir.path()).unwrap();
        assert!(dir.path().exists());
        assert!(!main_kt.exists());
    }

    #[test]
    fn prepare_dirs_creates_the_pipeline_layout() {
        let dir = tempdir().expect("tempdir");
        let sources_dir = dir.path().join("sources");
        let klib_dir = dir.path().join("build/klib");
        let js_dir = dir.path().join("build/js");

        prepare_dirs(&[dir.path(), &sources_dir, &klib_dir, &js_dir]).unwrap();

        assert!(sources_dir.exists());
        assert!(klib_dir.exists());
        assert!(js_dir.exists());

        let main_kt = sources_dir.join("main.kt");
        fs::write(&main_kt, "fun main() {}").unwrap();
        assert!(main_kt.exists());
    }
}
