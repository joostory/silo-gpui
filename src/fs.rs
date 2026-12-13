use chrono::{DateTime, Local};
use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_app_bundle: bool,
    #[allow(dead_code)]
    pub is_symlink: bool,
    pub is_hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub kind: String,
}

impl FileEntry {
    pub fn display_name(&self) -> &str {
        if self.is_app_bundle {
            self.name
                .strip_suffix(".app")
                .or_else(|| self.name.strip_suffix(".APP"))
                .unwrap_or(&self.name)
        } else {
            &self.name
        }
    }

    pub fn is_browsable_folder(&self) -> bool {
        self.is_dir && !self.is_app_bundle
    }
}

pub fn is_app_bundle_path(path: &Path, is_dir: bool) -> bool {
    is_dir
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("app"))
            .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

impl SortOrder {
    pub fn toggle(self) -> Self {
        match self {
            SortOrder::Asc => SortOrder::Desc,
            SortOrder::Desc => SortOrder::Asc,
        }
    }
}

pub fn resolve_cli_path(arg: Option<String>) -> (PathBuf, Option<PathBuf>) {
    let raw = match arg {
        Some(s) if !s.trim().is_empty() && !s.starts_with("-psn_") => s,
        _ => {
            let cwd = std::env::current_dir().ok();
            // When launched from macOS Spotlight / Finder (.app bundle), cwd is "/".
            // Open Home (~) in that case instead of filesystem root.
            let dir = match cwd {
                Some(p) if p != Path::new("/") => p,
                _ => dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")),
            };
            return (dir, None);
        }
    };

    let expanded = expand_tilde(&raw);
    let abs = if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(expanded)
    };

    let canonical = fs::canonicalize(&abs).unwrap_or(abs);

    if canonical.is_file() {
        let parent = canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        (parent, Some(canonical))
    } else if canonical.is_dir() {
        (canonical, None)
    } else {
        let fallback = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        (fallback, None)
    }
}

pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

pub fn is_hidden_name(name: &str) -> bool {
    name.starts_with('.')
}

pub fn list_directory(dir: &Path, show_hidden: bool) -> io::Result<Vec<FileEntry>> {
    let mut entries = Vec::new();
    for entry_res in fs::read_dir(dir)? {
        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_hidden = is_hidden_name(&name);
        if !show_hidden && is_hidden {
            continue;
        }

        let symlink_meta = fs::symlink_metadata(&path).ok();
        let is_symlink = symlink_meta
            .as_ref()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);

        let meta = fs::metadata(&path).ok().or(symlink_meta);
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let is_app_bundle = is_app_bundle_path(&path, is_dir);
        let size = if is_dir {
            0
        } else {
            meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        let kind = classify_kind(&path, is_dir, is_symlink);

        entries.push(FileEntry {
            name,
            path,
            is_dir,
            is_app_bundle,
            is_symlink,
            is_hidden,
            size,
            modified,
            kind,
        });
    }
    Ok(entries)
}

pub fn list_subdirs(dir: &Path, show_hidden: bool) -> io::Result<Vec<PathBuf>> {
    let mut dirs_out = Vec::new();
    for entry_res in fs::read_dir(dir)? {
        let Ok(entry) = entry_res else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        if !show_hidden && is_hidden_name(&name) {
            continue;
        }
        let path = entry.path();
        let is_dir = entry
            .file_type()
            .map(|ft| {
                if ft.is_dir() {
                    true
                } else if ft.is_symlink() {
                    fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false)
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if is_dir && !is_app_bundle_path(&path, true) {
            dirs_out.push(path);
        }
    }
    dirs_out.sort_by(|a, b| {
        let na = a
            .file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let nb = b
            .file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        na.cmp(&nb)
    });
    Ok(dirs_out)
}

pub fn sort_entries(
    entries: &mut [FileEntry],
    column: SortColumn,
    order: SortOrder,
    folders_first: bool,
) {
    entries.sort_by(|a, b| {
        if folders_first && a.is_browsable_folder() != b.is_browsable_folder() {
            return if a.is_browsable_folder() {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }

        let cmp = match column {
            SortColumn::Name => a
                .display_name()
                .to_lowercase()
                .cmp(&b.display_name().to_lowercase()),
            SortColumn::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortColumn::Modified => a
                .modified
                .cmp(&b.modified)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortColumn::Kind => a
                .kind
                .to_lowercase()
                .cmp(&b.kind.to_lowercase())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        };

        match order {
            SortOrder::Asc => cmp,
            SortOrder::Desc => cmp.reverse(),
        }
    });
}

pub fn classify_kind(path: &Path, is_dir: bool, is_symlink: bool) -> String {
    if is_dir {
        if path.extension().and_then(|e| e.to_str()) == Some("app") {
            return "Application".to_string();
        }
        return if is_symlink {
            "Folder Alias".to_string()
        } else {
            "Folder".to_string()
        };
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase());

    match ext.as_deref() {
        Some("rs") => "Rust Source".to_string(),
        Some("swift") => "Swift Source".to_string(),
        Some("ts" | "tsx") => "TypeScript".to_string(),
        Some("js" | "jsx" | "mjs" | "cjs") => "JavaScript".to_string(),
        Some("py") => "Python Script".to_string(),
        Some("go") => "Go Source".to_string(),
        Some("c" | "h") => "C Source".to_string(),
        Some("cpp" | "cc" | "hpp") => "C++ Source".to_string(),
        Some("java") => "Java Source".to_string(),
        Some("kt") => "Kotlin Source".to_string(),
        Some("html" | "htm") => "HTML Document".to_string(),
        Some("css" | "scss") => "Stylesheet".to_string(),
        Some("json") => "JSON".to_string(),
        Some("toml") => "TOML".to_string(),
        Some("yaml" | "yml") => "YAML".to_string(),
        Some("xml") => "XML".to_string(),
        Some("md" | "markdown") => "Markdown".to_string(),
        Some("txt" | "log") => "Plain Text".to_string(),
        Some("pdf") => "PDF Document".to_string(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" | "ico") => {
            "Image".to_string()
        }
        Some("mp4" | "mov" | "mkv" | "webm" | "avi") => "Video".to_string(),
        Some("mp3" | "wav" | "flac" | "m4a" | "aac") => "Audio".to_string(),
        Some("zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "dmg") => "Archive".to_string(),
        Some("sh" | "zsh" | "bash") => "Shell Script".to_string(),
        Some(other) => format!("{} File", other.to_uppercase()),
        None => {
            if is_symlink {
                "Alias".to_string()
            } else {
                "Document".to_string()
            }
        }
    }
}

pub fn format_size(bytes: u64, is_dir: bool) -> String {
    if is_dir {
        return "--".to_string();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;
    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }
    if unit_idx == 0 {
        format!("{} B", bytes)
    } else if size >= 100.0 {
        format!("{:.0} {}", size, UNITS[unit_idx])
    } else {
        format!("{:.1} {}", size, UNITS[unit_idx])
    }
}

pub fn format_modified(time: Option<SystemTime>) -> String {
    let Some(t) = time else {
        return "--".to_string();
    };
    let dt: DateTime<Local> = DateTime::from(t);
    dt.format("%Y-%m-%d %H:%M").to_string()
}

pub fn open_item(path: &Path) -> io::Result<()> {
    open::that_detached(path)
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    pub display_name: String,
    pub path: PathBuf,
    pub kind: String,
    pub size_text: String,
    pub created: String,
    pub modified: String,
    pub permissions: String,
    pub is_dir: bool,
}

pub fn get_file_info(entry: &FileEntry) -> FileInfo {
    let meta = fs::metadata(&entry.path)
        .ok()
        .or_else(|| fs::symlink_metadata(&entry.path).ok());

    let created = format_modified(meta.as_ref().and_then(|m| m.created().ok()));
    let modified = format_modified(entry.modified);

    let size_text = if entry.is_dir {
        let item_count = fs::read_dir(&entry.path)
            .map(|rd| rd.count())
            .unwrap_or(0);
        format!("{item_count} items")
    } else {
        format!(
            "{} ({} bytes)",
            format_size(entry.size, false),
            entry.size
        )
    };

    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        meta.as_ref()
            .map(|m| format!("{:o}", m.permissions().mode() & 0o777))
            .unwrap_or_else(|| "--".to_string())
    };
    #[cfg(not(unix))]
    let permissions = "--".to_string();

    FileInfo {
        display_name: entry.display_name().to_string(),
        path: entry.path.clone(),
        kind: entry.kind.clone(),
        size_text,
        created,
        modified,
        permissions,
        is_dir: entry.is_dir,
    }
}

pub fn create_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed == "." || trimmed == ".." {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid folder name",
        ));
    }
    let target = parent.join(trimmed);
    fs::create_dir(&target)?;
    Ok(target)
}

pub fn rename_item(from: &Path, new_name: &str) -> io::Result<PathBuf> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed == "." || trimmed == ".." {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid name"));
    }
    let parent = from
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "No parent directory"))?;
    let target = parent.join(trimmed);
    if target == from {
        return Ok(target);
    }
    if target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("'{}' already exists", trimmed),
        ));
    }
    fs::rename(from, &target)?;
    Ok(target)
}

pub fn trash_items(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    trash::delete_all(paths).map_err(|e| e.to_string())
}

pub fn copy_or_move_items(
    sources: &[PathBuf],
    dest_dir: &Path,
    is_cut: bool,
) -> io::Result<Vec<PathBuf>> {
    let mut created = Vec::new();
    for src in sources {
        if !src.exists() {
            continue;
        }
        let Some(file_name) = src.file_name() else {
            continue;
        };

        // Prevent copying/moving a directory into itself
        if src.is_dir() && (dest_dir == src || dest_dir.starts_with(src)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Cannot copy or move a folder into itself",
            ));
        }

        let target = unique_target_path(dest_dir, &file_name.to_string_lossy(), !is_cut);

        if is_cut {
            if src == &target {
                continue;
            }
            match fs::rename(src, &target) {
                Ok(()) => created.push(target),
                Err(_) => {
                    copy_recursive(src, &target)?;
                    if src.is_dir() {
                        fs::remove_dir_all(src)?;
                    } else {
                        fs::remove_file(src)?;
                    }
                    created.push(target);
                }
            }
        } else {
            copy_recursive(src, &target)?;
            created.push(target);
        }
    }
    Ok(created)
}

fn unique_target_path(dest_dir: &Path, file_name: &str, allow_copy_suffix: bool) -> PathBuf {
    let initial = dest_dir.join(file_name);
    if !initial.exists() {
        return initial;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| file_name.to_string());
    let ext = path.extension().map(|e| e.to_string_lossy().to_string());

    let base_suffix = if allow_copy_suffix { " copy" } else { "" };

    for idx in 1..1000 {
        let candidate_name = match (&ext, idx) {
            (Some(e), 1) if allow_copy_suffix => format!("{stem}{base_suffix}.{e}"),
            (Some(e), n) => format!("{stem}{base_suffix} {n}.{e}"),
            (None, 1) if allow_copy_suffix => format!("{stem}{base_suffix}"),
            (None, n) => format!("{stem}{base_suffix} {n}"),
        };
        let candidate = dest_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    initial
}

fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            copy_recursive(&child_src, &child_dst)?;
        }
    } else {
        fs::copy(src, dst)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_size() {
        assert_eq!(format_size(0, true), "--");
        assert_eq!(format_size(512, false), "512 B");
        assert_eq!(format_size(1536, false), "1.5 KB");
        assert_eq!(format_size(1024 * 1024 * 2, false), "2.0 MB");
    }

    #[test]
    fn test_sort_folders_first() {
        let mut entries = vec![
            FileEntry {
                name: "a_file.txt".into(),
                path: PathBuf::from("/tmp/a_file.txt"),
                is_dir: false,
                is_app_bundle: false,
                is_symlink: false,
                is_hidden: false,
                size: 10,
                modified: None,
                kind: "Plain Text".into(),
            },
            FileEntry {
                name: "z_dir".into(),
                path: PathBuf::from("/tmp/z_dir"),
                is_dir: true,
                is_app_bundle: false,
                is_symlink: false,
                is_hidden: false,
                size: 0,
                modified: None,
                kind: "Folder".into(),
            },
        ];
        sort_entries(&mut entries, SortColumn::Name, SortOrder::Asc, true);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].name, "z_dir");

        sort_entries(&mut entries, SortColumn::Name, SortOrder::Asc, false);
        assert!(!entries[0].is_dir);
        assert_eq!(entries[0].name, "a_file.txt");
    }

    #[test]
    fn test_create_rename_copy_folder() {
        let base = std::env::temp_dir().join(format!("silo_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let created = create_folder(&base, "alpha").unwrap();
        assert!(created.is_dir());

        let renamed = rename_item(&created, "beta").unwrap();
        assert!(renamed.is_dir());
        assert!(!created.exists());

        let copied = copy_or_move_items(&[renamed.clone()], &base, false).unwrap();
        assert_eq!(copied.len(), 1);
        assert!(copied[0].is_dir());
        assert!(copied[0].file_name().unwrap().to_string_lossy().contains("copy"));

        let _ = fs::remove_dir_all(&base);
    }
}
