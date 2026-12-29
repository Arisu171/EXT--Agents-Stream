use super::editor::{Action, Editor, Sync, Toolbar};
use super::{
    BLUE, BOLD, DIM, Flow, GREEN, Hits, Pen, RED, SELECTED, View, WindowTitle, YELLOW, is_click, is_ctrl, keep_end,
    scroll_to, text_width, typed_char, wheel,
};
use crate::presence::{Stage, mark};
use crate::review::{FileSummary, Review, UndoScope, Undone, name};
use crate::rules::Rules;
use crate::settings::{check_settings, editor_settings};
use crate::store::{Store, path_key};
use crate::watch::{self, WatchEvent, Watching};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use crossterm::terminal::SetTitle;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(300);
const BUTTONS_WIDTH: u16 = 8;

enum Row {
    Folder { path: PathBuf, label: String, depth: usize },
    File { index: usize, depth: usize },
}

#[derive(Clone, Copy)]
enum Target {
    Row(usize),
    Accept(usize),
    Reject(usize),
    AcceptAll,
    RejectAll,
    Undo,
}

/// Summary: The review screen: a tree of pending files, and the editor of the file that is open.
/// Notice: `marks` tell other `easier` processes that this folder is under review while the screen exists. The list
/// is read when the screen is first shown, so a terminal of a folder with thousands of files opens at once.
pub struct Pending {
    root: PathBuf,
    store: Arc<Store>,
    review: Review,
    watching: Watching,
    is_ready: bool,
    marks: Vec<File>,
    _title: WindowTitle,
    failure: Option<String>,
    version: String,
    next_poll: Instant,
    files: Vec<FileSummary>,
    rows: Vec<Row>,
    closed: HashSet<PathBuf>,
    selected: usize,
    selected_file: PathBuf,
    offset: usize,
    height: usize,
    editor: Option<Editor>,
    message: Option<(String, Style)>,
    exit_hint: String,
    hits: Hits<Target>,
}

impl Pending {
    /// Input: `has_own_tab` tells whether other processes may point the user to this screen.
    pub fn new(store: Arc<Store>, root: PathBuf, has_own_tab: bool) -> Self {
        let marks = has_own_tab.then(|| mark(store.home(), &root, Stage::Open)).into_iter().flatten().collect();
        let rules = Rules::new(root.clone(), check_settings(&editor_settings()));
        Self {
            review: Review::new(store.clone(), root.clone()),
            watching: watch::spawn(root.clone(), rules, store.clone()),
            root,
            store,
            is_ready: false,
            marks,
            _title: WindowTitle::keep(),
            failure: None,
            version: String::new(),
            next_poll: Instant::now(),
            files: Vec::new(),
            rows: Vec::new(),
            closed: HashSet::new(),
            selected: 0,
            selected_file: PathBuf::new(),
            offset: 0,
            height: 0,
            editor: None,
            message: None,
            exit_hint: "q quit".into(),
            hits: Hits::default(),
        }
    }

    /// Summary: Waits until edits are recorded, for running a command before the screen is shown.
    pub fn wait_until_ready(&mut self, limit: Duration) {
        let started = Instant::now();
        while !self.is_ready && started.elapsed() < limit {
            self.follow_watcher();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Summary: Notices when edits are recorded, while another program uses the terminal.
    pub fn follow_until_ready(&mut self) -> bool {
        self.follow_watcher();
        self.is_ready
    }

    pub fn has_files(&mut self) -> bool {
        self.refresh_if_reviewed();
        !self.files.is_empty()
    }

    pub fn is_list(&self) -> bool {
        self.editor.is_none()
    }

    pub fn set_exit_hint(&mut self, hint: String) {
        self.exit_hint = hint;
    }

    fn say(&mut self, text: impl Into<String>, is_error: bool) {
        let text = text.into();
        match &mut self.editor {
            Some(editor) => editor.say(text, is_error),
            None => self.message = Some((text, if is_error { RED } else { BLUE })),
        }
    }

    /// Summary: Refreshes the list only when a review happened since the last time.
    /// Notice: Enough for moving between files, because `tick` follows the edits on disk.
    fn refresh_if_reviewed(&mut self) {
        if self.store.version() != self.version {
            self.refresh();
        }
    }

    fn refresh(&mut self) {
        self.version = self.store.version();
        match self.review.list() {
            Ok(files) => self.files = files,
            Err(err) => self.say(format!("{err:#}"), true),
        }
        self.lay_out();
        self.set_title();
    }

    fn set_title(&self) {
        let title = match self.files.len() {
            0 => format!("Pending: {}", name(&self.root)),
            count => format!("({count}) Pending: {}", name(&self.root)),
        };
        let _ = crossterm::execute!(std::io::stdout(), SetTitle(title));
    }

    fn row_path(&self, row: &Row) -> PathBuf {
        match row {
            Row::Folder { path, .. } => path.clone(),
            Row::File { index, .. } => self.files[*index].relative.clone(),
        }
    }

    /// Summary: Turns the sorted files into folder and file rows, and keeps the selected row.
    fn lay_out(&mut self) {
        let mut rows: Vec<Row> = Vec::new();
        let mut open: Vec<PathBuf> = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            let parent = file.relative.parent().unwrap_or(Path::new(""));
            open.retain(|folder| parent.starts_with(folder));
            let shown = open.last().cloned().unwrap_or_default();
            let missing: Vec<&Path> = parent.ancestors().take_while(|folder| **folder != *shown).collect();
            for folder in missing.iter().rev().filter(|folder| !folder.as_os_str().is_empty()) {
                if !open.iter().any(|above| self.closed.contains(above)) {
                    rows.push(Row::Folder { path: folder.to_path_buf(), label: name(folder), depth: open.len() });
                }
                open.push(folder.to_path_buf());
            }
            if !open.iter().any(|folder| self.closed.contains(folder)) {
                rows.push(Row::File { index, depth: open.len() });
            }
        }
        let selected = self.rows.get(self.selected).map(|row| match row {
            Row::Folder { path, .. } => path.clone(),
            Row::File { .. } => self.selected_file.clone(),
        });
        self.rows = rows;
        let again = self.rows.iter().position(|row| Some(self.row_path(row)) == selected);
        self.select(again.unwrap_or(self.selected));
    }

    fn select(&mut self, row: usize) {
        self.selected = row.min(self.rows.len().saturating_sub(1));
        self.selected_file = self.rows.get(self.selected).map(|row| self.row_path(row)).unwrap_or_default();
    }

    fn all_files(&self) -> Vec<PathBuf> {
        self.files.iter().map(|file| file.path.clone()).collect()
    }

    fn files_of(&self, row: usize) -> Vec<PathBuf> {
        match self.rows.get(row) {
            Some(Row::File { index, .. }) => vec![self.files[*index].path.clone()],
            Some(Row::Folder { path, .. }) => {
                self.files.iter().filter(|f| f.relative.starts_with(path)).map(|f| f.path.clone()).collect()
            }
            None => Vec::new(),
        }
    }

    fn review_files(&mut self, paths: &[PathBuf], accept: bool) {
        if paths.is_empty() {
            return;
        }
        let done = if accept { self.review.accept_files(paths) } else { self.review.reject_files(paths) };
        self.refresh();
        let verb = if accept { "Accepted" } else { "Rejected" };
        match done {
            Ok(1) => self.say(format!("{verb} {}", name(&paths[0])), false),
            Ok(count) => self.say(format!("{verb} {count} files"), false),
            Err(err) => self.say(format!("{err:#}"), true),
        }
    }

    fn activate(&mut self, row: usize) {
        match self.rows.get(row) {
            Some(Row::File { index, .. }) => self.open_editor(self.files[*index].path.clone()),
            Some(Row::Folder { path, .. }) => {
                self.closed.remove(&path.clone());
                self.lay_out();
            }
            None => {}
        }
    }

    fn close_folder(&mut self, row: usize) {
        let folder = match self.rows.get(row) {
            Some(Row::Folder { path, .. }) if !self.closed.contains(path) => path.clone(),
            Some(other) => {
                let parent = self.row_path(other).parent().map(Path::to_owned).unwrap_or_default();
                let above = self.rows.iter().position(|r| matches!(r, Row::Folder { path, .. } if *path == parent));
                self.select(above.unwrap_or(self.selected));
                return;
            }
            None => return,
        };
        self.closed.insert(folder);
        self.lay_out();
    }

    fn open_editor(&mut self, path: PathBuf) {
        let title = path.strip_prefix(&self.root).unwrap_or(&path).to_string_lossy().into_owned();
        match Editor::open(&self.review, &path, title) {
            Ok(editor) => {
                self.editor = Some(editor);
                self.message = None;
                let row = self.rows.iter().position(|row| self.is_file_row(row, &path));
                self.select(row.unwrap_or(self.selected));
            }
            Err(err) => {
                self.editor = None;
                self.say(format!("{err:#}"), true);
            }
        }
    }

    fn is_file_row(&self, row: &Row, path: &Path) -> bool {
        matches!(row, Row::File { index, .. } if self.files[*index].path == path)
    }

    fn leave_editor(&mut self) {
        self.editor = None;
        self.refresh();
    }

    /// Summary: The files after one file in list order, wrapping around, without the file itself.
    fn files_after(&self, path: &Path) -> Vec<PathBuf> {
        let mut files = self.all_files();
        let index = files.iter().position(|file| path_key(file) == path_key(path));
        files.rotate_left(index.unwrap_or(0));
        if index.is_some() {
            files.remove(0);
        }
        files
    }

    /// Summary: Opens the first of the given files that is still pending.
    /// Output: false when none is left.
    fn open_next(&mut self, candidates: &[PathBuf]) -> bool {
        self.refresh_if_reviewed();
        let pending: HashSet<&Path> = self.files.iter().map(|file| file.path.as_path()).collect();
        let next = candidates.iter().find(|path| pending.contains(path.as_path())).cloned();
        if let Some(next) = next.clone() {
            self.open_editor(next);
        }
        next.is_some()
    }

    fn perform(&mut self, action: Action) {
        if let Err(err) = self.try_perform(action) {
            self.refresh();
            self.say(format!("{err:#}"), true);
        }
    }

    fn try_perform(&mut self, action: Action) -> Result<()> {
        let Some(editor) = &mut self.editor else { return Ok(()) };
        let path = editor.path.clone();
        match action {
            Action::Leave | Action::NextFile | Action::PreviousFile if editor.is_modified() => {
                editor.ask_save_before(action);
            }
            Action::Leave => {
                self.editor = None;
                self.refresh_if_reviewed();
            }
            Action::NextFile | Action::PreviousFile => {
                let mut files = self.files_after(&path);
                if action == Action::PreviousFile {
                    files.reverse();
                }
                self.open_next(&files);
            }
            Action::NextBlock => editor.step_block(true),
            Action::PreviousBlock => editor.step_block(false),
            Action::Save | Action::Overwrite => {
                editor.sync(&self.review)?;
                if editor.is_changed_outside() && action == Action::Save {
                    editor.ask_overwrite();
                    return Ok(());
                }
                editor.save(&self.review)?;
                editor.sync(&self.review)?;
                editor.say("Saved", false);
                let waiting = editor.take_waiting_action();
                self.refresh();
                if let Some(action) = waiting {
                    self.try_perform(action)?;
                }
            }
            Action::Discard => {
                editor.discard();
                if let Some(action) = editor.take_waiting_action() {
                    self.try_perform(action)?;
                }
            }
            Action::AcceptBlock | Action::RejectBlock => self.review_block(action == Action::AcceptBlock)?,
            Action::AcceptFile | Action::RejectFile => {
                if !self.is_up_to_date()? {
                    return Ok(());
                }
                let next = self.files_after(&path);
                let paths = [path.clone()];
                let accept = action == Action::AcceptFile;
                let count = if accept { self.review.accept_files(&paths)? } else { self.review.reject_files(&paths)? };
                if count > 0 && !self.open_next(&next) {
                    self.reload_editor()?;
                }
            }
            Action::UndoBlock | Action::UndoFile => {
                if !self.is_up_to_date()? {
                    return Ok(());
                }
                let scope = if action == Action::UndoBlock { UndoScope::Block } else { UndoScope::File };
                let undone = self.review.undo(scope, Some(&path))?;
                self.refresh();
                match undone.restored.first() {
                    Some(restored) if !undone.restored.contains(&path) => self.open_editor(restored.clone()),
                    _ => self.reload_editor()?,
                }
                self.report_undo(&undone);
            }
        }
        Ok(())
    }

    /// Summary: Saves the open file and makes sure that it shows what is on disk.
    /// Output: false when newer content was loaded, so the user can look at it before reviewing it.
    fn is_up_to_date(&mut self) -> Result<bool> {
        let Some(editor) = &mut self.editor else { return Ok(false) };
        let found = editor.sync(&self.review)?;
        if editor.is_changed_outside() {
            editor.ask_overwrite();
            return Ok(false);
        }
        match found {
            Sync::Deleted => {
                self.leave_editor();
                self.say("The file was deleted", true);
                Ok(false)
            }
            Sync::Reloaded => {
                editor.say("The file just changed on disk. Check it again", true);
                self.refresh();
                Ok(false)
            }
            Sync::Same => {
                if editor.is_modified() {
                    editor.save(&self.review)?;
                }
                Ok(true)
            }
        }
    }

    /// Notice: Goes to the following change afterwards. After the last change of the file it stays where it is.
    fn review_block(&mut self, accept: bool) -> Result<()> {
        if !self.is_up_to_date()? {
            return Ok(());
        }
        let Some(editor) = &mut self.editor else { return Ok(()) };
        let Some(index) = editor.current_block() else {
            editor.go_to_block(0);
            return Ok(());
        };
        let Some(block) = editor.block(index).cloned() else { return Ok(()) };
        let is_last = index + 1 == editor.block_count();
        let (path, text) = (editor.path.clone(), editor.text());
        if accept {
            self.review.accept_block(&path, &text, &block)?;
        } else {
            self.review.reject_block(&path, &text, editor.is_crlf(), &block)?;
        }
        let next = self.files_after(&path);
        self.refresh();
        if !path.exists() {
            if !self.open_next(&next) {
                self.leave_editor();
            }
            return Ok(());
        }
        self.reload_editor()?;
        if let Some(editor) = self.editor.as_mut().filter(|_| !is_last) {
            editor.go_to_block(index);
        }
        Ok(())
    }

    fn reload_editor(&mut self) -> Result<()> {
        let Some(editor) = &mut self.editor else { return Ok(()) };
        if editor.sync(&self.review)? == Sync::Deleted {
            self.leave_editor();
        }
        Ok(())
    }

    fn undo_from_list(&mut self) {
        match self.review.undo(UndoScope::File, None) {
            Ok(undone) => {
                self.refresh();
                self.report_undo(&undone);
            }
            Err(err) => self.say(format!("{err:#}"), true),
        }
    }

    fn report_undo(&mut self, undone: &Undone) {
        if !undone.failed.is_empty() {
            self.say(format!("Not undone, edited since the review: {}", undone.failed.join(", ")), true);
            return;
        }
        match undone.restored.as_slice() {
            [] => self.say("Nothing to undo", false),
            [one] => self.say(format!("Undone: {}", name(one)), false),
            many => self.say(format!("Undone: {} files", many.len()), false),
        }
    }

    fn draw_header(&mut self, frame: &mut Frame, area: Rect) {
        let additions: usize = self.files.iter().map(|f| f.additions).sum();
        let deletions: usize = self.files.iter().map(|f| f.deletions).sum();
        let mut pen = Pen::new(frame.buffer_mut(), area);
        pen.put(" Pending Files ", BOLD);
        pen.put(&format!(" {} ", self.files.len()), BOLD.patch(if self.files.is_empty() { DIM } else { BLUE }));
        pen.put(&format!(" +{additions}"), GREEN);
        pen.put(&format!(" -{deletions}  "), RED);
        let room = area.right().saturating_sub(pen.x);
        pen.put(&keep_end(&self.root.to_string_lossy(), room), DIM);
    }

    fn draw_rows(&mut self, frame: &mut Frame, area: Rect) {
        self.height = area.height as usize;
        self.offset = self.offset.min(self.rows.len().saturating_sub(self.height));
        if self.rows.is_empty() {
            let (text, style) = match &self.failure {
                Some(err) => (format!(" Edits are not recorded: {err}"), RED),
                None if self.is_ready => (" No pending files. Edits in this folder appear here.".to_owned(), DIM),
                None => (" Reading the folder ...".to_owned(), DIM),
            };
            Pen::new(frame.buffer_mut(), area).put(&text, style);
        }
        for (y, index) in (self.offset..self.rows.len()).take(self.height).enumerate() {
            let line = Rect::new(area.x, area.y + y as u16, area.width, 1);
            let style = if index == self.selected { Style::new().bg(SELECTED) } else { Style::new() };
            frame.buffer_mut().set_style(line, style);
            self.hits.add(line, Target::Row(index));
            let row = &self.rows[index];
            let (depth, marker, label, counts) = match row {
                Row::Folder { path, label, depth } => {
                    let inside = self.files.iter().filter(|f| f.relative.starts_with(path));
                    let counts = inside.fold((0, 0), |(a, d), f| (a + f.additions, d + f.deletions));
                    (*depth, if self.closed.contains(path) { "▸ " } else { "▾ " }, label.clone(), counts)
                }
                Row::File { index, depth } => {
                    let file = &self.files[*index];
                    let label = name(&file.relative) + if file.is_new { "  new" } else { "" };
                    (*depth, "", label, (file.additions, file.deletions))
                }
            };
            let (added, removed) = (format!("+{}", counts.0), format!(" -{}", counts.1));
            let buttons = line.right().saturating_sub(BUTTONS_WIDTH);
            let numbers = buttons.saturating_sub(text_width(&added) + text_width(&removed) + 1);
            let mut pen = Pen::new(frame.buffer_mut(), Rect { width: numbers.saturating_sub(line.x), ..line });
            pen.put(&" ".repeat(1 + depth * 2), style);
            pen.put(marker, style.patch(BLUE));
            pen.put(&label, style);
            pen = Pen::new(frame.buffer_mut(), Rect::new(numbers, line.y, line.right().saturating_sub(numbers), 1));
            pen.put(&added, style.patch(GREEN));
            pen.put(&removed, style.patch(RED));
            pen.x = buttons;
            self.hits.add(pen.put("  ✓ ", style.patch(GREEN)), Target::Accept(index));
            self.hits.add(pen.put(" ✗  ", style.patch(RED)), Target::Reject(index));
        }
    }

    fn draw_footer(&mut self, frame: &mut Frame, area: Rect) {
        let undo = self.review.undo_label(UndoScope::File, None);
        let mut pen = Pen::new(frame.buffer_mut(), Rect { height: 1, ..area });
        let mut button = |text: &str, style: Style, target: Target, is_enabled: bool| {
            let area = pen.put(text, if is_enabled { style } else { DIM });
            if is_enabled {
                self.hits.add(area, target);
            }
        };
        button(" ✓ Accept all (A) ", GREEN, Target::AcceptAll, !self.files.is_empty());
        button("  ✗ Reject all (R) ", RED, Target::RejectAll, !self.files.is_empty());
        let label = undo.as_ref().map_or("  ↺ Undo (u) ".to_owned(), |what| format!("  ↺ Undo {what} (u) "));
        button(&label, YELLOW, Target::Undo, undo.is_some());
        let line = Rect::new(area.x, area.y + 1, area.width, 1);
        let mut pen = Pen::new(frame.buffer_mut(), line);
        match &self.message {
            Some((text, style)) => pen.put(&format!(" {text}"), *style),
            None => {
                let hint = " ↑↓ move   →/Enter open   ← close folder   a accept   r reject   ";
                pen.put(&format!("{hint}{}", self.exit_hint), DIM)
            }
        };
    }

    /// Notice: Also runs when the watcher failed, so the terminal tab does not wait for nothing.
    fn watcher_started(&mut self) {
        self.is_ready = true;
        self.marks.extend(mark(self.store.home(), &self.root, Stage::Ready));
    }

    fn follow_watcher(&mut self) -> bool {
        let mut has_news = false;
        while let Ok(event) = self.watching.events.try_recv() {
            has_news = true;
            match event {
                WatchEvent::Ready => self.watcher_started(),
                WatchEvent::Changed => {}
                WatchEvent::BranchChanged(0) => {}
                WatchEvent::BranchChanged(count) => {
                    self.say(format!("The git branch changed. {count} pending files were cleared"), false);
                }
                WatchEvent::Failed(err) => {
                    self.watcher_started();
                    self.say(format!("Edits are not recorded: {err}"), true);
                    self.failure = Some(err);
                }
            }
        }
        has_news
    }
}

impl View for Pending {
    fn shown(&mut self) {
        self.refresh_if_reviewed();
        self.set_title();
    }

    fn report(&mut self, problem: String) {
        self.say(problem, true);
    }

    fn draw(&mut self, frame: &mut Frame) {
        if let Some(editor) = &mut self.editor {
            let index = self.files.iter().position(|file| file.path == editor.path);
            let toolbar = Toolbar {
                file: index.map_or(0, |index| index + 1),
                files: self.files.len(),
                can_undo_block: self.review.undo_label(UndoScope::Block, Some(&editor.path)).is_some(),
                can_undo_file: self.review.undo_label(UndoScope::File, Some(&editor.path)).is_some(),
            };
            editor.draw(frame, &toolbar);
            return;
        }
        let area = frame.area();
        self.hits.clear();
        if area.height < 5 || area.width < 20 {
            return;
        }
        self.draw_header(frame, Rect { height: 1, ..area });
        self.draw_rows(frame, Rect::new(area.x, area.y + 2, area.width, area.height - 4));
        self.draw_footer(frame, Rect::new(area.x, area.bottom() - 2, area.width, 2));
    }

    fn key(&mut self, key: KeyEvent) -> Result<Flow> {
        if let Some(editor) = &mut self.editor {
            if let Some(action) = editor.key(key) {
                self.perform(action);
            }
            return Ok(Flow::Stay);
        }
        self.message = None;
        if is_ctrl(&key, 'c') {
            return Ok(Flow::Quit);
        }
        let last = self.rows.len().saturating_sub(1);
        match key.code {
            KeyCode::Up => self.select(self.selected.saturating_sub(1)),
            KeyCode::Down => self.select(self.selected + 1),
            KeyCode::PageUp => self.select(self.selected.saturating_sub(10)),
            KeyCode::PageDown => self.select(self.selected + 10),
            KeyCode::Home => self.select(0),
            KeyCode::End => self.select(last),
            KeyCode::Right | KeyCode::Enter => self.activate(self.selected),
            KeyCode::Left | KeyCode::Backspace => self.close_folder(self.selected),
            _ => match typed_char(&key) {
                Some('a') => self.review_files(&self.files_of(self.selected), true),
                Some('r') => self.review_files(&self.files_of(self.selected), false),
                Some('A') => self.review_files(&self.all_files(), true),
                Some('R') => self.review_files(&self.all_files(), false),
                Some('u') => self.undo_from_list(),
                Some('q') => return Ok(Flow::Quit),
                _ => {}
            },
        }
        scroll_to(&mut self.offset, self.selected, self.height);
        Ok(Flow::Stay)
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Result<Flow> {
        if let Some(editor) = &mut self.editor {
            if let Some(action) = editor.mouse(mouse) {
                self.perform(action);
            }
            return Ok(Flow::Stay);
        }
        let last = self.rows.len().saturating_sub(self.height);
        self.offset = self.offset.saturating_add_signed(wheel(&mouse)).min(last);
        if !is_click(&mouse) {
            return Ok(Flow::Stay);
        }
        self.message = None;
        match self.hits.at(&mouse) {
            Some(Target::Row(row)) => {
                self.select(row);
                match &self.rows[row] {
                    Row::Folder { path, .. } if !self.closed.contains(path) => self.close_folder(row),
                    _ => self.activate(row),
                }
            }
            Some(Target::Accept(row)) => self.review_files(&self.files_of(row), true),
            Some(Target::Reject(row)) => self.review_files(&self.files_of(row), false),
            Some(Target::AcceptAll) => self.review_files(&self.all_files(), true),
            Some(Target::RejectAll) => self.review_files(&self.all_files(), false),
            Some(Target::Undo) => self.undo_from_list(),
            None => {}
        }
        Ok(Flow::Stay)
    }

    fn tick(&mut self) -> Result<Option<Flow>> {
        let mut is_dirty = self.editor.as_ref().is_some_and(Editor::is_coloring);
        let has_news = self.follow_watcher();
        if !has_news && Instant::now() < self.next_poll {
            return Ok(is_dirty.then_some(Flow::Stay));
        }
        self.next_poll = Instant::now() + POLL;
        if has_news || self.store.version() != self.version {
            self.refresh();
            is_dirty = true;
        }
        if let Some(editor) = &mut self.editor {
            match editor.sync(&self.review) {
                Ok(Sync::Same) => {}
                Ok(Sync::Reloaded) => is_dirty = true,
                Ok(Sync::Deleted) if editor.is_modified() => {}
                Ok(Sync::Deleted) => {
                    self.leave_editor();
                    self.say("The file was deleted", true);
                    is_dirty = true;
                }
                Err(err) => {
                    editor.say(format!("{err:#}"), true);
                    is_dirty = true;
                }
            }
        }
        Ok(is_dirty.then_some(Flow::Stay))
    }
}
