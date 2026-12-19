use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, Global, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollStrategy, SharedString, Subscription, TitlebarOptions,
    UniformListScrollHandle, Window, WindowBounds, WindowOptions, actions, div, img, prelude::*,
    px, rgba, size, uniform_list,
};

use crate::fs::{
    FileEntry, FileInfo, SortColumn, SortOrder, copy_or_move_items, create_folder, expand_tilde,
    format_modified, format_size, get_file_info, list_directory, open_item, rename_item,
    sort_entries, trash_items,
};
use crate::icons::IconCache;
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::Theme;
use crate::tree::{FolderTreeState, TreeRowKind};
use crate::watcher::DirWatcher;

actions!(
    silo,
    [
        Quit,
        NewWindow,
        CloseWindow,
        SwitchPane,
        MoveUp,
        MoveDown,
        ExtendSelectUp,
        ExtendSelectDown,
        SelectAllFiles,
        TreeCollapse,
        TreeExpand,
        OpenSelected,
        OpenWithCmdO,
        QuickLook,
        ShowInfo,
        GoParent,
        GoBack,
        GoForward,
        ToggleHidden,
        NewFolder,
        RenameSelected,
        CopyFiles,
        CutFiles,
        PasteFiles,
        TrashSelected,
        CopyFullPath,
        FocusPathBar,
        FocusFilter,
        CancelActive,
    ]
);

pub fn bind_app_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-n", NewWindow, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("tab", SwitchPane, Some("SiloMain")),
        KeyBinding::new("up", MoveUp, Some("SiloMain")),
        KeyBinding::new("down", MoveDown, Some("SiloMain")),
        KeyBinding::new("shift-up", ExtendSelectUp, Some("SiloList")),
        KeyBinding::new("shift-down", ExtendSelectDown, Some("SiloList")),
        KeyBinding::new("cmd-a", SelectAllFiles, Some("SiloList")),
        KeyBinding::new("left", TreeCollapse, Some("SiloTree")),
        KeyBinding::new("right", TreeExpand, Some("SiloTree")),
        KeyBinding::new("enter", OpenSelected, Some("SiloMain")),
        KeyBinding::new("cmd-o", OpenWithCmdO, Some("SiloMain")),
        KeyBinding::new("space", QuickLook, Some("SiloList")),
        KeyBinding::new("cmd-i", ShowInfo, Some("SiloMain")),
        KeyBinding::new("cmd-up", GoParent, Some("SiloMain")),
        KeyBinding::new("cmd-[", GoBack, Some("SiloMain")),
        KeyBinding::new("cmd-]", GoForward, Some("SiloMain")),
        KeyBinding::new("cmd-shift-.", ToggleHidden, Some("SiloMain")),
        KeyBinding::new("cmd-shift-n", NewFolder, Some("SiloMain")),
        KeyBinding::new("f2", RenameSelected, Some("SiloMain")),
        KeyBinding::new("cmd-c", CopyFiles, Some("SiloMain")),
        KeyBinding::new("cmd-x", CutFiles, Some("SiloMain")),
        KeyBinding::new("cmd-v", PasteFiles, Some("SiloMain")),
        KeyBinding::new("cmd-backspace", TrashSelected, Some("SiloMain")),
        KeyBinding::new("cmd-alt-c", CopyFullPath, Some("SiloMain")),
        KeyBinding::new("cmd-l", FocusPathBar, Some("SiloMain")),
        KeyBinding::new("cmd-f", FocusFilter, Some("SiloMain")),
        KeyBinding::new("escape", CancelActive, Some("SiloMain")),
    ]);
}

#[derive(Debug, Clone)]
struct DraggedFiles {
    paths: Vec<PathBuf>,
    label: String,
}

impl Render for DraggedFiles {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(Theme::bg_selected_active())
            .border_1()
            .border_color(Theme::accent())
            .shadow_md()
            .text_size(px(12.0))
            .text_color(Theme::text_on_accent())
            .child(SharedString::from(self.label.clone()))
    }
}

#[derive(Debug, Clone)]
struct ContextMenuState {
    position: Point<Pixels>,
    target_path: Option<PathBuf>,
    target_is_dir: bool,
    from_tree: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivePane {
    Tree,
    List,
}

#[derive(Debug, Clone)]
pub enum ClipboardMode {
    Copy(Vec<PathBuf>),
    Cut(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy)]
pub enum SharedStateEvent {
    ClipboardChanged,
    FavoritesChanged,
}

#[derive(Default)]
pub struct SharedState {
    pub file_clipboard: Option<ClipboardMode>,
}

impl EventEmitter<SharedStateEvent> for SharedState {}

pub struct SharedAppState(pub Entity<SharedState>);

impl Global for SharedAppState {}

pub fn init_shared_state(cx: &mut App) {
    let entity = cx.new(|_| SharedState::default());
    cx.set_global(SharedAppState(entity));
}

pub fn format_window_title(dir: &Path) -> String {
    if dir == Path::new("/") {
        "/ — Silo".to_string()
    } else if dirs::home_dir().as_deref() == Some(dir) {
        "~ — Silo".to_string()
    } else {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| dir.to_string_lossy().to_string());
        format!("{name} — Silo")
    }
}

fn cascade_bounds(
    prev: Bounds<Pixels>,
    display_bounds: Option<Bounds<Pixels>>,
) -> Option<Bounds<Pixels>> {
    let offset = px(28.0);
    let mut origin = Point {
        x: prev.origin.x + offset,
        y: prev.origin.y + offset,
    };
    if let Some(db) = display_bounds {
        let max_x = (db.origin.x + db.size.width - prev.size.width).max(db.origin.x);
        let max_y = (db.origin.y + db.size.height - prev.size.height).max(db.origin.y);
        if origin.x > max_x || origin.y > max_y {
            return None;
        }
        origin.x = origin.x.max(db.origin.x);
        origin.y = origin.y.max(db.origin.y);
    }
    Some(Bounds {
        origin,
        size: prev.size,
    })
}

fn next_window_bounds(source_bounds: Option<Bounds<Pixels>>, cx: &mut App) -> Bounds<Pixels> {
    let default_size = size(px(1100.0), px(720.0));

    if let Some(prev) = source_bounds {
        let display = cx
            .displays()
            .into_iter()
            .find(|d| d.bounds().contains(&prev.origin))
            .or_else(|| cx.primary_display());
        let display_bounds = display.as_ref().map(|d| d.bounds());
        let display_id = display.as_ref().map(|d| d.id());

        cascade_bounds(prev, display_bounds)
            .unwrap_or_else(|| Bounds::centered(display_id, prev.size, cx))
    } else {
        Bounds::centered(None, default_size, cx)
    }
}

pub fn open_silo_window(
    initial_dir: PathBuf,
    initial_select: Option<PathBuf>,
    source_bounds: Option<Bounds<Pixels>>,
    cx: &mut App,
) {
    let bounds = next_window_bounds(source_bounds, cx);
    let title = format_window_title(&initial_dir);

    let _ = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| SiloApp::new(initial_dir, initial_select, window, cx)),
    );
    cx.activate(true);
}

#[derive(Debug, Clone)]
enum InlineModal {
    NewFolder(PathBuf),
    Rename(PathBuf),
}

#[derive(Debug, Clone)]
struct StatusMessage {
    text: String,
    is_error: bool,
}

pub struct SiloApp {
    // Focus handles
    tree_focus: FocusHandle,
    list_focus: FocusHandle,
    active_pane: ActivePane,

    // Navigation & history
    current_dir: PathBuf,
    history: Vec<PathBuf>,
    history_index: usize,

    // Tree & List state
    tree: FolderTreeState,
    tree_scroll: UniformListScrollHandle,
    all_entries: Vec<FileEntry>,
    visible_entries: Vec<FileEntry>,
    selected_index: Option<usize>,
    selected_indices: BTreeSet<usize>,
    selection_anchor: Option<usize>,
    list_scroll: UniformListScrollHandle,

    // Sort & Filter options
    sort_column: SortColumn,
    sort_order: SortOrder,
    folders_first: bool,
    show_hidden: bool,
    filter_query: String,

    // Inputs & Overlays
    path_editing: bool,
    path_input: Entity<TextInput>,
    filter_input: Entity<TextInput>,
    inline_modal: Option<InlineModal>,
    inline_input: Entity<TextInput>,
    context_menu: Option<ContextMenuState>,
    info_modal: Option<FileInfo>,
    _subscriptions: Vec<Subscription>,

    // Split pane
    sidebar_width: Pixels,
    resizing_sidebar: bool,

    // Shared cross-window state & feedback
    shared_state: Entity<SharedState>,
    last_window_title: String,
    status_message: Option<StatusMessage>,

    // Icons, Quick Look, FS Watcher
    icon_cache: IconCache,
    quicklook_child: Option<Child>,
    watcher: DirWatcher,
}

impl Drop for SiloApp {
    fn drop(&mut self) {
        if let Some(mut child) = self.quicklook_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl SiloApp {
    pub fn new(
        initial_dir: PathBuf,
        initial_select: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree_focus = cx.focus_handle();
        let list_focus = cx.focus_handle();

        let path_input = cx.new(|cx| TextInput::new(cx, "Enter path (e.g. ~/Downloads)..."));
        let filter_input = cx.new(|cx| TextInput::new(cx, "Filter... (⌘F)"));
        let inline_input = cx.new(|cx| TextInput::new(cx, "Name..."));

        let mut subscriptions = Vec::new();

        subscriptions.push(cx.subscribe_in(
            &path_input,
            window,
            |this, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Submit(raw) => {
                    this.submit_path_input(raw, window, cx);
                }
                TextInputEvent::Cancel => {
                    this.path_editing = false;
                    this.focus_active_pane(window, cx);
                    cx.notify();
                }
                TextInputEvent::Change(_) => {}
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &filter_input,
            window,
            |this, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Change(q) => {
                    this.filter_query = q.clone();
                    this.apply_filter_and_sort(None);
                    cx.notify();
                }
                TextInputEvent::Submit(_) => {
                    this.active_pane = ActivePane::List;
                    window.focus(&this.list_focus);
                    cx.notify();
                }
                TextInputEvent::Cancel => {
                    this.filter_query.clear();
                    this.filter_input.update(cx, |inp, cx| inp.set_text("", cx));
                    this.apply_filter_and_sort(None);
                    this.active_pane = ActivePane::List;
                    window.focus(&this.list_focus);
                    cx.notify();
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &inline_input,
            window,
            |this, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Submit(name) => {
                    this.commit_inline_modal(name, window, cx);
                }
                TextInputEvent::Cancel => {
                    this.inline_modal = None;
                    this.focus_active_pane(window, cx);
                    cx.notify();
                }
                TextInputEvent::Change(_) => {}
            },
        ));

        let shared_state = cx.global::<SharedAppState>().0.clone();
        subscriptions.push(cx.subscribe(
            &shared_state,
            |this, _, event: &SharedStateEvent, cx| match event {
                SharedStateEvent::ClipboardChanged => {
                    cx.notify();
                }
                SharedStateEvent::FavoritesChanged => {
                    this.tree.reload_favorites();
                    cx.notify();
                }
            },
        ));

        let show_hidden = false;
        let tree = FolderTreeState::new(&initial_dir, show_hidden);
        let mut watcher = DirWatcher::new();
        watcher.watch(&initial_dir);
        let initial_title = format_window_title(&initial_dir);
        window.set_window_title(&initial_title);

        let mut app = Self {
            tree_focus,
            list_focus,
            active_pane: ActivePane::List,
            current_dir: initial_dir.clone(),
            history: vec![initial_dir.clone()],
            history_index: 0,
            tree,
            tree_scroll: UniformListScrollHandle::new(),
            all_entries: Vec::new(),
            visible_entries: Vec::new(),
            selected_index: None,
            selected_indices: BTreeSet::new(),
            selection_anchor: None,
            list_scroll: UniformListScrollHandle::new(),
            sort_column: SortColumn::Name,
            sort_order: SortOrder::Asc,
            folders_first: true,
            show_hidden,
            filter_query: String::new(),
            path_editing: false,
            path_input,
            filter_input,
            inline_modal: None,
            inline_input,
            context_menu: None,
            info_modal: None,
            _subscriptions: subscriptions,
            sidebar_width: px(240.0),
            resizing_sidebar: false,
            shared_state,
            last_window_title: initial_title,
            status_message: None,
            icon_cache: IconCache::new(),
            quicklook_child: None,
            watcher,
        };

        app.reload_directory(initial_select.as_deref());
        app.scroll_tree_to_selected();
        window.focus(&app.list_focus);

        // Background poller for FSEvents notifications (lightweight 300ms check)
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let keep_going = this.update(cx, |app, cx| {
                    if app.watcher.take_dirty() {
                        let prev_selected = app.selected_entry().map(|e| e.path.clone());
                        app.reload_directory(prev_selected.as_deref());
                        app.tree.refresh(app.show_hidden);
                        cx.notify();
                    }
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();

        app
    }

    fn focus_active_pane(&self, window: &mut Window, _cx: &mut Context<Self>) {
        match self.active_pane {
            ActivePane::Tree => window.focus(&self.tree_focus),
            ActivePane::List => window.focus(&self.list_focus),
        }
    }

    fn file_clipboard(&self, cx: &App) -> Option<ClipboardMode> {
        self.shared_state.read(cx).file_clipboard.clone()
    }

    fn set_file_clipboard(&self, mode: Option<ClipboardMode>, cx: &mut Context<Self>) {
        self.shared_state.update(cx, |state, cx| {
            state.file_clipboard = mode;
            cx.emit(SharedStateEvent::ClipboardChanged);
        });
    }

    fn notify_favorites_changed(&self, cx: &mut Context<Self>) {
        self.shared_state.update(cx, |_, cx| {
            cx.emit(SharedStateEvent::FavoritesChanged);
        });
    }

    fn open_dir_in_new_window(&self, dir: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.window_bounds().get_bounds();
        open_silo_window(dir, None, Some(bounds), cx);
    }

    fn set_status(&mut self, text: impl Into<String>, is_error: bool) {
        self.status_message = Some(StatusMessage {
            text: text.into(),
            is_error,
        });
    }

    fn selected_entry(&self) -> Option<&FileEntry> {
        self.selected_index
            .and_then(|idx| self.visible_entries.get(idx))
    }

    fn selected_entries(&self) -> Vec<FileEntry> {
        if !self.selected_indices.is_empty() {
            self.selected_indices
                .iter()
                .filter_map(|&i| self.visible_entries.get(i).cloned())
                .collect()
        } else {
            self.selected_entry().cloned().into_iter().collect()
        }
    }

    fn select_single(&mut self, idx: usize) {
        self.selected_indices.clear();
        self.selected_indices.insert(idx);
        self.selected_index = Some(idx);
        self.selection_anchor = Some(idx);
    }

    fn toggle_select(&mut self, idx: usize) {
        if self.selected_indices.contains(&idx) {
            self.selected_indices.remove(&idx);
            if self.selected_index == Some(idx) {
                self.selected_index = self.selected_indices.iter().next_back().copied();
            }
        } else {
            self.selected_indices.insert(idx);
            self.selected_index = Some(idx);
            self.selection_anchor = Some(idx);
        }
    }

    fn select_range_to(&mut self, idx: usize) {
        let anchor = self.selection_anchor.or(self.selected_index).unwrap_or(idx);
        let (start, end) = if anchor <= idx {
            (anchor, idx)
        } else {
            (idx, anchor)
        };
        self.selected_indices.clear();
        for i in start..=end {
            if i < self.visible_entries.len() {
                self.selected_indices.insert(i);
            }
        }
        self.selected_index = Some(idx);
        self.selection_anchor = Some(anchor);
    }

    fn navigate_to(
        &mut self,
        path: PathBuf,
        record_history: bool,
        sync_tree: bool,
        select_item: Option<&Path>,
        cx: &mut Context<Self>,
    ) {
        if !path.is_dir() {
            self.set_status(format!("Not a directory: {}", path.display()), true);
            cx.notify();
            return;
        }

        if record_history && self.current_dir != path {
            self.history.truncate(self.history_index + 1);
            self.history.push(path.clone());
            self.history_index = self.history.len() - 1;
        }

        self.current_dir = path.clone();
        self.watcher.watch(&path);

        // Clear quick filter on folder navigation
        if !self.filter_query.is_empty() {
            self.filter_query.clear();
            self.filter_input.update(cx, |inp, cx| inp.set_text("", cx));
        }

        self.reload_directory(select_item);
        self.list_scroll.scroll_to_item(
            self.selected_index.unwrap_or(0),
            ScrollStrategy::Top,
        );

        if sync_tree {
            self.tree.reveal_and_select(&path, self.show_hidden);
            self.scroll_tree_to_selected();
        } else {
            self.tree.selected_path = Some(path);
        }

        self.status_message = None;
        cx.notify();
    }

    fn reload_directory(&mut self, select_path: Option<&Path>) {
        match list_directory(&self.current_dir, self.show_hidden) {
            Ok(entries) => {
                self.all_entries = entries;
                self.apply_filter_and_sort(select_path);
            }
            Err(err) => {
                self.all_entries.clear();
                self.visible_entries.clear();
                self.selected_index = None;
                self.set_status(format!("Cannot read folder: {err}"), true);
            }
        }
    }

    fn apply_filter_and_sort(&mut self, select_path: Option<&Path>) {
        let query = self.filter_query.trim().to_lowercase();
        let mut filtered: Vec<FileEntry> = if query.is_empty() {
            self.all_entries.clone()
        } else {
            self.all_entries
                .iter()
                .filter(|e| e.name.to_lowercase().contains(&query))
                .cloned()
                .collect()
        };

        sort_entries(
            &mut filtered,
            self.sort_column,
            self.sort_order,
            self.folders_first,
        );

        self.visible_entries = filtered;

        self.selected_indices.clear();
        if self.visible_entries.is_empty() {
            self.selected_index = None;
            self.selection_anchor = None;
        } else if let Some(target) = select_path {
            let idx = self
                .visible_entries
                .iter()
                .position(|e| e.path == target)
                .unwrap_or(0);
            self.select_single(idx);
        } else if let Some(idx) = self.selected_index {
            self.select_single(idx.min(self.visible_entries.len() - 1));
        } else {
            self.select_single(0);
        }
    }

    fn scroll_tree_to_selected(&self) {
        if let Some(idx) = self.tree.selected_row_index() {
            self.tree_scroll
                .scroll_to_item(idx, ScrollStrategy::Center);
        }
    }

    fn scroll_list_to_selected(&self) {
        if let Some(idx) = self.selected_index {
            self.list_scroll
                .scroll_to_item(idx, ScrollStrategy::Center);
        }
    }

    // --- Actions ---

    fn on_quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn on_new_window(&mut self, _: &NewWindow, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dir_in_new_window(self.current_dir.clone(), window, cx);
    }

    fn on_close_window(&mut self, _: &CloseWindow, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }

    fn on_switch_pane(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        self.active_pane = match self.active_pane {
            ActivePane::Tree => ActivePane::List,
            ActivePane::List => ActivePane::Tree,
        };
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    fn on_move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        match self.active_pane {
            ActivePane::Tree => {
                if let Some(path) = self.tree.move_selection(-1) {
                    self.scroll_tree_to_selected();
                    self.navigate_to(path, true, false, None, cx);
                }
            }
            ActivePane::List => {
                if self.visible_entries.is_empty() {
                    return;
                }
                let next = match self.selected_index {
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                };
                self.select_single(next);
                self.scroll_list_to_selected();
                cx.notify();
            }
        }
    }

    fn on_move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        match self.active_pane {
            ActivePane::Tree => {
                if let Some(path) = self.tree.move_selection(1) {
                    self.scroll_tree_to_selected();
                    self.navigate_to(path, true, false, None, cx);
                }
            }
            ActivePane::List => {
                if self.visible_entries.is_empty() {
                    return;
                }
                let max = self.visible_entries.len() - 1;
                let next = match self.selected_index {
                    Some(i) => (i + 1).min(max),
                    None => 0,
                };
                self.select_single(next);
                self.scroll_list_to_selected();
                cx.notify();
            }
        }
    }

    fn on_extend_select_up(
        &mut self,
        _: &ExtendSelectUp,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.visible_entries.is_empty() {
            return;
        }
        let next = self.selected_index.map(|i| i.saturating_sub(1)).unwrap_or(0);
        self.select_range_to(next);
        self.scroll_list_to_selected();
        cx.notify();
    }

    fn on_extend_select_down(
        &mut self,
        _: &ExtendSelectDown,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.visible_entries.is_empty() {
            return;
        }
        let max = self.visible_entries.len() - 1;
        let next = self.selected_index.map(|i| (i + 1).min(max)).unwrap_or(0);
        self.select_range_to(next);
        self.scroll_list_to_selected();
        cx.notify();
    }

    fn on_select_all_files(
        &mut self,
        _: &SelectAllFiles,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.visible_entries.is_empty() {
            return;
        }
        self.selected_indices = (0..self.visible_entries.len()).collect();
        if self.selected_index.is_none() {
            self.selected_index = Some(0);
        }
        cx.notify();
    }

    fn on_quick_look(&mut self, _: &QuickLook, _: &mut Window, cx: &mut Context<Self>) {
        // If Quick Look is currently running, toggle it off like Finder
        if let Some(mut child) = self.quicklook_child.take() {
            let still_running = matches!(child.try_wait(), Ok(None));
            if still_running {
                let _ = child.kill();
                let _ = child.wait();
                cx.notify();
                return;
            }
        }

        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };

        match Command::new("qlmanage")
            .arg("-p")
            .arg(&entry.path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => {
                self.quicklook_child = Some(child);
            }
            Err(err) => {
                self.set_status(format!("Quick Look failed: {err}"), true);
                cx.notify();
            }
        }
    }

    fn on_show_info(&mut self, _: &ShowInfo, _: &mut Window, cx: &mut Context<Self>) {
        self.open_info_for_selected(cx);
    }

    fn open_info_for_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.selected_entry().cloned() {
            self.info_modal = Some(get_file_info(&entry));
            cx.notify();
        }
    }

    fn drop_files_into(&mut self, sources: &[PathBuf], dest_dir: &Path, cx: &mut Context<Self>) {
        self.apply_file_drop(sources, dest_dir, true, cx);
    }

    fn handle_external_drop(
        &mut self,
        sources: &[PathBuf],
        dest_dir: &Path,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        // If every dragged item originates from our currently open directory, treat it as an
        // internal Silo drag (Move). Otherwise it came from Finder or another app (Copy).
        let is_internal_move = sources
            .iter()
            .all(|p| p.parent() == Some(self.current_dir.as_path()));
        self.apply_file_drop(sources, dest_dir, is_internal_move, cx);
    }

    fn apply_file_drop(
        &mut self,
        sources: &[PathBuf],
        dest_dir: &Path,
        is_move: bool,
        cx: &mut Context<Self>,
    ) {
        let valid: Vec<PathBuf> = sources
            .iter()
            .filter(|src| {
                src.as_path() != dest_dir
                    && src.parent() != Some(dest_dir)
                    && !(src.is_dir() && dest_dir.starts_with(src))
            })
            .cloned()
            .collect();

        if valid.is_empty() {
            return;
        }

        match copy_or_move_items(&valid, dest_dir, is_move) {
            Ok(processed) => {
                let folder_name = dest_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| dest_dir.to_string_lossy().to_string());
                self.reload_directory(None);
                self.tree.refresh(self.show_hidden);
                let verb = if is_move { "Moved" } else { "Copied" };
                self.set_status(
                    format!("{verb} {} item(s) to '{}'", processed.len(), folder_name),
                    false,
                );
            }
            Err(err) => {
                let verb = if is_move { "Move" } else { "Copy" };
                self.set_status(format!("{verb} failed: {err}"), true);
            }
        }
        cx.notify();
    }

    fn on_tree_collapse(&mut self, _: &TreeCollapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.tree.selected_path.clone() else {
            return;
        };
        if self.tree.is_expanded(&sel) {
            self.tree.collapse(&sel);
            cx.notify();
        } else if let Some(parent) = sel.parent() {
            let parent_buf = parent.to_path_buf();
            self.navigate_to(parent_buf, true, true, None, cx);
        }
    }

    fn on_tree_expand(&mut self, _: &TreeExpand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.tree.selected_path.clone() else {
            return;
        };
        if !self.tree.is_expanded(&sel) {
            self.tree.expand(&sel, self.show_hidden);
            cx.notify();
        } else if let Some(path) = self.tree.move_selection(1) {
            self.scroll_tree_to_selected();
            self.navigate_to(path, true, false, None, cx);
        }
    }

    fn on_open_selected(&mut self, _: &OpenSelected, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_pane {
            ActivePane::Tree => {
                if let Some(sel) = self.tree.selected_path.clone() {
                    self.tree.toggle_expand(&sel, self.show_hidden);
                    self.navigate_to(sel, true, false, None, cx);
                }
            }
            ActivePane::List => {
                self.activate_selected_list_item(window, cx);
            }
        }
    }

    fn on_open_cmd_o(&mut self, _: &OpenWithCmdO, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_selected_list_item(window, cx);
    }

    fn activate_selected_list_item(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        if entry.is_browsable_folder() {
            self.navigate_to(entry.path, true, true, None, cx);
        } else if let Err(err) = open_item(&entry.path) {
            self.set_status(format!("Failed to open '{}': {err}", entry.name), true);
            cx.notify();
        }
    }

    fn on_go_parent(&mut self, _: &GoParent, _: &mut Window, cx: &mut Context<Self>) {
        let prev = self.current_dir.clone();
        if let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) {
            self.navigate_to(parent, true, true, Some(&prev), cx);
        }
    }

    fn on_go_back(&mut self, _: &GoBack, _: &mut Window, cx: &mut Context<Self>) {
        if self.history_index > 0 {
            self.history_index -= 1;
            let target = self.history[self.history_index].clone();
            self.navigate_to(target, false, true, None, cx);
        }
    }

    fn on_go_forward(&mut self, _: &GoForward, _: &mut Window, cx: &mut Context<Self>) {
        if self.history_index + 1 < self.history.len() {
            self.history_index += 1;
            let target = self.history[self.history_index].clone();
            self.navigate_to(target, false, true, None, cx);
        }
    }

    fn on_toggle_hidden(&mut self, _: &ToggleHidden, _: &mut Window, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        let prev = self.selected_entry().map(|e| e.path.clone());
        self.reload_directory(prev.as_deref());
        self.tree.refresh(self.show_hidden);
        self.set_status(
            if self.show_hidden {
                "Showing hidden files"
            } else {
                "Hiding hidden files"
            },
            false,
        );
        cx.notify();
    }

    fn start_new_folder_in(
        &mut self,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inline_modal = Some(InlineModal::NewFolder(parent));
        self.inline_input.update(cx, |inp, cx| {
            inp.set_text("Untitled Folder", cx);
            inp.select_all_text(cx);
        });
        let handle = self.inline_input.read(cx).focus_handle(cx);
        window.focus(&handle);
        cx.notify();
    }

    fn start_rename_path(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.inline_modal = Some(InlineModal::Rename(target));
        self.inline_input.update(cx, |inp, cx| {
            inp.set_text(name, cx);
            inp.select_filename_stem(cx);
        });
        let handle = self.inline_input.read(cx).focus_handle(cx);
        window.focus(&handle);
        cx.notify();
    }

    fn on_new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.current_dir.clone();
        self.start_new_folder_in(parent, window, cx);
    }

    fn on_rename_selected(
        &mut self,
        _: &RenameSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        self.start_rename_path(entry.path, window, cx);
    }

    fn commit_inline_modal(
        &mut self,
        raw_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.inline_modal.take() else {
            return;
        };

        match modal {
            InlineModal::NewFolder(parent) => match create_folder(&parent, raw_name) {
                Ok(created) => {
                    self.tree.expand(&parent, self.show_hidden);
                    self.tree.refresh(self.show_hidden);
                    if parent == self.current_dir {
                        self.reload_directory(Some(&created));
                        self.scroll_list_to_selected();
                    }
                    self.set_status(format!("Created folder '{}'", raw_name.trim()), false);
                }
                Err(err) => {
                    self.set_status(format!("Failed to create folder: {err}"), true);
                }
            },
            InlineModal::Rename(target) => match rename_item(&target, raw_name) {
                Ok(renamed) => {
                    if self.current_dir == target {
                        self.current_dir = renamed.clone();
                        self.watcher.watch(&renamed);
                        self.tree.reveal_and_select(&renamed, self.show_hidden);
                    }
                    self.reload_directory(Some(&renamed));
                    self.tree.refresh(self.show_hidden);
                    self.scroll_list_to_selected();
                    self.set_status(format!("Renamed to '{}'", raw_name.trim()), false);
                }
                Err(err) => {
                    self.set_status(format!("Rename failed: {err}"), true);
                }
            },
        }

        self.focus_active_pane(window, cx);
        cx.notify();
    }

    fn trash_specific_path(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        let label = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| target.to_string_lossy().to_string());
        let need_fallback_nav =
            self.current_dir == target || self.current_dir.starts_with(&target);
        let fallback_parent = target.parent().map(Path::to_path_buf);

        match trash_items(&[target.clone()]) {
            Ok(()) => {
                self.tree.remove_favorite(&target);
                if need_fallback_nav {
                    if let Some(parent) = fallback_parent {
                        self.navigate_to(parent, true, true, None, cx);
                    }
                } else {
                    self.reload_directory(None);
                }
                self.tree.refresh(self.show_hidden);
                self.set_status(format!("Moved '{}' to Trash", label), false);
            }
            Err(err) => {
                self.set_status(format!("Failed to trash '{}': {err}", label), true);
            }
        }
        cx.notify();
    }

    fn paste_into_dir(&mut self, dest_dir: &Path, cx: &mut Context<Self>) {
        let Some(mode) = self.file_clipboard(cx) else {
            return;
        };
        let (sources, is_cut) = match mode {
            ClipboardMode::Copy(paths) => (paths, false),
            ClipboardMode::Cut(paths) => (paths, true),
        };
        match copy_or_move_items(&sources, dest_dir, is_cut) {
            Ok(created) => {
                if is_cut {
                    self.set_file_clipboard(None, cx);
                }
                if dest_dir == self.current_dir {
                    let first = created.first().map(PathBuf::as_path);
                    self.reload_directory(first);
                    self.scroll_list_to_selected();
                } else {
                    self.reload_directory(None);
                }
                self.tree.refresh(self.show_hidden);
                let verb = if is_cut { "Moved" } else { "Copied" };
                self.set_status(format!("{verb} {} item(s)", created.len()), false);
            }
            Err(err) => {
                self.set_status(format!("Paste failed: {err}"), true);
            }
        }
        cx.notify();
    }

    fn open_info_for_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let meta = std::fs::metadata(path).ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let entry = FileEntry {
            name: name.clone(),
            path: path.to_path_buf(),
            is_dir,
            is_app_bundle: crate::fs::is_app_bundle_path(path, is_dir),
            is_symlink: false,
            is_hidden: crate::fs::is_hidden_name(&name),
            size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: meta.as_ref().and_then(|m| m.modified().ok()),
            kind: crate::fs::classify_kind(path, is_dir, false),
        };
        self.info_modal = Some(get_file_info(&entry));
        cx.notify();
    }

    fn on_copy_files(&mut self, _: &CopyFiles, _: &mut Window, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let msg = if entries.len() == 1 {
            format!("Copied '{}'", entries[0].display_name())
        } else {
            format!("Copied {} items", entries.len())
        };
        self.set_file_clipboard(Some(ClipboardMode::Copy(paths)), cx);
        self.set_status(msg, false);
        cx.notify();
    }

    fn on_cut_files(&mut self, _: &CutFiles, _: &mut Window, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let msg = if entries.len() == 1 {
            format!("Cut '{}'", entries[0].display_name())
        } else {
            format!("Cut {} items", entries.len())
        };
        self.set_file_clipboard(Some(ClipboardMode::Cut(paths)), cx);
        self.set_status(msg, false);
        cx.notify();
    }

    fn on_paste_files(&mut self, _: &PasteFiles, _: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.file_clipboard(cx) else {
            return;
        };
        let (sources, is_cut) = match mode {
            ClipboardMode::Copy(paths) => (paths, false),
            ClipboardMode::Cut(paths) => (paths, true),
        };
        match copy_or_move_items(&sources, &self.current_dir, is_cut) {
            Ok(created) => {
                if is_cut {
                    self.set_file_clipboard(None, cx);
                }
                let first = created.first().map(PathBuf::as_path);
                self.reload_directory(first);
                self.tree.refresh(self.show_hidden);
                self.scroll_list_to_selected();
                let verb = if is_cut { "Moved" } else { "Copied" };
                self.set_status(format!("{verb} {} item(s)", created.len()), false);
            }
            Err(err) => {
                self.set_status(format!("Paste failed: {err}"), true);
            }
        }
        cx.notify();
    }

    fn on_trash_selected(&mut self, _: &TrashSelected, _: &mut Window, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let label = if entries.len() == 1 {
            format!("'{}'", entries[0].display_name())
        } else {
            format!("{} items", entries.len())
        };
        match trash_items(&paths) {
            Ok(()) => {
                self.reload_directory(None);
                self.tree.refresh(self.show_hidden);
                self.set_status(format!("Moved {label} to Trash"), false);
            }
            Err(err) => {
                self.set_status(format!("Failed to trash {label}: {err}"), true);
            }
        }
        cx.notify();
    }

    fn on_copy_full_path(&mut self, _: &CopyFullPath, _: &mut Window, cx: &mut Context<Self>) {
        let text = match self.active_pane {
            ActivePane::List => {
                let entries = self.selected_entries();
                if entries.is_empty() {
                    self.current_dir.to_string_lossy().to_string()
                } else {
                    entries
                        .iter()
                        .map(|e| e.path.to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                }
            }
            ActivePane::Tree => self
                .tree
                .selected_path
                .clone()
                .unwrap_or_else(|| self.current_dir.clone())
                .to_string_lossy()
                .to_string(),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        let count = text.lines().count();
        let status = if count > 1 {
            format!("Copied {count} paths")
        } else {
            format!("Copied path: {text}")
        };
        self.set_status(status, false);
        cx.notify();
    }

    fn on_focus_path_bar(&mut self, _: &FocusPathBar, window: &mut Window, cx: &mut Context<Self>) {
        self.start_path_editing(window, cx);
    }

    fn start_path_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.path_editing = true;
        let current = self.current_dir.to_string_lossy().to_string();
        self.path_input.update(cx, |inp, cx| {
            inp.set_text(current, cx);
            inp.select_all_text(cx);
        });
        let handle = self.path_input.read(cx).focus_handle(cx);
        window.focus(&handle);
        cx.notify();
    }

    fn submit_path_input(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.path_editing = false;
        let expanded = expand_tilde(raw);
        let candidate = if expanded.is_absolute() {
            expanded
        } else {
            self.current_dir.join(expanded)
        };
        let resolved = std::fs::canonicalize(&candidate).unwrap_or(candidate);
        if resolved.is_dir() {
            self.navigate_to(resolved, true, true, None, cx);
        } else if resolved.is_file() {
            if let Some(parent) = resolved.parent().map(Path::to_path_buf) {
                self.navigate_to(parent, true, true, Some(&resolved), cx);
            }
        } else {
            self.set_status(format!("Path not found: {}", raw.trim()), true);
        }
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    fn on_focus_filter(&mut self, _: &FocusFilter, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.filter_input.read(cx).focus_handle(cx);
        window.focus(&handle);
        cx.notify();
    }

    fn on_cancel_active(&mut self, _: &CancelActive, window: &mut Window, cx: &mut Context<Self>) {
        if self.context_menu.is_some() {
            self.context_menu = None;
            cx.notify();
        } else if self.info_modal.is_some() {
            self.info_modal = None;
            self.focus_active_pane(window, cx);
            cx.notify();
        } else if self.inline_modal.is_some() {
            self.inline_modal = None;
            self.focus_active_pane(window, cx);
            cx.notify();
        } else if self.path_editing {
            self.path_editing = false;
            self.focus_active_pane(window, cx);
            cx.notify();
        } else if !self.filter_query.is_empty() {
            self.filter_query.clear();
            self.filter_input.update(cx, |inp, cx| inp.set_text("", cx));
            self.apply_filter_and_sort(None);
            cx.notify();
        } else if self.file_clipboard(cx).is_some() {
            self.set_file_clipboard(None, cx);
            self.set_status("Cleared file clipboard", false);
            cx.notify();
        }
    }

    fn click_sort_column(&mut self, col: SortColumn, cx: &mut Context<Self>) {
        if self.sort_column == col {
            self.sort_order = self.sort_order.toggle();
        } else {
            self.sort_column = col;
            self.sort_order = SortOrder::Asc;
        }
        let prev = self.selected_entry().map(|e| e.path.clone());
        self.apply_filter_and_sort(prev.as_deref());
        cx.notify();
    }

    fn toggle_folders_first(&mut self, cx: &mut Context<Self>) {
        self.folders_first = !self.folders_first;
        let prev = self.selected_entry().map(|e| e.path.clone());
        self.apply_filter_and_sort(prev.as_deref());
        cx.notify();
    }

    // --- Split Divider Resize ---

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resizing_sidebar {
            let clamped = event.position.x.max(px(160.0)).min(px(520.0));
            if self.sidebar_width != clamped {
                self.sidebar_width = clamped;
                cx.notify();
            }
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.resizing_sidebar {
            self.resizing_sidebar = false;
            cx.notify();
        }
    }

    // --- Rendering helpers ---

    fn render_toolbar(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_back = self.history_index > 0;
        let can_forward = self.history_index + 1 < self.history.len();
        let can_up = self.current_dir.parent().is_some();

        let nav_btn = |id: &'static str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(28.0))
                .h(px(26.0))
                .rounded(px(5.0))
                .text_size(px(13.0))
                .text_color(if enabled {
                    Theme::text_primary()
                } else {
                    Theme::text_muted()
                })
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(Theme::bg_hover()))
                })
                .child(label)
        };

        let toggle_pill = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(24.0))
                .px(px(8.0))
                .rounded(px(5.0))
                .cursor_pointer()
                .text_size(px(11.5))
                .bg(if active {
                    Theme::bg_button_active()
                } else {
                    gpui::transparent_black()
                })
                .border_1()
                .border_color(if active {
                    Theme::accent()
                } else {
                    Theme::border()
                })
                .text_color(if active {
                    Theme::accent()
                } else {
                    Theme::text_secondary()
                })
                .hover(|s| s.bg(Theme::bg_hover()))
                .child(label)
        };

        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(44.0))
            .px(px(10.0))
            .bg(Theme::bg_toolbar())
            .border_b_1()
            .border_color(Theme::border())
            // Back / Forward / Up
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(nav_btn("btn-back", "←", can_back).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.on_go_back(&GoBack, window, cx);
                        },
                    )))
                    .child(nav_btn("btn-fwd", "→", can_forward).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.on_go_forward(&GoForward, window, cx);
                        },
                    )))
                    .child(nav_btn("btn-up", "↑", can_up).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.on_go_parent(&GoParent, window, cx);
                        },
                    ))),
            )
            // Path bar (breadcrumbs or editable TextInput)
            .child(self.render_path_bar(cx))
            // Quick filter input
            .child(div().w(px(180.0)).flex_shrink_0().child(self.filter_input.clone()))
            // Toggles & New Folder
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .child(
                        toggle_pill("btn-folders-first", "Folders 1st", self.folders_first)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_folders_first(cx);
                            })),
                    )
                    .child(
                        toggle_pill("btn-hidden", "Hidden", self.show_hidden).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.on_toggle_hidden(&ToggleHidden, window, cx);
                            }),
                        ),
                    )
                    .child(
                        toggle_pill("btn-new-folder", "+ Folder", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.on_new_folder(&NewFolder, window, cx);
                            },
                        )),
                    )
                    .child(
                        toggle_pill("btn-new-window", "+ Window", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.on_new_window(&NewWindow, window, cx);
                            },
                        )),
                    ),
            )
    }

    fn render_path_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.path_editing {
            return div()
                .flex_1()
                .min_w(px(140.0))
                .child(self.path_input.clone())
                .into_any_element();
        }

        // Build breadcrumb segments
        let mut segments: Vec<(String, PathBuf)> = Vec::new();
        let mut accum = PathBuf::new();
        for comp in self.current_dir.components() {
            accum.push(comp.as_os_str());
            let label = match comp {
                std::path::Component::RootDir => "/".to_string(),
                other => other.as_os_str().to_string_lossy().to_string(),
            };
            segments.push((label, accum.clone()));
        }

        let mut bar = div()
            .id("path-breadcrumbs")
            .flex()
            .flex_1()
            .items_center()
            .min_w(px(140.0))
            .h(px(26.0))
            .px(px(8.0))
            .gap(px(2.0))
            .rounded(px(5.0))
            .bg(Theme::bg_input())
            .border_1()
            .border_color(Theme::border())
            .overflow_hidden()
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_path_editing(window, cx);
            }));

        let total = segments.len();
        for (i, (label, path)) in segments.into_iter().enumerate() {
            let is_last = i + 1 == total;
            let nav_path = path.clone();
            bar = bar.child(
                div()
                    .id(("crumb", i))
                    .px(px(4.0))
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(if is_last {
                        Theme::text_primary()
                    } else {
                        Theme::text_secondary()
                    })
                    .hover(|s| s.bg(Theme::bg_hover()).text_color(Theme::text_primary()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.navigate_to(nav_path.clone(), true, true, None, cx);
                    }))
                    .child(label),
            );
            if !is_last && i > 0 {
                bar = bar.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(Theme::text_muted())
                        .child("›"),
                );
            }
        }

        bar.into_any_element()
    }

    fn render_tree_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree_focused =
            self.tree_focus.is_focused(window) || self.active_pane == ActivePane::Tree;
        let row_count = self.tree.rows.len();

        div()
            .flex()
            .flex_col()
            .w(self.sidebar_width)
            .flex_shrink_0()
            .h_full()
            .bg(Theme::bg_sidebar())
            .key_context("SiloTree")
            .track_focus(&self.tree_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.active_pane = ActivePane::Tree;
                    window.focus(&this.tree_focus);
                    cx.notify();
                }),
            )
            .child(
                uniform_list(
                    "folder-tree",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                        let mut items = Vec::with_capacity(range.len());
                        let selected = this.tree.selected_path.as_deref();
                        for ix in range {
                            let row = &this.tree.rows[ix];
                            let el = match &row.kind {
                                TreeRowKind::SectionHeader(title) => div()
                                    .id(("tree-sec", ix))
                                    .flex()
                                    .items_center()
                                    .w_full()
                                    .h(px(26.0))
                                    .px(px(12.0))
                                    .pt(px(6.0))
                                    .text_size(px(10.5))
                                    .text_color(Theme::text_muted())
                                    .child(SharedString::from(title.clone()))
                                    .into_any_element(),
                                TreeRowKind::Favorite { label, icon, path } => {
                                    let is_selected = selected == Some(path.as_path());
                                    let nav_path = path.clone();
                                    let drop_path = path.clone();
                                    let ext_drop_path = path.clone();
                                    let ctx_fav_path = path.clone();
                                    div()
                                        .id(("tree-fav", ix))
                                        .flex()
                                        .items_center()
                                        .w_full()
                                        .gap(px(6.0))
                                        .h(px(26.0))
                                        .px(px(12.0))
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .bg(if is_selected {
                                            if tree_focused {
                                                Theme::bg_selected_active()
                                            } else {
                                                Theme::bg_selected_inactive()
                                            }
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .when(!is_selected, |d| {
                                            d.hover(|s| s.bg(Theme::bg_hover()))
                                        })
                                        .drag_over::<DraggedFiles>(|style, _, _, _| {
                                            style
                                                .bg(Theme::accent().opacity(0.28))
                                                .border_1()
                                                .border_color(Theme::accent())
                                        })
                                        .on_drop(cx.listener(
                                            move |this, dragged: &DraggedFiles, _, cx| {
                                                this.drop_files_into(&dragged.paths, &drop_path, cx);
                                            },
                                        ))
                                        .drag_over::<ExternalPaths>(|style, _, _, _| {
                                            style
                                                .bg(Theme::accent().opacity(0.28))
                                                .border_1()
                                                .border_color(Theme::accent())
                                        })
                                        .on_drop(cx.listener(
                                            move |this, ext: &ExternalPaths, _, cx| {
                                                cx.stop_propagation();
                                                this.handle_external_drop(
                                                    ext.paths(),
                                                    &ext_drop_path,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                                cx.stop_propagation();
                                                this.active_pane = ActivePane::Tree;
                                                window.focus(&this.tree_focus);
                                                this.context_menu = Some(ContextMenuState {
                                                    position: ev.position,
                                                    target_path: Some(ctx_fav_path.clone()),
                                                    target_is_dir: true,
                                                    from_tree: true,
                                                });
                                                cx.notify();
                                            }),
                                        )
                                        .text_size(px(12.5))
                                        .text_color(if is_selected && tree_focused {
                                            Theme::text_on_accent()
                                        } else {
                                            Theme::text_primary()
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.active_pane = ActivePane::Tree;
                                            window.focus(&this.tree_focus);
                                            this.navigate_to(nav_path.clone(), true, true, None, cx);
                                        }))
                                        .child(
                                            div()
                                                .w(px(16.0))
                                                .flex()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .text_color(if is_selected && tree_focused {
                                                    Theme::text_on_accent()
                                                } else {
                                                    Theme::folder_icon()
                                                })
                                                .child(*icon),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(SharedString::from(label.clone())),
                                        )
                                        .into_any_element()
                                }
                                TreeRowKind::Folder {
                                    label,
                                    path,
                                    depth,
                                    expanded,
                                    has_children,
                                    ..
                                } => {
                                    let is_selected = selected == Some(path.as_path());
                                    let nav_path = path.clone();
                                    let toggle_path = path.clone();
                                    let dbl_path = path.clone();
                                    let drop_path = path.clone();
                                    let ext_drop_path = path.clone();
                                    let ctx_tree_path = path.clone();
                                    let indent = px(8.0 + (*depth as f32) * 14.0);
                                    let arrow = if !*has_children {
                                        ""
                                    } else if *expanded {
                                        "▾"
                                    } else {
                                        "▸"
                                    };
                                    let folder_icon = if *expanded { "📂" } else { "📁" };

                                    div()
                                        .id(("tree-node", ix))
                                        .flex()
                                        .items_center()
                                        .w_full()
                                        .gap(px(4.0))
                                        .h(px(26.0))
                                        .pl(indent)
                                        .pr(px(8.0))
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .bg(if is_selected {
                                            if tree_focused {
                                                Theme::bg_selected_active()
                                            } else {
                                                Theme::bg_selected_inactive()
                                            }
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .when(!is_selected, |d| {
                                            d.hover(|s| s.bg(Theme::bg_hover()))
                                        })
                                        .drag_over::<DraggedFiles>(|style, _, _, _| {
                                            style
                                                .bg(Theme::accent().opacity(0.28))
                                                .border_1()
                                                .border_color(Theme::accent())
                                        })
                                        .on_drop(cx.listener(
                                            move |this, dragged: &DraggedFiles, _, cx| {
                                                this.drop_files_into(&dragged.paths, &drop_path, cx);
                                            },
                                        ))
                                        .drag_over::<ExternalPaths>(|style, _, _, _| {
                                            style
                                                .bg(Theme::accent().opacity(0.28))
                                                .border_1()
                                                .border_color(Theme::accent())
                                        })
                                        .on_drop(cx.listener(
                                            move |this, ext: &ExternalPaths, _, cx| {
                                                cx.stop_propagation();
                                                this.handle_external_drop(
                                                    ext.paths(),
                                                    &ext_drop_path,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                                cx.stop_propagation();
                                                this.active_pane = ActivePane::Tree;
                                                window.focus(&this.tree_focus);
                                                this.tree.selected_path =
                                                    Some(ctx_tree_path.clone());
                                                this.context_menu = Some(ContextMenuState {
                                                    position: ev.position,
                                                    target_path: Some(ctx_tree_path.clone()),
                                                    target_is_dir: true,
                                                    from_tree: true,
                                                });
                                                cx.notify();
                                            }),
                                        )
                                        .text_size(px(12.5))
                                        .text_color(if is_selected && tree_focused {
                                            Theme::text_on_accent()
                                        } else {
                                            Theme::text_primary()
                                        })
                                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                                            this.active_pane = ActivePane::Tree;
                                            window.focus(&this.tree_focus);
                                            if ev.click_count() >= 2 {
                                                this.tree.toggle_expand(&dbl_path, this.show_hidden);
                                            }
                                            this.navigate_to(nav_path.clone(), true, false, None, cx);
                                        }))
                                        .child(
                                            div()
                                                .id(("tree-arrow", ix))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .w(px(18.0))
                                                .h(px(18.0))
                                                .flex_shrink_0()
                                                .rounded(px(3.0))
                                                .text_size(px(13.5))
                                                .text_color(if is_selected && tree_focused {
                                                    Theme::text_on_accent()
                                                } else {
                                                    Theme::text_secondary()
                                                })
                                                .when(*has_children, |d| {
                                                    d.hover(|s| s.bg(Theme::bg_hover()))
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.tree
                                                        .toggle_expand(&toggle_path, this.show_hidden);
                                                    cx.notify();
                                                }))
                                                .child(arrow),
                                        )
                                        .child(
                                            div()
                                                .w(px(16.0))
                                                .flex()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .text_size(px(13.0))
                                                .child(folder_icon),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(SharedString::from(label.clone())),
                                        )
                                        .into_any_element()
                                }
                            };
                            items.push(el);
                        }
                        items
                    }),
                )
                .track_scroll(self.tree_scroll.clone())
                .w_full()
                .flex_1()
                .h_full()
                .px(px(4.0))
                .py(px(4.0)),
            )
    }

    fn render_divider(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("split-divider")
            .w(px(5.0))
            .h_full()
            .flex()
            .justify_center()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.resizing_sidebar = true;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(1.0))
                    .h_full()
                    .bg(if self.resizing_sidebar {
                        Theme::accent()
                    } else {
                        Theme::border()
                    }),
            )
    }

    fn render_table_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sort_indicator = |col: SortColumn| -> &'static str {
            if self.sort_column == col {
                match self.sort_order {
                    SortOrder::Asc => " ▲",
                    SortOrder::Desc => " ▼",
                }
            } else {
                ""
            }
        };

        let header_cell = |id: &'static str, label: &'static str, col: SortColumn| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h_full()
                .px(px(8.0))
                .cursor_pointer()
                .text_size(px(11.5))
                .text_color(if self.sort_column == col {
                    Theme::text_primary()
                } else {
                    Theme::text_secondary()
                })
                .hover(|s| s.bg(Theme::bg_hover()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.click_sort_column(col, cx);
                }))
                .child(format!("{label}{}", sort_indicator(col)))
        };

        div()
            .flex()
            .items_center()
            .w_full()
            .h(px(28.0))
            .px(px(6.0))
            .bg(Theme::bg_header())
            .border_b_1()
            .border_color(Theme::border())
            .child(
                header_cell("col-name", "이름", SortColumn::Name)
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                header_cell("col-size", "크기", SortColumn::Size)
                    .w(px(95.0))
                    .justify_end()
                    .flex_shrink_0(),
            )
            .child(
                header_cell("col-modified", "수정일", SortColumn::Modified)
                    .w(px(150.0))
                    .flex_shrink_0(),
            )
            .child(
                header_cell("col-kind", "종류", SortColumn::Kind)
                    .w(px(125.0))
                    .flex_shrink_0(),
            )
    }

    fn render_inline_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let modal = self.inline_modal.as_ref()?;
        let title = match modal {
            InlineModal::NewFolder(parent) if *parent != self.current_dir => {
                let name = parent
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| parent.to_string_lossy().to_string());
                format!("New Folder in '{name}':")
            }
            InlineModal::NewFolder(_) => "New Folder:".to_string(),
            InlineModal::Rename(_) => "Rename:".to_string(),
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(6.0))
                .bg(Theme::bg_toolbar())
                .border_b_1()
                .border_color(Theme::accent())
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(Theme::text_primary())
                        .flex_shrink_0()
                        .child(title),
                )
                .child(div().flex_1().child(self.inline_input.clone()))
                .child(
                    div()
                        .id("btn-inline-cancel")
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(Theme::text_secondary())
                        .hover(|s| s.bg(Theme::bg_hover()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.inline_modal = None;
                            this.focus_active_pane(window, cx);
                            cx.notify();
                        }))
                        .child("Esc"),
                ),
        )
    }

    fn render_file_list(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list_focused =
            self.list_focus.is_focused(window) || self.active_pane == ActivePane::List;
        let count = self.visible_entries.len();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(300.0))
            .h_full()
            .bg(Theme::bg_content())
            .key_context("SiloList")
            .track_focus(&self.list_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.context_menu = None;
                    this.active_pane = ActivePane::List;
                    window.focus(&this.list_focus);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.active_pane = ActivePane::List;
                    window.focus(&this.list_focus);
                    this.context_menu = Some(ContextMenuState {
                        position: ev.position,
                        target_path: None,
                        target_is_dir: true,
                        from_tree: false,
                    });
                    cx.notify();
                }),
            )
            .drag_over::<ExternalPaths>(|style, _, _, _| {
                style.border_2().border_color(Theme::accent())
            })
            .on_drop(cx.listener(|this, ext: &ExternalPaths, _, cx| {
                let dest = this.current_dir.clone();
                this.handle_external_drop(ext.paths(), &dest, cx);
            }))
            .child(self.render_table_header(cx))
            .children(self.render_inline_modal(cx))
            .child(if count == 0 {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .text_color(Theme::text_muted())
                    .child(if self.filter_query.is_empty() {
                        "Empty folder"
                    } else {
                        "No matching items"
                    })
                    .into_any_element()
            } else {
                uniform_list(
                    "file-list",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                        let mut items = Vec::with_capacity(range.len());
                        let clipboard = this.file_clipboard(cx);
                        let cut_paths: Option<&[PathBuf]> = match &clipboard {
                            Some(ClipboardMode::Cut(paths)) => Some(paths.as_slice()),
                            _ => None,
                        };

                        for ix in range {
                            let entry = this.visible_entries[ix].clone();
                            let is_selected = this.selected_indices.contains(&ix)
                                || this.selected_index == Some(ix);
                            let is_cut = cut_paths
                                .map(|ps| ps.iter().any(|p| p == &entry.path))
                                .unwrap_or(false);

                            let row_bg = if is_selected {
                                if list_focused {
                                    Theme::bg_selected_active()
                                } else {
                                    Theme::bg_selected_inactive()
                                }
                            } else if ix % 2 == 1 {
                                Theme::bg_row_alt()
                            } else {
                                gpui::transparent_black()
                            };

                            let primary_color = if is_selected && list_focused {
                                Theme::text_on_accent()
                            } else if entry.is_hidden || is_cut {
                                Theme::text_muted()
                            } else {
                                Theme::text_primary()
                            };

                            let secondary_color = if is_selected && list_focused {
                                Theme::text_on_accent()
                            } else {
                                Theme::text_secondary()
                            };

                            let size_str = format_size(entry.size, entry.is_dir);
                            let mod_str = format_modified(entry.modified);
                            let kind_str = entry.kind.clone();
                            let display_name = entry.display_name().to_string();

                            let leading_icon = if entry.is_app_bundle {
                                if let Some(png_path) = this.icon_cache.get_app_icon(&entry.path) {
                                    img(png_path)
                                        .size(px(18.0))
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .flex_shrink_0()
                                        .rounded(px(4.0))
                                        .bg(Theme::app_badge_bg())
                                        .text_size(px(10.5))
                                        .text_color(Theme::text_on_accent())
                                        .child("⌘")
                                        .into_any_element()
                                }
                            } else if entry.is_dir {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(18.0))
                                    .flex_shrink_0()
                                    .text_size(px(13.0))
                                    .child("📁")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(18.0))
                                    .flex_shrink_0()
                                    .text_size(px(12.5))
                                    .child("📄")
                                    .into_any_element()
                            };

                            // Build drag payload (all selected items if dragging a selected row, else just this row)
                            let drag_paths: Vec<PathBuf> = if is_selected && !this.selected_indices.is_empty() {
                                this.selected_entries()
                                    .into_iter()
                                    .map(|e| e.path)
                                    .collect()
                            } else {
                                vec![entry.path.clone()]
                            };
                            let drag_label = if drag_paths.len() > 1 {
                                format!("Move {} items", drag_paths.len())
                            } else {
                                format!("Move {}", display_name)
                            };
                            let drag_payload = DraggedFiles {
                                paths: drag_paths,
                                label: drag_label,
                            };

                            let is_folder_drop = entry.is_browsable_folder();
                            let drop_target = entry.path.clone();
                            let ctx_target_path = entry.path.clone();
                            let ctx_target_is_dir = entry.is_browsable_folder();

                            let row = div()
                                .id(("file-row", ix))
                                .flex()
                                .items_center()
                                .w_full()
                                .h(px(28.0))
                                .px(px(6.0))
                                .bg(row_bg)
                                .when(!is_selected, |d| {
                                    d.hover(|s| s.bg(Theme::bg_hover()))
                                })
                                .cursor_pointer()
                                .text_size(px(12.5))
                                .on_drag(drag_payload, |drag: &DraggedFiles, _, _, cx| {
                                    // Launch native macOS NSDraggingSession so users can drop onto
                                    // Finder, Desktop, Slack, VS Code, or back onto Silo folders.
                                    crate::drag_mac::begin_file_drag(&drag.paths);
                                    cx.new(|_| drag.clone())
                                })
                                .when(is_folder_drop, |d| {
                                    let drop_target = drop_target.clone();
                                    let ext_drop_target = drop_target.clone();
                                    d.drag_over::<DraggedFiles>(|style, _, _, _| {
                                        style
                                            .bg(Theme::accent().opacity(0.28))
                                            .border_1()
                                            .border_color(Theme::accent())
                                    })
                                    .on_drop(cx.listener(
                                        move |this, dragged: &DraggedFiles, _, cx| {
                                            this.drop_files_into(&dragged.paths, &drop_target, cx);
                                        },
                                    ))
                                    .drag_over::<ExternalPaths>(|style, _, _, _| {
                                        style
                                            .bg(Theme::accent().opacity(0.28))
                                            .border_1()
                                            .border_color(Theme::accent())
                                    })
                                    .on_drop(cx.listener(
                                        move |this, ext: &ExternalPaths, _, cx| {
                                            cx.stop_propagation();
                                            this.handle_external_drop(
                                                ext.paths(),
                                                &ext_drop_target,
                                                cx,
                                            );
                                        },
                                    ))
                                })
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.active_pane = ActivePane::List;
                                        window.focus(&this.list_focus);
                                        if !this.selected_indices.contains(&ix) {
                                            this.select_single(ix);
                                        }
                                        this.context_menu = Some(ContextMenuState {
                                            position: ev.position,
                                            target_path: Some(ctx_target_path.clone()),
                                            target_is_dir: ctx_target_is_dir,
                                            from_tree: false,
                                        });
                                        cx.notify();
                                    }),
                                )
                                .on_click(cx.listener(
                                    move |this, ev: &gpui::ClickEvent, window, cx| {
                                        this.context_menu = None;
                                        this.active_pane = ActivePane::List;
                                        window.focus(&this.list_focus);
                                        if ev.modifiers().platform {
                                            this.toggle_select(ix);
                                            cx.notify();
                                        } else if ev.modifiers().shift {
                                            this.select_range_to(ix);
                                            cx.notify();
                                        } else {
                                            this.select_single(ix);
                                            if ev.click_count() >= 2 {
                                                this.activate_selected_list_item(window, cx);
                                            } else {
                                                cx.notify();
                                            }
                                        }
                                    },
                                ))
                                // Name column
                                .child(
                                    div()
                                        .flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap(px(7.0))
                                        .px(px(8.0))
                                        .overflow_hidden()
                                        .child(leading_icon)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .text_color(primary_color)
                                                .child(SharedString::from(display_name)),
                                        ),
                                )
                                // Size column
                                .child(
                                    div()
                                        .w(px(95.0))
                                        .flex_shrink_0()
                                        .px(px(8.0))
                                        .flex()
                                        .justify_end()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_size(px(12.0))
                                        .text_color(secondary_color)
                                        .child(SharedString::from(size_str)),
                                )
                                // Modified column
                                .child(
                                    div()
                                        .w(px(150.0))
                                        .flex_shrink_0()
                                        .px(px(8.0))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_size(px(12.0))
                                        .text_color(secondary_color)
                                        .child(SharedString::from(mod_str)),
                                )
                                // Kind column
                                .child(
                                    div()
                                        .w(px(125.0))
                                        .flex_shrink_0()
                                        .px(px(8.0))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(12.0))
                                        .text_color(secondary_color)
                                        .child(SharedString::from(kind_str)),
                                );

                            items.push(row);
                        }
                        items
                    }),
                )
                .track_scroll(self.list_scroll.clone())
                .w_full()
                .flex_1()
                .h_full()
                .into_any_element()
            })
    }

    fn render_context_menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.context_menu.as_ref()?;
        let has_target = menu.target_path.is_some();
        let from_tree = menu.from_tree;
        let target_path = menu.target_path.clone();
        let target_is_dir = menu.target_is_dir;
        let has_clipboard = self.file_clipboard(cx).is_some();
        let fav_target: Option<PathBuf> = if menu.target_is_dir {
            Some(
                menu.target_path
                    .clone()
                    .unwrap_or_else(|| self.current_dir.clone()),
            )
        } else {
            None
        };
        let is_fav = fav_target
            .as_deref()
            .map(|p| self.tree.is_favorite(p))
            .unwrap_or(false);

        let is_protected_root = target_path.as_deref().map(|p| {
            p == Path::new("/")
                || p == Path::new("/Volumes")
                || dirs::home_dir().as_deref() == Some(p)
        }).unwrap_or(false);

        let win_size = window.viewport_size();
        let menu_w = px(215.0);
        let menu_h = px(350.0);
        let x = menu
            .position
            .x
            .min((win_size.width - menu_w - px(8.0)).max(px(8.0)))
            .max(px(8.0));
        let y = menu
            .position
            .y
            .min((win_size.height - menu_h - px(8.0)).max(px(8.0)))
            .max(px(8.0));

        let menu_item = |id: &'static str, label: &'static str, shortcut: &'static str, enabled: bool, danger: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(4.0))
                .text_size(px(12.0))
                .text_color(if !enabled {
                    Theme::text_muted()
                } else if danger {
                    Theme::danger()
                } else {
                    Theme::text_primary()
                })
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(Theme::bg_selected_active()).text_color(Theme::text_on_accent()))
                })
                .child(label)
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(Theme::text_muted())
                        .child(shortcut),
                )
        };

        let separator = || {
            div()
                .w_full()
                .h(px(1.0))
                .my(px(4.0))
                .bg(Theme::border())
        };

        let mut panel = div()
            .id("context-menu-panel")
            .absolute()
            .left(x)
            .top(y)
            .w(menu_w)
            .p(px(5.0))
            .rounded(px(8.0))
            .bg(Theme::bg_toolbar())
            .border_1()
            .border_color(Theme::border())
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        if from_tree {
            if let Some(dir_path) = target_path.clone() {
                let open_path = dir_path.clone();
                let open_new_win_path = dir_path.clone();
                let new_folder_parent = dir_path.clone();
                let copy_path = dir_path.clone();
                let cut_path = dir_path.clone();
                let paste_dir = dir_path.clone();
                let rename_path = dir_path.clone();
                let trash_path = dir_path.clone();
                let info_path = dir_path.clone();

                panel = panel
                    .child(menu_item("ctx-open", "열기", "⏎", true, false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.context_menu = None;
                            this.navigate_to(open_path.clone(), true, true, None, cx);
                        },
                    )))
                    .child(
                        menu_item("ctx-open-new-window", "새 창에서 열기", "⌘N", true, false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.context_menu = None;
                                this.open_dir_in_new_window(open_new_win_path.clone(), window, cx);
                            })),
                    )
                    .child(
                        menu_item("ctx-new-folder", "새 폴더", "⌘⇧N", true, false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.context_menu = None;
                                this.start_new_folder_in(new_folder_parent.clone(), window, cx);
                            }),
                        ),
                    )
                    .child(separator())
                    .child(menu_item("ctx-copy", "복사", "⌘C", true, false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.context_menu = None;
                            this.set_file_clipboard(
                                Some(ClipboardMode::Copy(vec![copy_path.clone()])),
                                cx,
                            );
                            this.set_status("Copied folder", false);
                            cx.notify();
                        },
                    )))
                    .child(
                        menu_item("ctx-cut", "잘라내기", "⌘X", !is_protected_root, false).when(
                            !is_protected_root,
                            |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.set_file_clipboard(
                                        Some(ClipboardMode::Cut(vec![cut_path.clone()])),
                                        cx,
                                    );
                                    this.set_status("Cut folder", false);
                                    cx.notify();
                                }))
                            },
                        ),
                    )
                    .child(
                        menu_item("ctx-paste", "여기에 붙여넣기", "⌘V", has_clipboard, false).when(
                            has_clipboard,
                            |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.paste_into_dir(&paste_dir, cx);
                                }))
                            },
                        ),
                    )
                    .child(separator())
                    .child(
                        menu_item("ctx-rename", "이름 변경", "F2", !is_protected_root, false).when(
                            !is_protected_root,
                            |d| {
                                d.on_click(cx.listener(move |this, _, window, cx| {
                                    this.context_menu = None;
                                    this.start_rename_path(rename_path.clone(), window, cx);
                                }))
                            },
                        ),
                    )
                    .child(
                        menu_item(
                            "ctx-trash",
                            "휴지통으로 이동",
                            "⌘⌫",
                            !is_protected_root,
                            true,
                        )
                        .when(!is_protected_root, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                this.trash_specific_path(trash_path.clone(), cx);
                            }))
                        }),
                    )
                    .child(separator())
                    .child(
                        menu_item("ctx-info", "파일 정보 보기", "⌘I", true, false).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                this.open_info_for_path(&info_path, cx);
                            }),
                        ),
                    );
            }
        } else if has_target {
            let new_win_dir = if target_is_dir {
                target_path.clone()
            } else {
                None
            };
            panel = panel
                .child(menu_item("ctx-open", "열기", "⏎", true, false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.context_menu = None;
                        this.activate_selected_list_item(window, cx);
                    },
                )))
                .when_some(new_win_dir, |p, dir_path| {
                    p.child(
                        menu_item("ctx-open-new-window", "새 창에서 열기", "⌘N", true, false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.context_menu = None;
                                this.open_dir_in_new_window(dir_path.clone(), window, cx);
                            })),
                    )
                })
                .child(menu_item("ctx-ql", "미리보기", "Space", true, false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.context_menu = None;
                        this.on_quick_look(&QuickLook, window, cx);
                    },
                )))
                .child(separator())
                .child(menu_item("ctx-copy", "복사", "⌘C", true, false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.context_menu = None;
                        this.on_copy_files(&CopyFiles, window, cx);
                    },
                )))
                .child(menu_item("ctx-cut", "잘라내기", "⌘X", true, false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.context_menu = None;
                        this.on_cut_files(&CutFiles, window, cx);
                    },
                )))
                .child(
                    menu_item("ctx-paste", "붙여넣기", "⌘V", has_clipboard, false).when(
                        has_clipboard,
                        |d| {
                            d.on_click(cx.listener(|this, _, window, cx| {
                                this.context_menu = None;
                                this.on_paste_files(&PasteFiles, window, cx);
                            }))
                        },
                    ),
                )
                .child(separator())
                .child(menu_item("ctx-rename", "이름 변경", "F2", true, false).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.context_menu = None;
                        this.on_rename_selected(&RenameSelected, window, cx);
                    }),
                ))
                .child(menu_item("ctx-trash", "휴지통으로 이동", "⌘⌫", true, true).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.context_menu = None;
                        this.on_trash_selected(&TrashSelected, window, cx);
                    }),
                ))
                .child(separator())
                .child(menu_item("ctx-info", "파일 정보 보기", "⌘I", true, false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        this.open_info_for_selected(cx);
                    }),
                ));
        } else {
            panel = panel
                .child(
                    menu_item("ctx-open-new-window", "새 창에서 열기", "⌘N", true, false).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.context_menu = None;
                            this.open_dir_in_new_window(this.current_dir.clone(), window, cx);
                        }),
                    ),
                )
                .child(
                    menu_item("ctx-new-folder", "새 폴더", "⌘⇧N", true, false).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.context_menu = None;
                            this.on_new_folder(&NewFolder, window, cx);
                        }),
                    ),
                )
                .child(
                    menu_item("ctx-paste", "붙여넣기", "⌘V", has_clipboard, false).when(
                        has_clipboard,
                        |d| {
                            d.on_click(cx.listener(|this, _, window, cx| {
                                this.context_menu = None;
                                this.on_paste_files(&PasteFiles, window, cx);
                            }))
                        },
                    ),
                );
        }

        if let Some(fav_path) = fav_target {
            let fav_label = if is_fav {
                "즐겨찾기에서 제거"
            } else {
                "즐겨찾기에 추가"
            };
            panel = panel.child(
                menu_item("ctx-fav", fav_label, "★", true, false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.context_menu = None;
                        if is_fav {
                            if this.tree.remove_favorite(&fav_path) {
                                this.notify_favorites_changed(cx);
                            }
                            this.set_status("Removed from Favorites", false);
                        } else {
                            if this.tree.add_favorite(fav_path.clone()) {
                                this.notify_favorites_changed(cx);
                            }
                            this.set_status("Added to Favorites", false);
                        }
                        cx.notify();
                    },
                )),
            );
        }

        let copy_path_target = target_path.clone();
        panel = panel.child(
            menu_item("ctx-copy-path", "전체 경로 복사", "⌘⌥C", true, false).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.context_menu = None;
                    if from_tree {
                        if let Some(p) = &copy_path_target {
                            let text = p.to_string_lossy().to_string();
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            this.set_status(format!("Copied path: {text}"), false);
                            cx.notify();
                        }
                    } else {
                        this.on_copy_full_path(&CopyFullPath, window, cx);
                    }
                },
            )),
        );

        Some(
            div()
                .id("context-menu-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        cx.notify();
                    }),
                )
                .child(panel),
        )
    }

    fn render_info_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let info = self.info_modal.as_ref()?;
        let row = |label: &'static str, value: String| {
            div()
                .flex()
                .items_start()
                .gap(px(12.0))
                .py(px(4.0))
                .text_size(px(12.0))
                .child(
                    div()
                        .w(px(80.0))
                        .flex_shrink_0()
                        .text_color(Theme::text_secondary())
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(Theme::text_primary())
                        .child(SharedString::from(value)),
                )
        };

        Some(
            div()
                .id("info-modal-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000080))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.info_modal = None;
                        this.focus_active_pane(window, cx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("info-modal-card")
                        .w(px(440.0))
                        .p(px(16.0))
                        .rounded(px(10.0))
                        .bg(Theme::bg_toolbar())
                        .border_1()
                        .border_color(Theme::border())
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pb(px(8.0))
                                .border_b_1()
                                .border_color(Theme::border())
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .text_color(Theme::text_primary())
                                        .child(SharedString::from(info.display_name.clone())),
                                )
                                .child(
                                    div()
                                        .id("btn-close-info")
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(11.5))
                                        .text_color(Theme::text_secondary())
                                        .hover(|s| s.bg(Theme::bg_hover()))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.info_modal = None;
                                            this.focus_active_pane(window, cx);
                                            cx.notify();
                                        }))
                                        .child("닫기"),
                                ),
                        )
                        .child(row("종류", info.kind.clone()))
                        .child(row(
                            if info.is_dir { "항목" } else { "크기" },
                            info.size_text.clone(),
                        ))
                        .child(row("위치", info.path.to_string_lossy().to_string()))
                        .child(row("생성일", info.created.clone()))
                        .child(row("수정일", info.modified.clone()))
                        .child(row("권한", info.permissions.clone())),
                ),
        )
    }

    fn render_status_bar(&self, cx: &App) -> impl IntoElement {
        let total = self.visible_entries.len();
        let selected_count = self.selected_indices.len();
        let count_text = if self.filter_query.is_empty() {
            if selected_count > 1 {
                format!("{total} items ({selected_count} selected)")
            } else {
                format!("{total} items")
            }
        } else {
            format!("{total} of {} items (filtered)", self.all_entries.len())
        };

        let clipboard_badge = self.file_clipboard(cx).map(|mode| match mode {
            ClipboardMode::Copy(paths) => format!("Copied: {} item(s)", paths.len()),
            ClipboardMode::Cut(paths) => format!("Cut: {} item(s)", paths.len()),
        });

        let status = self.status_message.as_ref();

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(24.0))
            .px(px(12.0))
            .bg(Theme::bg_toolbar())
            .border_t_1()
            .border_color(Theme::border())
            .text_size(px(11.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().text_color(Theme::text_secondary()).child(count_text))
                    .children(status.map(|s| {
                        div()
                            .text_color(if s.is_error {
                                Theme::danger()
                            } else {
                                Theme::success()
                            })
                            .child(SharedString::from(s.text.clone()))
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .children(clipboard_badge.map(|b| {
                        div()
                            .text_color(Theme::accent())
                            .child(SharedString::from(b))
                    }))
                    .child(
                        div()
                            .text_color(Theme::text_muted())
                            .child("Space: Preview  ⌘I: Info  F2: Rename  ⌘⇧N: Folder  ⌘⌫: Trash"),
                    ),
            )
    }
}

impl Render for SiloApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = format_window_title(&self.current_dir);
        if self.last_window_title != title {
            window.set_window_title(&title);
            self.last_window_title = title;
        }

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(Theme::bg_window())
            .text_color(Theme::text_primary())
            .key_context("SiloMain")
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_new_window))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_switch_pane))
            .on_action(cx.listener(Self::on_move_up))
            .on_action(cx.listener(Self::on_move_down))
            .on_action(cx.listener(Self::on_extend_select_up))
            .on_action(cx.listener(Self::on_extend_select_down))
            .on_action(cx.listener(Self::on_select_all_files))
            .on_action(cx.listener(Self::on_tree_collapse))
            .on_action(cx.listener(Self::on_tree_expand))
            .on_action(cx.listener(Self::on_open_selected))
            .on_action(cx.listener(Self::on_open_cmd_o))
            .on_action(cx.listener(Self::on_quick_look))
            .on_action(cx.listener(Self::on_show_info))
            .on_action(cx.listener(Self::on_go_parent))
            .on_action(cx.listener(Self::on_go_back))
            .on_action(cx.listener(Self::on_go_forward))
            .on_action(cx.listener(Self::on_toggle_hidden))
            .on_action(cx.listener(Self::on_new_folder))
            .on_action(cx.listener(Self::on_rename_selected))
            .on_action(cx.listener(Self::on_copy_files))
            .on_action(cx.listener(Self::on_cut_files))
            .on_action(cx.listener(Self::on_paste_files))
            .on_action(cx.listener(Self::on_trash_selected))
            .on_action(cx.listener(Self::on_copy_full_path))
            .on_action(cx.listener(Self::on_focus_path_bar))
            .on_action(cx.listener(Self::on_focus_filter))
            .on_action(cx.listener(Self::on_cancel_active))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            // Top bar
            .child(self.render_toolbar(window, cx))
            // Split body: Folder Tree | Divider | File List
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .child(self.render_tree_panel(window, cx))
                    .child(self.render_divider(cx))
                    .child(self.render_file_list(window, cx)),
            )
            // Status bar
            .child(self.render_status_bar(cx))
            // Floating overlays (Context Menu & Get Info modal)
            .children(self.render_context_menu(window, cx))
            .children(self.render_info_modal(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_window_title() {
        assert_eq!(format_window_title(Path::new("/")), "/ — Silo");
        if let Some(home) = dirs::home_dir() {
            assert_eq!(format_window_title(&home), "~ — Silo");
        }
        assert_eq!(
            format_window_title(Path::new("/tmp/my-folder")),
            "my-folder — Silo"
        );
    }

    #[test]
    fn test_cascade_bounds_normal_and_overflow() {
        let display = Bounds {
            origin: Point {
                x: px(0.0),
                y: px(0.0),
            },
            size: size(px(1440.0), px(900.0)),
        };
        let win = Bounds {
            origin: Point {
                x: px(100.0),
                y: px(80.0),
            },
            size: size(px(1100.0), px(720.0)),
        };

        let next = cascade_bounds(win, Some(display)).expect("should cascade within display");
        assert_eq!(next.origin.x, px(128.0));
        assert_eq!(next.origin.y, px(108.0));
        assert_eq!(next.size, win.size);

        let near_edge = Bounds {
            origin: Point {
                x: px(330.0),
                y: px(170.0),
            },
            size: size(px(1100.0), px(720.0)),
        };
        assert!(cascade_bounds(near_edge, Some(display)).is_none());
    }
}
