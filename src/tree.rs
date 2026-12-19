use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::fs::list_subdirs;

#[derive(Debug, Clone)]
pub enum TreeRowKind {
    SectionHeader(String),
    Favorite {
        label: String,
        icon: &'static str,
        path: PathBuf,
    },
    Folder {
        label: String,
        #[allow(dead_code)]
        icon: &'static str,
        path: PathBuf,
        depth: usize,
        expanded: bool,
        has_children: bool,
    },
}

#[derive(Debug, Clone)]
pub struct FlatTreeRow {
    pub kind: TreeRowKind,
}

impl FlatTreeRow {
    pub fn path(&self) -> Option<&Path> {
        match &self.kind {
            TreeRowKind::SectionHeader(_) => None,
            TreeRowKind::Favorite { path, .. } => Some(path.as_path()),
            TreeRowKind::Folder { path, .. } => Some(path.as_path()),
        }
    }

    pub fn is_selectable(&self) -> bool {
        !matches!(self.kind, TreeRowKind::SectionHeader(_))
    }
}

#[derive(Debug, Clone)]
struct TreeNode {
    path: PathBuf,
    label: String,
    icon: &'static str,
    children_loaded: bool,
    has_children: bool,
    children: Vec<TreeNode>,
}

impl TreeNode {
    fn new(path: PathBuf, label: String, icon: &'static str) -> Self {
        Self {
            path,
            label,
            icon,
            children_loaded: false,
            has_children: true,
            children: Vec::new(),
        }
    }

    fn ensure_loaded(&mut self, show_hidden: bool) {
        if self.children_loaded {
            return;
        }
        self.reload_children(show_hidden);
    }

    fn reload_children(&mut self, show_hidden: bool) {
        let subdirs = list_subdirs(&self.path, show_hidden).unwrap_or_default();
        self.has_children = !subdirs.is_empty();
        // Preserve already-loaded grandchildren for paths that still exist
        let mut old_children = std::mem::take(&mut self.children);
        self.children = subdirs
            .into_iter()
            .map(|p| {
                if let Some(pos) = old_children.iter().position(|c| c.path == p) {
                    old_children.swap_remove(pos)
                } else {
                    let label = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.to_string_lossy().to_string());
                    TreeNode::new(p, label, "▸")
                }
            })
            .collect();
        self.children_loaded = true;
    }

    fn find_mut(&mut self, target: &Path) -> Option<&mut TreeNode> {
        if self.path == target {
            return Some(self);
        }
        if !target.starts_with(&self.path) {
            return None;
        }
        for child in &mut self.children {
            if let Some(found) = child.find_mut(target) {
                return Some(found);
            }
        }
        None
    }

    fn expand_ancestors_to(
        &mut self,
        target: &Path,
        expanded: &mut HashSet<PathBuf>,
        show_hidden: bool,
    ) -> bool {
        if self.path == target {
            return true;
        }
        if !target.starts_with(&self.path) {
            return false;
        }
        self.ensure_loaded(show_hidden);
        expanded.insert(self.path.clone());

        // If target is hidden or not yet in children (e.g. show_hidden was false), try reloading if needed
        for child in &mut self.children {
            if child.expand_ancestors_to(target, expanded, show_hidden) {
                return true;
            }
        }
        // Even if the exact child wasn't shown (hidden folder), we expanded as far as visible
        true
    }

    fn refresh_expanded(&mut self, expanded: &HashSet<PathBuf>, show_hidden: bool) {
        if expanded.contains(&self.path) {
            self.reload_children(show_hidden);
            for child in &mut self.children {
                child.refresh_expanded(expanded, show_hidden);
            }
        } else {
            // Invalidate so next expand reflects show_hidden changes
            self.children_loaded = false;
            self.children.clear();
        }
    }

    fn flatten(
        &self,
        depth: usize,
        expanded: &HashSet<PathBuf>,
        out: &mut Vec<FlatTreeRow>,
    ) {
        let is_expanded = expanded.contains(&self.path);
        out.push(FlatTreeRow {
            kind: TreeRowKind::Folder {
                label: self.label.clone(),
                icon: self.icon,
                path: self.path.clone(),
                depth,
                expanded: is_expanded,
                has_children: self.has_children,
            },
        });
        if is_expanded {
            for child in &self.children {
                child.flatten(depth + 1, expanded, out);
            }
        }
    }
}

pub struct FolderTreeState {
    favorites: Vec<(String, &'static str, PathBuf)>,
    home_root: Option<TreeNode>,
    volume_roots: Vec<TreeNode>,
    expanded: HashSet<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub rows: Vec<FlatTreeRow>,
}

impl FolderTreeState {
    pub fn new(initial_path: &Path, show_hidden: bool) -> Self {
        let favorites = Self::load_favorites().unwrap_or_else(Self::default_favorites);

        let home_root = dirs::home_dir().map(|home| {
            let label = home
                .file_name()
                .map(|n| format!("~ ({})", n.to_string_lossy()))
                .unwrap_or_else(|| "Home".to_string());
            TreeNode::new(home, label, "⌂")
        });

        let volume_roots = Self::discover_volumes();

        let mut state = Self {
            favorites,
            home_root,
            volume_roots,
            expanded: HashSet::new(),
            selected_path: None,
            rows: Vec::new(),
        };

        // Expand home root by default for quick orientation
        if let Some(home) = dirs::home_dir() {
            state.expand(&home, show_hidden);
        }

        state.reveal_and_select(initial_path, show_hidden);
        state
    }

    fn discover_volumes() -> Vec<TreeNode> {
        let mut roots = Vec::new();
        let volumes_dir = Path::new("/Volumes");
        if let Ok(entries) = std::fs::read_dir(volumes_dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            paths.sort();
            for p in paths {
                let label = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.to_string_lossy().to_string());
                roots.push(TreeNode::new(p, label, "⛁"));
            }
        }
        // Always include filesystem root `/` as fallback for paths outside Home/Volumes
        roots.push(TreeNode::new(PathBuf::from("/"), "/ (Root)".to_string(), "⛁"));
        roots
    }

    fn default_favorites() -> Vec<(String, &'static str, PathBuf)> {
        let mut favorites = Vec::new();
        if let Some(home) = dirs::home_dir() {
            let candidates = [
                ("Desktop", "🖥", home.join("Desktop")),
                ("Documents", "📄", home.join("Documents")),
                ("Downloads", "⬇", home.join("Downloads")),
            ];
            for (label, icon, path) in candidates {
                if path.is_dir() {
                    favorites.push((label.to_string(), icon, path));
                }
            }
        }
        let apps = PathBuf::from("/Applications");
        if apps.is_dir() {
            favorites.push(("Applications".to_string(), "⌘", apps));
        }
        favorites
    }

    fn favorite_icon_for(path: &Path) -> &'static str {
        if path == Path::new("/Applications") {
            return "⌘";
        }
        if let Some(home) = dirs::home_dir() {
            if path == home.join("Desktop") {
                return "🖥";
            }
            if path == home.join("Documents") {
                return "📄";
            }
            if path == home.join("Downloads") {
                return "⬇";
            }
        }
        "★"
    }

    fn favorites_file_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("silo").join("favorites.txt"))
    }

    fn load_favorites() -> Option<Vec<(String, &'static str, PathBuf)>> {
        let file = Self::favorites_file_path()?;
        Self::load_favorites_from(&file)
    }

    fn load_favorites_from(file: &Path) -> Option<Vec<(String, &'static str, PathBuf)>> {
        let content = std::fs::read_to_string(file).ok()?;
        let mut out = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let path = PathBuf::from(trimmed);
            if path.is_dir() {
                let label = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.to_string_lossy().to_string());
                let icon = Self::favorite_icon_for(&path);
                out.push((label, icon, path));
            }
        }
        Some(out)
    }

    fn save_favorites(&self) {
        if let Some(file) = Self::favorites_file_path() {
            let _ = Self::save_favorites_to(&self.favorites, &file);
        }
    }

    fn save_favorites_to(
        favorites: &[(String, &'static str, PathBuf)],
        file: &Path,
    ) -> std::io::Result<()> {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = favorites
            .iter()
            .map(|(_, _, p)| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(file, body)
    }

    pub fn reload_favorites(&mut self) {
        self.favorites = Self::load_favorites().unwrap_or_else(Self::default_favorites);
        self.rebuild_rows();
    }

    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded.contains(path)
    }

    pub fn is_favorite(&self, path: &Path) -> bool {
        self.favorites.iter().any(|(_, _, p)| p.as_path() == path)
    }

    pub fn add_favorite(&mut self, path: PathBuf) -> bool {
        if !path.is_dir() || self.is_favorite(&path) {
            return false;
        }
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let icon = Self::favorite_icon_for(&path);
        self.favorites.push((label, icon, path));
        self.save_favorites();
        self.rebuild_rows();
        true
    }

    pub fn remove_favorite(&mut self, path: &Path) -> bool {
        let before = self.favorites.len();
        self.favorites.retain(|(_, _, p)| p.as_path() != path);
        if self.favorites.len() != before {
            self.save_favorites();
            self.rebuild_rows();
            true
        } else {
            false
        }
    }

    pub fn toggle_expand(&mut self, path: &Path, show_hidden: bool) {
        if self.expanded.contains(path) {
            self.collapse(path);
        } else {
            self.expand(path, show_hidden);
        }
    }

    pub fn expand(&mut self, path: &Path, show_hidden: bool) {
        if let Some(node) = self.find_node_mut(path) {
            node.ensure_loaded(show_hidden);
            self.expanded.insert(path.to_path_buf());
            self.rebuild_rows();
        }
    }

    pub fn collapse(&mut self, path: &Path) {
        if self.expanded.remove(path) {
            self.rebuild_rows();
        }
    }

    pub fn reveal_and_select(&mut self, target: &Path, show_hidden: bool) {
        self.selected_path = Some(target.to_path_buf());

        // Try expanding in Home first
        let mut found = false;
        if let Some(home) = &mut self.home_root {
            if target.starts_with(&home.path) {
                found = home.expand_ancestors_to(target, &mut self.expanded, show_hidden);
            }
        }

        // Otherwise try Volumes (preferring more specific volume over `/`)
        if !found {
            for vol in &mut self.volume_roots {
                if vol.path != Path::new("/") && target.starts_with(&vol.path) {
                    if vol.expand_ancestors_to(target, &mut self.expanded, show_hidden) {
                        found = true;
                        break;
                    }
                }
            }
        }

        if !found {
            for vol in &mut self.volume_roots {
                if vol.path == Path::new("/") && target.starts_with(&vol.path) {
                    vol.expand_ancestors_to(target, &mut self.expanded, show_hidden);
                    break;
                }
            }
        }

        self.rebuild_rows();
    }

    pub fn refresh(&mut self, show_hidden: bool) {
        if let Some(home) = &mut self.home_root {
            home.refresh_expanded(&self.expanded, show_hidden);
        }
        for vol in &mut self.volume_roots {
            vol.refresh_expanded(&self.expanded, show_hidden);
        }
        self.rebuild_rows();
    }

    fn find_node_mut(&mut self, target: &Path) -> Option<&mut TreeNode> {
        if let Some(home) = &mut self.home_root {
            if let Some(found) = home.find_mut(target) {
                return Some(found);
            }
        }
        for vol in &mut self.volume_roots {
            if let Some(found) = vol.find_mut(target) {
                return Some(found);
            }
        }
        None
    }

    pub fn selected_row_index(&self) -> Option<usize> {
        let sel = self.selected_path.as_deref()?;
        // Prefer Folder row over Favorite row if both exist (or match first Folder row)
        if let Some(idx) = self.rows.iter().position(|r| {
            matches!(&r.kind, TreeRowKind::Folder { path, .. } if path.as_path() == sel)
        }) {
            return Some(idx);
        }
        self.rows.iter().position(|r| r.path() == Some(sel))
    }

    pub fn move_selection(&mut self, delta: isize) -> Option<PathBuf> {
        let selectable_indices: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.is_selectable().then_some(i))
            .collect();
        if selectable_indices.is_empty() {
            return None;
        }

        let current_row = self.selected_row_index();
        let current_pos = current_row
            .and_then(|idx| selectable_indices.iter().position(|&i| i == idx))
            .unwrap_or(0);

        let next_pos = if delta < 0 {
            current_pos.saturating_sub(delta.unsigned_abs())
        } else {
            (current_pos + delta as usize).min(selectable_indices.len() - 1)
        };

        let next_row = selectable_indices[next_pos];
        let next_path = self.rows[next_row].path()?.to_path_buf();
        self.selected_path = Some(next_path.clone());
        Some(next_path)
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();

        if !self.favorites.is_empty() {
            self.rows.push(FlatTreeRow {
                kind: TreeRowKind::SectionHeader("FAVORITES".to_string()),
            });
            for (label, icon, path) in &self.favorites {
                self.rows.push(FlatTreeRow {
                    kind: TreeRowKind::Favorite {
                        label: label.clone(),
                        icon,
                        path: path.clone(),
                    },
                });
            }
        }

        if let Some(home) = &self.home_root {
            self.rows.push(FlatTreeRow {
                kind: TreeRowKind::SectionHeader("HOME".to_string()),
            });
            home.flatten(0, &self.expanded, &mut self.rows);
        }

        if !self.volume_roots.is_empty() {
            self.rows.push(FlatTreeRow {
                kind: TreeRowKind::SectionHeader("VOLUMES".to_string()),
            });
            for vol in &self.volume_roots {
                vol.flatten(0, &self.expanded, &mut self.rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_favorites_persistence_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("silo_fav_test_{}", std::process::id()));
        let dir_a = tmp.join("Projects");
        let dir_b = tmp.join("Notes");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let fav_file = tmp.join("favorites.txt");
        let items = vec![
            ("Projects".to_string(), "★", dir_a.clone()),
            ("Notes".to_string(), "★", dir_b.clone()),
        ];
        FolderTreeState::save_favorites_to(&items, &fav_file).unwrap();

        let loaded = FolderTreeState::load_favorites_from(&fav_file).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].0, "Projects");
        assert_eq!(loaded[0].2, dir_a);
        assert_eq!(loaded[1].0, "Notes");
        assert_eq!(loaded[1].2, dir_b);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
