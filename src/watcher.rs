use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct DirWatcher {
    watcher: Option<RecommendedWatcher>,
    watched_path: Option<PathBuf>,
    dirty: Arc<AtomicBool>,
}

impl DirWatcher {
    pub fn new() -> Self {
        let dirty = Arc::new(AtomicBool::new(false));
        let dirty_clone = Arc::clone(&dirty);

        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                // Ignore pure access events to avoid noisy refreshes
                if !matches!(event.kind, notify::EventKind::Access(_)) {
                    dirty_clone.store(true, Ordering::Relaxed);
                }
            }
        })
        .ok();

        Self {
            watcher,
            watched_path: None,
            dirty,
        }
    }

    pub fn watch(&mut self, path: &Path) {
        if self.watched_path.as_deref() == Some(path) {
            return;
        }
        if let Some(watcher) = &mut self.watcher {
            if let Some(prev) = self.watched_path.take() {
                let _ = watcher.unwatch(&prev);
            }
            if watcher.watch(path, RecursiveMode::NonRecursive).is_ok() {
                self.watched_path = Some(path.to_path_buf());
            }
        }
    }

    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}
