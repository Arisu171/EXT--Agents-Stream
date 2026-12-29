use super::chat::{self, Chat, Exits, ReviewView, SharedPending};
use super::pending::Pending;
use super::templates::{Asked, Field, TemplateEditor};
use super::{
    BLUE, BOLD, DIM, Flow, GREEN, Hits, LEAF, Pen, RED, SELECTED, SELECTED_DIM, View, YELLOW, edit_line, is_click,
    is_ctrl, keep_end, scroll_to, text_width, wheel,
};
use crate::buffer::{Buffer, Pos, glyphs};
use crate::command::{Kind, Request, Suggestion, list_command, resolve, slash_commands, split_slash, suggestions, verb};
use crate::config::Config;
use crate::launch::{self, Session};
use crate::presence::{Stage, is_marked, mark};
use crate::profiles::{Catalog, Profile, Template, save_template};
use crate::store::Store;
use anyhow::{Context, Result, bail};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent};
use crossterm::terminal::SetTitle;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use std::cell::RefCell;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub const TITLE: &str = "Easier Codex";
const PROMPT: &str = "❯ ";
const MAX_CHAT_ROWS: usize = 6;
const MENU_ROWS: usize = 12;
const MENU_ROWS_EDITING: usize = 20;
const REVIEW_START: Duration = Duration::from_secs(10);

/// Summary: One visible folder.
/// Notice: `has_children` stays unknown until the row is drawn, so large folders open quickly.
struct Row {
    path: PathBuf,
    name: String,
    depth: usize,
    is_open: bool,
    has_children: Option<bool>,
}

/// Summary: The folder tree. Row 0 is the folder `easier` was started in; it is always open.
struct Tree {
    rows: Vec<Row>,
    selected: usize,
    offset: usize,
}

fn subfolders(path: &Path) -> impl Iterator<Item = fs::DirEntry> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.filter(|entry| !is_hidden(entry) && fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()))
}

#[cfg(windows)]
fn is_hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 2;
    entry.metadata().is_ok_and(|m| m.file_attributes() & HIDDEN != 0)
}

#[cfg(not(windows))]
fn is_hidden(entry: &fs::DirEntry) -> bool {
    entry.file_name() == ".git"
}

impl Tree {
    fn new(root: PathBuf) -> Self {
        let name = root.to_string_lossy().into_owned();
        let row = Row { path: root, name, depth: 0, is_open: false, has_children: None };
        let mut tree = Self { rows: vec![row], selected: 0, offset: 0 };
        tree.open(0);
        tree
    }

    fn has_children(&mut self, index: usize) -> bool {
        let row = &mut self.rows[index];
        *row.has_children.get_or_insert_with(|| subfolders(&row.path).next().is_some())
    }

    fn open(&mut self, index: usize) {
        let row = &mut self.rows[index];
        if row.is_open {
            return;
        }
        let depth = if index == 0 { 0 } else { row.depth + 1 };
        let mut children: Vec<Row> = subfolders(&row.path)
            .map(|entry| Row {
                path: entry.path(),
                name: entry.file_name().to_string_lossy().into_owned(),
                depth,
                is_open: false,
                has_children: None,
            })
            .collect();
        children.sort_by_cached_key(|child| child.name.to_lowercase());
        row.has_children = Some(!children.is_empty());
        row.is_open = !children.is_empty() || index == 0;
        self.rows.splice(index + 1..index + 1, children);
    }

    fn close(&mut self, index: usize) {
        if index == 0 || !self.rows[index].is_open {
            return;
        }
        let depth = self.rows[index].depth;
        let inside = self.rows[index + 1..].iter().take_while(|row| row.depth > depth).count();
        self.rows.drain(index + 1..index + 1 + inside);
        self.rows[index].is_open = false;
        if self.selected > index {
            self.selected = if self.selected <= index + inside { index } else { self.selected - inside };
        }
    }

    fn parent(&self, index: usize) -> usize {
        let depth = self.rows[index].depth;
        self.rows[..index].iter().rposition(|row| row.depth < depth).unwrap_or(0)
    }

    /// Summary: Reads the folders again and keeps what was open and selected.
    fn refresh(&mut self) {
        let open: Vec<PathBuf> = self.rows.iter().filter(|row| row.is_open).map(|row| row.path.clone()).collect();
        let selected = self.rows[self.selected].path.clone();
        let offset = self.offset;
        *self = Self::new(self.rows[0].path.clone());
        let mut index = 1;
        while index < self.rows.len() {
            if open.contains(&self.rows[index].path) {
                self.open(index);
            }
            index += 1;
        }
        self.selected = self.rows.iter().position(|row| row.path == selected).unwrap_or(0);
        self.offset = offset;
    }
}

#[derive(Clone, Copy)]
enum Target {
    Folder(usize),
    Chat(usize),
    Prompt,
    Suggestion(usize),
    Field(Field, usize, Rect),
    ShellStep(isize),
    Menu,
}

/// Summary: A review tab that was requested and may not run yet.
/// Notice: Its mark counts as an open review, so commands in quick succession do not open a second one.
struct Starting {
    folder: PathBuf,
    at: Instant,
    _mark: File,
}

/// Summary: One screen row of the list below the prompt.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Title(&'static str),
    Entry(usize),
    Field(Field, usize),
}

/// Summary: The first screen of `easier`: a folder tree above a command prompt.
/// Notice: `waiting_submit` is set when Enter was pressed before the terminals were known, and tells whether a new
/// tab was asked for. `chats` are the terminals that run on this screen. `choice` is `None` until the user moves in
/// the list. `unnamed` holds a closed new template without a name.
pub struct Folders {
    store: Arc<Store>,
    tree: Tree,
    prompt: Buffer,
    config: Config,
    is_prompt_focused: bool,
    catalog: Option<Catalog>,
    loading: Receiver<Catalog>,
    choice: Option<usize>,
    editor: Option<TemplateEditor>,
    unnamed: Option<Template>,
    is_menu_dismissed: bool,
    history: Vec<String>,
    history_index: usize,
    starting: Vec<Starting>,
    waiting_submit: Option<bool>,
    chats: Vec<Rc<Chat>>,
    last_chat: Weak<Chat>,
    reviews: Vec<(PathBuf, Weak<RefCell<Pending>>)>,
    is_quit_asked: bool,
    message: Option<(String, Style)>,
    hits: Hits<Target>,
    prompt_text: Rect,
    tree_height: usize,
}

impl Folders {
    pub fn new(store: Arc<Store>, root: PathBuf) -> Self {
        let (sender, loading) = mpsc::channel();
        std::thread::spawn(move || sender.send(Catalog::load()));
        let (config, problem) = Config::load(store.home());
        Self {
            store,
            tree: Tree::new(root),
            prompt: Buffer::new(""),
            config,
            is_prompt_focused: true,
            catalog: None,
            loading,
            choice: None,
            editor: None,
            unnamed: None,
            is_menu_dismissed: false,
            history: Vec::new(),
            history_index: 0,
            starting: Vec::new(),
            waiting_submit: None,
            chats: Vec::new(),
            last_chat: Weak::new(),
            reviews: Vec::new(),
            is_quit_asked: false,
            message: problem.map(|text| (text, RED)),
            hits: Hits::default(),
            prompt_text: Rect::default(),
            tree_height: 0,
        }
    }

    /// Summary: Starts with a command in the prompt, as if the user had typed it and pressed Enter.
    pub fn with_command(mut self, command: &str) -> Self {
        self.set_prompt(command);
        self.wait_for_terminals(false);
        self
    }

    /// Summary: Starts with text in the prompt.
    pub fn with_prompt(mut self, text: &str) -> Self {
        self.set_prompt(text);
        self
    }

    fn menu(&self) -> Option<Vec<Suggestion>> {
        if !self.is_prompt_focused || self.is_menu_dismissed {
            return None;
        }
        if let Some(commands) = slash_commands(&self.prompt.text(), &self.config.slash_commands) {
            return Some(commands);
        }
        let catalog = self.catalog.as_ref()?;
        let editor = self.editor.as_ref();
        let mut menu = suggestions(&self.prompt.text(), catalog, editor.map(|e| e.id.as_str()))?;
        menu.retain(|item| !editor.is_some_and(|e| e.is_new && e.id == item.id));
        Some(menu)
    }

    fn is_in_field(&self) -> bool {
        self.is_prompt_focused && self.editor.as_ref().is_some_and(|editor| editor.field.is_some())
    }

    fn is_open(&self, item: &Suggestion) -> bool {
        let is_same = |editor: &TemplateEditor| match item.kind {
            Kind::Command | Kind::Terminal => false,
            Kind::NewTemplate => editor.is_new,
            Kind::Template => editor.id == item.id,
        };
        self.editor.as_ref().is_some_and(is_same)
    }

    /// Summary: The selected entry: the open template, the one moved to, or the first one that can run.
    fn chosen(&self, menu: &[Suggestion]) -> Option<usize> {
        if self.is_in_field() {
            return menu.iter().position(|item| self.is_open(item));
        }
        let is_bare = split_slash(&self.prompt.text()).1.eq_ignore_ascii_case("open");
        let default = self.catalog.as_ref().map(|catalog| catalog.default_profile).filter(|_| is_bare);
        let first = || default.or_else(|| menu.iter().position(|item| item.kind != Kind::NewTemplate));
        self.choice.filter(|choice| *choice < menu.len()).or_else(first)
    }

    /// Summary: Hands the edits of the open template to the session, so `open -t` uses them.
    fn keep_edits(&mut self) {
        if let (Some(editor), Some(catalog)) = (&mut self.editor, &mut self.catalog)
            && let Some(template) = editor.take_changes()
        {
            catalog.keep(template);
        }
    }

    fn drop_editor(&mut self) {
        self.keep_edits();
        if let Some(editor) = self.editor.take().filter(|editor| editor.is_new) {
            self.unnamed = Some(editor.template()).filter(|template| template.name.is_empty());
        }
    }

    /// Summary: Closes the fields and selects the row of the template.
    /// Notice: When its name no longer matches the typed one, the prompt goes back to listing every template.
    fn close_editor(&mut self) {
        let Some(id) = self.editor.as_ref().map(|editor| editor.id.clone()) else { return };
        self.drop_editor();
        let find = |menu: Vec<Suggestion>| menu.iter().position(|item| item.id == id);
        let is_kept = self.catalog.iter().flat_map(|catalog| &catalog.templates).any(|t| t.id == id);
        if !is_kept {
            let menu = self.menu().unwrap_or_default();
            self.choice = menu.iter().position(|item| item.kind == Kind::NewTemplate);
            return;
        }
        if find(self.menu().unwrap_or_default()).is_none() {
            self.set_prompt(&format!("{} -t ", list_command(&self.prompt.text())));
        }
        self.choice = find(self.menu().unwrap_or_default());
    }

    fn open_editor(&mut self, item: &Suggestion) {
        self.drop_editor();
        self.message = None;
        let Some(catalog) = &self.catalog else { return };
        let is_new = item.kind == Kind::NewTemplate;
        let template = if is_new {
            let default = catalog.profiles.get(catalog.default_profile).map(|p| p.name.clone()).unwrap_or_default();
            self.unnamed.take().unwrap_or_else(|| Template::blank(default))
        } else {
            let Some(template) = catalog.templates.iter().find(|t| t.id == item.id) else { return };
            template.clone()
        };
        self.editor = Some(TemplateEditor::new(&template, is_new));
        let menu = self.menu().unwrap_or_default();
        self.choice = menu.iter().position(|item| self.is_open(item));
    }

    /// Summary: Writes a template of this session into the file the extension loads.
    fn save(&mut self, id: &str) {
        self.keep_edits();
        let result = self.try_save(id);
        self.message = Some(match result {
            Ok(name) => (format!("Saved {name} to your launch templates"), GREEN),
            Err(err) => (format!("{err:#}"), RED),
        });
    }

    fn try_save(&mut self, id: &str) -> Result<String> {
        if self.editor.as_ref().is_some_and(|editor| editor.id == id && editor.template().name.is_empty()) {
            bail!("The template needs a name");
        }
        let templates = self.catalog.as_mut().map(|catalog| &mut catalog.templates).context("No templates loaded")?;
        let index = templates.iter().position(|t| t.id == id).context("The template is empty")?;
        let template = &templates[index];
        if template.profile_id.is_empty() {
            bail!("The template needs a shell");
        }
        let is_taken = |t: &Template| t.id != id && t.name.to_lowercase() == template.name.to_lowercase();
        if templates.iter().any(is_taken) {
            bail!("Another template is already called {}", template.name);
        }
        let _lock = self.store.lock()?;
        save_template(template)?;
        templates[index].is_draft = false;
        let name = templates[index].name.clone();
        if let Some(editor) = self.editor.as_mut().filter(|editor| editor.id == id) {
            editor.is_new = false;
        }
        Ok(name)
    }

    fn list_templates(&mut self) {
        self.is_prompt_focused = true;
        self.set_prompt("edit ");
    }

    fn field_key(&mut self, key: &KeyEvent) {
        let (Some(editor), Some(catalog)) = (&mut self.editor, &self.catalog) else { return };
        match editor.key(key, &catalog.profiles) {
            Asked::Nothing => {}
            Asked::Close => self.close_editor(),
            Asked::Save => {
                let id = editor.id.clone();
                self.save(&id);
            }
            asked => {
                let menu = self.menu().unwrap_or_default();
                let row = self.chosen(&menu).unwrap_or(0);
                self.choice = Some(if matches!(asked, Asked::Below) { (row + 1) % menu.len().max(1) } else { row });
                if let Some(editor) = &mut self.editor {
                    editor.field = None;
                }
            }
        }
    }

    fn set_prompt(&mut self, text: &str) {
        self.prompt = Buffer::new(text);
        self.prompt.set_cursor(self.prompt.end());
        self.prompt_changed();
    }

    fn prompt_changed(&mut self) {
        self.drop_editor();
        self.choice = None;
        self.is_menu_dismissed = false;
        self.message = None;
        self.is_quit_asked = false;
    }

    /// Summary: Handles Enter in the prompt. With `in_tab` the terminal opens in a new tab.
    /// Notice: The number of a running terminal shows it again. A complete command runs, unless another entry
    /// was highlighted by hand. Then, and for the start of
    /// a name, Enter only fills in the highlighted entry. Any other input runs in the default terminal as typed,
    /// unless it starts with a slash: that always means a command of `easier`, so a mistake is reported.
    fn submit(&mut self, in_tab: bool) -> Result<Flow> {
        self.keep_edits();
        let typed = self.prompt.text().trim().to_owned();
        let (has_slash, input) = split_slash(&typed);
        let folder = self.tree.rows[self.tree.selected].path.clone();
        match input.to_lowercase().as_str() {
            "" if !has_slash => return Ok(Flow::Stay),
            "exit" | "quit" => return Ok(self.quit()),
            "diff" => return Ok(self.launch(&folder, None, None, in_tab)),
            _ => {}
        }
        let number = input.parse::<usize>().ok().filter(|_| !has_slash);
        if let Some(chat) = number.and_then(|number| self.chats.get(number.checked_sub(1)?)).cloned() {
            self.set_prompt("");
            return Ok(self.show_chat(chat));
        }
        let menu = self.menu().unwrap_or_default();
        let choice = self.chosen(&menu).map(|index| &menu[index]);
        if let Some(command) = choice.filter(|choice| choice.kind == Kind::Command).map(|choice| choice.command(&typed))
            && !command[1..].eq_ignore_ascii_case(&input)
        {
            self.set_prompt(&command);
            return Ok(Flow::Stay);
        }
        let is_known = !input.starts_with('/') && (verb(&input).is_some() || input.eq_ignore_ascii_case("new"));
        if has_slash && !is_known {
            self.reject_command(&input);
            return Ok(Flow::Stay);
        }
        let Some(catalog) = &self.catalog else {
            self.wait_for_terminals(in_tab);
            return Ok(Flow::Stay);
        };

        let request = resolve(&input, catalog);
        if let Some(choice) = choice.filter(|_| request.is_none() || self.choice.is_some()) {
            let command = choice.command(&typed);
            if choice.kind == Kind::NewTemplate {
                if self.is_open(choice) { self.enter_fields(false) } else { self.open_editor(choice) }
                return Ok(Flow::Stay);
            }
            if choice.kind != Kind::Command && split_slash(&command).1.to_lowercase() != input.to_lowercase() {
                self.set_prompt(&command);
                return Ok(Flow::Stay);
            }
        }
        match request {
            Some(Request::Edit(template)) => match menu.iter().find(|item| item.id == template.id) {
                Some(item) if self.is_open(item) => self.enter_fields(false),
                Some(item) => self.open_editor(item),
                None => {}
            },
            Some(Request::Open(profile, template)) => {
                let session = Session::new(profile, template);
                return Ok(self.launch(&folder, Some(profile.clone()), Some(session), in_tab));
            }
            None if has_slash => self.reject_command(&input),
            None => {
                let session = Session { title: typed.clone(), commands: vec![typed] };
                return Ok(self.launch(&folder, None, Some(session), in_tab));
            }
        }
        Ok(Flow::Stay)
    }

    /// Notice: The input stays in the prompt, so it can be corrected.
    fn reject_command(&mut self, input: &str) {
        self.message = Some((format!("The command /{input} does not exist"), RED));
    }

    fn wait_for_terminals(&mut self, in_tab: bool) {
        self.waiting_submit = Some(in_tab);
        self.message = Some(("Looking for terminals ...".into(), DIM));
    }

    /// Summary: Opens a session in a terminal, or only the review of the folder without a `session`.
    /// Input: The default terminal is used without a `profile`.
    /// Notice: Without `in_tab`, and where no tabs can be opened, it takes over this terminal until the user
    /// comes back.
    fn launch(&mut self, folder: &Path, profile: Option<Profile>, session: Option<Session>, in_tab: bool) -> Flow {
        let in_tab = in_tab && launch::has_tabs();
        if session.is_none() && !in_tab {
            self.remember(self.prompt.text().trim().to_owned());
            return Flow::Open(Box::new(ReviewView::new(self.pending_of(folder), None, self.exits())));
        }
        let Some(catalog) = &self.catalog else {
            self.wait_for_terminals(in_tab);
            return Flow::Stay;
        };
        let Some(profile) = profile.or_else(|| catalog.default_profile().cloned()) else {
            self.message = Some(("No terminal was found".into(), RED));
            return Flow::Stay;
        };
        if let Some(session) = session.as_ref().filter(|_| !in_tab) {
            let chat = Chat::new(folder.to_owned(), profile, session.clone(), self.pending_of(folder));
            self.remember(self.prompt.text().trim().to_owned());
            self.chats.push(chat.clone());
            return self.show_chat(chat);
        }

        let home = self.store.home();
        self.starting.retain(|start| start.at.elapsed() < REVIEW_START && !is_marked(home, &start.folder, Stage::Ready));
        let message = match launch::open_tab(home, folder, &profile, session.as_ref()) {
            Ok((text, has_new_review)) => {
                if has_new_review {
                    let mark = mark(home, folder, Stage::Open);
                    let start = |mark| Starting { folder: folder.to_owned(), at: Instant::now(), _mark: mark };
                    self.starting.extend(mark.map(start));
                }
                (text, BLUE)
            }
            Err(err) => (format!("{err:#}"), RED),
        };
        self.remember(self.prompt.text().trim().to_owned());
        self.message = Some(message);
        Flow::Stay
    }

    fn exits(&self) -> Exits {
        Exits { keys: self.config.shortcuts, has_home: true }
    }

    fn show_chat(&mut self, chat: Rc<Chat>) -> Flow {
        self.last_chat = Rc::downgrade(&chat);
        self.message = None;
        self.is_quit_asked = false;
        Flow::Suspend(chat::show(chat, self.exits(), false))
    }

    /// Summary: The review of a folder, shared by all its terminals on this screen.
    fn pending_of(&mut self, folder: &Path) -> SharedPending {
        self.reviews.retain(|(_, review)| review.strong_count() > 0);
        let known = self.reviews.iter().find(|(path, _)| path == folder);
        if let Some(pending) = known.and_then(|(_, review)| review.upgrade()) {
            return pending;
        }
        let pending = Rc::new(RefCell::new(Pending::new(self.store.clone(), folder.to_owned(), false)));
        self.reviews.push((folder.to_owned(), Rc::downgrade(&pending)));
        pending
    }

    /// Notice: Terminals that run on this screen end with it, so the first request only warns.
    fn quit(&mut self) -> Flow {
        self.forget_ended_chats();
        if self.chats.is_empty() || self.is_quit_asked {
            return Flow::Quit;
        }
        self.is_quit_asked = true;
        let text = match self.chats.len() {
            1 => "A terminal is still running here. Quit again to end it".to_owned(),
            count => format!("{count} terminals are still running here. Quit again to end them"),
        };
        self.message = Some((text, YELLOW));
        Flow::Stay
    }

    /// Output: Whether the list changed.
    fn forget_ended_chats(&mut self) -> bool {
        let count = self.chats.len();
        self.chats.retain(|chat| chat.is_running());
        self.chats.len() != count
    }

    fn draw_chats(&mut self, frame: &mut Frame, area: Rect) {
        let title_width = self.chats.iter().map(|chat| text_width(&chat.title)).max().unwrap_or(0).min(area.width / 2);
        let last = self.last_chat.upgrade();
        for (index, chat) in self.chats.iter().take(area.height as usize).enumerate() {
            let row = Rect::new(area.x, area.y + index as u16, area.width, 1);
            let mut pen = Pen::new(frame.buffer_mut(), row);
            pen.put(&format!("  {} ", index + 1), DIM);
            pen.put(LEAF, GREEN);
            let title = keep_end(&chat.title, title_width);
            let gap = title_width.saturating_sub(text_width(&title)) as usize + 3;
            pen.put(&format!(" {title}{}", " ".repeat(gap)), Style::new());
            if last.as_ref().is_some_and(|last| Rc::ptr_eq(last, chat)) {
                pen.put(&format!("{}  ", self.config.shortcuts.switch), BLUE);
            }
            let room = area.right().saturating_sub(pen.x);
            pen.put(&keep_end(&chat.folder.to_string_lossy(), room), DIM);
            self.hits.add(row, Target::Chat(index));
        }
    }

    fn remember(&mut self, input: String) {
        self.set_prompt("");
        if self.history.last() != Some(&input) {
            self.history.push(input);
        }
        self.history_index = self.history.len();
    }

    fn move_in_prompt(&mut self, step: isize) {
        let menu = self.menu().unwrap_or_default();
        if !menu.is_empty() {
            let chosen = self.chosen(&menu);
            if step > 0 && chosen.is_some_and(|index| self.is_open(&menu[index])) {
                self.enter_fields(false);
                return;
            }
            let index = match chosen {
                Some(index) => (index as isize + step).rem_euclid(menu.len() as isize) as usize,
                None if step < 0 => menu.len() - 1,
                None => 0,
            };
            self.choice = Some(index);
            if step < 0 && self.is_open(&menu[index]) {
                self.enter_fields(true);
            }
            return;
        }
        self.history_index = self.history_index.saturating_add_signed(step).min(self.history.len());
        let text = self.history.get(self.history_index).cloned().unwrap_or_default();
        self.set_prompt(&text);
        self.is_menu_dismissed = true;
    }

    fn enter_fields(&mut self, from_below: bool) {
        if let Some(editor) = &mut self.editor {
            editor.field = Some(Field::Name);
            if from_below {
                editor.enter_last();
            }
        }
    }

    /// Summary: Handles the keys that open, close, and save the selected template.
    /// Output: false when the key is meant for the prompt.
    fn entry_key(&mut self, key: &KeyEvent) -> bool {
        let is_save = is_ctrl(key, 'x') || is_ctrl(key, 's');
        if !is_save && !matches!(key.code, KeyCode::Left | KeyCode::Right) {
            return false;
        }
        let menu = self.menu().unwrap_or_default();
        let Some(item) = self.chosen(&menu).map(|index| &menu[index]) else { return false };
        let is_open = self.is_open(item);
        let is_at_end = self.prompt.cursor == self.prompt.end();
        match key.code {
            KeyCode::Left if is_open => self.close_editor(),
            KeyCode::Right if is_open => self.enter_fields(false),
            KeyCode::Right if item.kind == Kind::Terminal || !is_at_end && self.choice.is_none() => return false,
            KeyCode::Right if item.has_list() => self.set_prompt(&item.command("/")),
            KeyCode::Right if item.kind != Kind::Command => self.open_editor(item),
            _ if is_save && is_open => {
                let id = self.editor.as_ref().map(|editor| editor.id.clone()).unwrap_or_default();
                self.save(&id);
            }
            _ if is_save && item.is_draft => self.save(&item.id),
            _ => return false,
        }
        true
    }

    fn tree_key(&mut self, key: KeyEvent) {
        let (index, last) = (self.tree.selected, self.tree.rows.len() - 1);
        match key.code {
            KeyCode::Up => self.tree.selected = index.saturating_sub(1),
            KeyCode::Down => self.tree.selected = (index + 1).min(last),
            KeyCode::PageUp => self.tree.selected = index.saturating_sub(10),
            KeyCode::PageDown => self.tree.selected = (index + 10).min(last),
            KeyCode::Home => self.tree.selected = 0,
            KeyCode::End => self.tree.selected = last,
            KeyCode::Right | KeyCode::Enter => self.tree.open(index),
            KeyCode::Left | KeyCode::Backspace if self.tree.rows[index].is_open => self.tree.close(index),
            KeyCode::Left | KeyCode::Backspace => self.tree.selected = self.tree.parent(index),
            _ => {}
        }
        self.reveal_selected();
    }

    fn reveal_selected(&mut self) {
        let height = self.tree_height;
        scroll_to(&mut self.tree.offset, self.tree.selected, height);
    }

    fn draw_tree(&mut self, frame: &mut Frame, area: Rect) {
        self.tree_height = area.height as usize;
        self.tree.offset = self.tree.offset.min(self.tree.rows.len().saturating_sub(self.tree_height));
        for y in 0..self.tree_height {
            let index = self.tree.offset + y;
            if index >= self.tree.rows.len() {
                break;
            }
            let line = Rect::new(area.x, area.y + y as u16, area.width, 1);
            let has_children = index > 0 && self.tree.has_children(index);
            let row = &self.tree.rows[index];
            let mut style = if index == 0 { BOLD } else { Style::new() };
            if index == self.tree.selected {
                style = style.bg(if self.is_prompt_focused { SELECTED_DIM } else { SELECTED });
                frame.buffer_mut().set_style(line, style);
            }
            let mut pen = Pen::new(frame.buffer_mut(), line);
            if index == 0 {
                pen.put(&format!(" {}", keep_end(&row.name, area.width.saturating_sub(2))), style);
            } else {
                let marker = if !has_children { LEAF } else if row.is_open { "▾" } else { "▸" };
                pen.put(&" ".repeat(2 + row.depth * 2), style);
                pen.put(marker, style.patch(if has_children { BLUE } else { GREEN }));
                pen.put(&format!(" {}", row.name), style);
            }
            self.hits.add(line, Target::Folder(index));
        }
    }

    /// Summary: Splits the prompt text into screen rows.
    /// Output: Start and end byte of every row.
    fn prompt_rows(&self, width: usize) -> Vec<(usize, usize)> {
        let text = &self.prompt.lines()[0];
        let mut rows = Vec::new();
        let (mut start, mut used) = (0, 0);
        for glyph in glyphs(text) {
            if used + glyph.width > width {
                rows.push((start, glyph.col));
                (start, used) = (glyph.col, 0);
            }
            used += glyph.width;
        }
        if used >= width {
            rows.push((start, text.len()));
            start = text.len();
        }
        rows.push((start, text.len()));
        rows
    }

    fn draw_prompt(&mut self, frame: &mut Frame, area: Rect, rows: &[(usize, usize)]) {
        let rule = "─".repeat(area.width as usize);
        let has_cursor = self.is_prompt_focused && !self.is_in_field();
        let style = if has_cursor { BLUE } else { DIM };
        frame.buffer_mut().set_string(area.x, area.y, &rule, style);
        frame.buffer_mut().set_string(area.x, area.bottom() - 1, &rule, style);
        self.hits.add(area, Target::Prompt);
        self.prompt_text = Rect::new(area.x + 2, area.y + 1, area.width.saturating_sub(2), area.height - 2);
        frame.buffer_mut().set_string(area.x, area.y + 1, PROMPT, style);

        let text = self.prompt.lines()[0].clone();
        for (y, (start, end)) in rows.iter().enumerate() {
            let line = Rect { y: self.prompt_text.y + y as u16, height: 1, ..self.prompt_text };
            Pen::new(frame.buffer_mut(), line).put(&text[*start..*end], Style::new());
            let cursor = self.prompt.cursor.col;
            let is_last = y + 1 == rows.len();
            if has_cursor && cursor >= *start && (cursor < *end || is_last) {
                frame.set_cursor_position((line.x + text_width(&text[*start..cursor]), line.y));
            }
        }
        if text.is_empty() {
            let line = Rect { height: 1, ..self.prompt_text };
            Pen::new(frame.buffer_mut(), line).put("a command to run, such as claude, or / for the commands of Easier Codex", DIM);
        }
    }

    /// Summary: Lays out the list below the prompt, with the fields under the open template.
    fn menu_lines(&self, menu: &[Suggestion]) -> Vec<Line> {
        let mut lines = Vec::new();
        for (index, item) in menu.iter().enumerate() {
            if index == 0 || menu[index - 1].kind.group() != item.kind.group() {
                lines.push(Line::Title(item.kind.group()));
            }
            lines.push(Line::Entry(index));
            if let Some(editor) = self.editor.as_ref().filter(|_| self.is_open(item)) {
                lines.extend(editor.rows().map(|(field, line)| Line::Field(field, line)));
            }
        }
        lines
    }

    fn draw_menu(&mut self, frame: &mut Frame, mut area: Rect, menu: &[Suggestion], lines: &[Line]) {
        self.hits.add(area, Target::Menu);
        if (self.editor.is_some() || self.message.is_some()) && area.height > 1 {
            area.height -= 1;
            let status = Rect { y: area.bottom(), height: 1, ..area };
            let hint = "  Ctrl+X: save   Esc: close   ↑↓: fields   without saving, edits last until easier quits";
            let (text, style) = self.message.as_ref().map_or((hint.to_owned(), DIM), |(text, style)| (format!("  {text}"), *style));
            Pen::new(frame.buffer_mut(), status).put(&text, style);
        }
        let height = area.height as usize;
        let chosen = self.chosen(menu);
        let is_in_field = self.is_in_field();
        let is_current = |line: &Line| match line {
            Line::Field(field, line) => self.editor.as_ref().is_some_and(|editor| editor.is_current(*field, *line)),
            Line::Entry(index) => !is_in_field && Some(*index) == chosen,
            Line::Title(_) => false,
        };
        let mut offset = 0;
        let last_field = lines.iter().rposition(|line| matches!(line, Line::Field(..)));
        let current = lines.iter().position(is_current);
        let header = lines.iter().position(|line| matches!(line, Line::Entry(index) if self.is_open(&menu[*index])));
        for row in [last_field, header, current].into_iter().flatten() {
            scroll_to(&mut offset, row, height);
        }

        let name_width = menu.iter().map(|item| text_width(&item.name)).max().unwrap_or(0);
        let profiles = self.catalog.as_ref().map_or(&[][..], |catalog| &catalog.profiles);
        for (y, line) in lines.iter().skip(offset).take(height).enumerate() {
            let row = Rect::new(area.x, area.y + y as u16, area.width, 1);
            let index = match line {
                Line::Title(title) => {
                    Pen::new(frame.buffer_mut(), row).put(&format!("  {title}"), DIM.patch(BOLD));
                    continue;
                }
                Line::Field(field, number) => {
                    let Some(editor) = &self.editor else { continue };
                    let (text, arrows) = editor.draw(frame, row, (*field, *number), self.is_prompt_focused, profiles);
                    self.hits.add(row, Target::Field(*field, *number, text));
                    self.hits.add(arrows[0], Target::ShellStep(-1));
                    self.hits.add(arrows[1], Target::ShellStep(1));
                    continue;
                }
                Line::Entry(index) => *index,
            };
            let item = &menu[index];
            let style = if is_current(line) { BOLD.bg(SELECTED) } else { Style::new() };
            let (marker, marker_style) = match item.kind {
                Kind::Command if item.has_list() => ("▸", BLUE),
                Kind::Command | Kind::Terminal => (LEAF, GREEN),
                _ if self.is_open(item) => ("▾", BLUE),
                Kind::NewTemplate => ("+", BLUE),
                Kind::Template => ("▸", BLUE),
            };
            let mut pen = Pen::new(frame.buffer_mut(), row);
            pen.cells.set_style(row, style);
            pen.put("    ", style);
            pen.put(marker, style.patch(marker_style));
            pen.put(" ", style);
            let blue = style.patch(BLUE).patch(BOLD);
            let mut put_matched = |text: &str, matched: usize, rest: Style| {
                let split = text.char_indices().nth(matched).map_or(text.len(), |(at, _)| at);
                pen.put(&text[..split], blue);
                pen.put(&text[split..], rest);
            };
            put_matched(&item.name, if item.in_alias { 0 } else { item.matched }, style);
            put_matched(&" ".repeat((name_width - text_width(&item.name) + 3) as usize), 0, style);
            if item.is_draft {
                put_matched("not saved  ", 0, style.patch(YELLOW));
            }
            if let Some(alias) = &item.alias {
                put_matched(alias, if item.in_alias { item.matched } else { 0 }, style.patch(DIM));
                put_matched("  ", 0, style);
            }
            put_matched(&item.detail, 0, style.patch(DIM));
            self.hits.add(row, Target::Suggestion(index));
        }
    }
}

impl View for Folders {
    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.hits.clear();
        if area.height < 6 || area.width < 10 {
            return;
        }
        let prompt_rows = self.prompt_rows(area.width as usize - 2);
        let menu = self.menu().unwrap_or_default();
        let lines = self.menu_lines(&menu);
        let is_loading = self.catalog.is_none() && verb(&self.prompt.text()).is_some();
        let has_status = self.editor.is_some() || self.message.is_some();
        let limit = if self.editor.is_some() { MENU_ROWS_EDITING } else { MENU_ROWS };
        let wanted = (lines.len() + usize::from(has_status)).min(limit);
        let prompt_height = (prompt_rows.len() as u16 + 2).min(area.height - 3);
        let below = (wanted as u16).max(1).min(area.height - prompt_height - 2);
        let tree = Rect::new(area.x, area.y, area.width, area.height - prompt_height - below);
        let chats = (self.chats.len().min(MAX_CHAT_ROWS) as u16).min(tree.height.saturating_sub(4));
        let gap = u16::from(chats > 0);
        self.draw_tree(frame, Rect { height: tree.height - 1 - chats - gap, ..tree });
        self.draw_chats(frame, Rect { y: tree.bottom() - chats, height: chats, ..tree });
        let prompt = Rect::new(area.x, tree.bottom(), area.width, prompt_height);
        let visible = &prompt_rows[prompt_rows.len().saturating_sub(prompt_height as usize - 2)..];
        self.draw_prompt(frame, prompt, visible);

        let footer = Rect::new(area.x, prompt.bottom(), area.width, below);
        if let Some((text, style)) = self.message.as_ref().filter(|_| menu.is_empty()) {
            Pen::new(frame.buffer_mut(), footer).put(&format!("  {text}"), *style);
        } else if !menu.is_empty() {
            self.draw_menu(frame, footer, &menu, &lines);
        } else {
            let keys = self.config.shortcuts;
            let open_hint = format!(
                "  Enter: open here   Ctrl+Enter: new tab   Tab: folders   {}: pending files   {}: back here",
                keys.switch, keys.home
            );
            let hint = if is_loading {
                "  Looking for terminals ..."
            } else if self.is_prompt_focused {
                &open_hint
            } else {
                "  ↑↓ move   →/Enter open   ←/Backspace close   F5 refresh   Tab: command prompt"
            };
            Pen::new(frame.buffer_mut(), footer).put(hint, DIM);
        }
    }

    fn key(&mut self, key: KeyEvent) -> Result<Flow> {
        self.message = None;
        self.waiting_submit = None;
        if self.config.shortcuts.switch.is(&key) {
            self.forget_ended_chats();
            let last = self.last_chat.upgrade().filter(|chat| chat.is_running()).or_else(|| self.chats.last().cloned());
            if let Some(chat) = last {
                return Ok(self.show_chat(chat));
            }
            self.message = Some(("No terminal is running here".into(), DIM));
            return Ok(Flow::Stay);
        }
        if is_ctrl(&key, 'i') || key.code == KeyCode::F(2) || is_ctrl(&key, 'e') && !self.is_in_field() {
            self.list_templates();
            return Ok(Flow::Stay);
        }
        if self.is_in_field() && !matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::F(_)) {
            self.field_key(&key);
            return Ok(Flow::Stay);
        }
        if is_ctrl(&key, 'c') || is_ctrl(&key, 'd') && self.prompt.text().is_empty() {
            if self.prompt.text().is_empty() {
                return Ok(self.quit());
            }
            self.set_prompt("");
            return Ok(Flow::Stay);
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                self.keep_edits();
                self.is_prompt_focused = !self.is_prompt_focused;
            }
            KeyCode::F(5) => self.tree.refresh(),
            _ if !self.is_prompt_focused => self.tree_key(key),
            KeyCode::Enter => return self.submit(key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)),
            _ if is_ctrl(&key, 'j') => return self.submit(true),
            _ if self.entry_key(&key) => {}
            KeyCode::Esc if self.editor.is_some() => self.close_editor(),
            KeyCode::Esc => self.is_menu_dismissed = true,
            KeyCode::Up => self.move_in_prompt(-1),
            KeyCode::Down => self.move_in_prompt(1),
            _ => {
                let before = self.prompt.text();
                edit_line(&mut self.prompt, &key);
                if self.prompt.text() != before {
                    self.prompt_changed();
                }
            }
        }
        Ok(Flow::Stay)
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Result<Flow> {
        let rows = wheel(&mouse);
        if rows != 0 {
            let last = self.tree.rows.len().saturating_sub(self.tree_height);
            self.tree.offset = self.tree.offset.saturating_add_signed(rows).min(last);
        }
        if !is_click(&mouse) {
            return Ok(Flow::Stay);
        }
        self.message = None;
        let target = self.hits.at(&mouse);
        self.is_prompt_focused = !matches!(target, Some(Target::Folder(_)) | None);
        self.keep_edits();
        match target {
            Some(Target::Folder(index)) => {
                self.tree.selected = index;
                if self.tree.rows[index].is_open { self.tree.close(index) } else { self.tree.open(index) }
            }
            Some(Target::Chat(index)) => {
                if let Some(chat) = self.chats.get(index).filter(|chat| chat.is_running()).cloned() {
                    return Ok(self.show_chat(chat));
                }
            }
            Some(Target::Suggestion(index)) => {
                let menu = self.menu().unwrap_or_default();
                match menu.get(index) {
                    Some(item) if self.is_open(item) => self.close_editor(),
                    Some(item) if matches!(item.kind, Kind::Command | Kind::Terminal) => {
                        self.set_prompt(&item.command(&self.prompt.text()));
                    }
                    Some(item) => self.open_editor(item),
                    None => {}
                }
            }
            Some(Target::Field(field, line, text)) => {
                if let Some(editor) = &mut self.editor {
                    let x = mouse.column.saturating_sub(text.x) as usize;
                    editor.click(field, line, x, text.width as usize);
                }
            }
            Some(Target::ShellStep(step)) => {
                if let (Some(editor), Some(catalog)) = (&mut self.editor, &self.catalog) {
                    editor.step_shell(step, &catalog.profiles);
                }
            }
            Some(Target::Prompt) => {
                if let Some(editor) = &mut self.editor {
                    editor.field = None;
                }
                let rows = self.prompt_rows(self.prompt_text.width as usize);
                let y = mouse.row.saturating_sub(self.prompt_text.y) as usize;
                let (start, end) = rows[y.min(rows.len() - 1)];
                let x = mouse.column.saturating_sub(self.prompt_text.x) as usize;
                let col = start + crate::buffer::x_to_col(&self.prompt.lines()[0][start..end], x);
                self.prompt.set_cursor(Pos { line: 0, col });
            }
            Some(Target::Menu) | None => {}
        }
        Ok(Flow::Stay)
    }

    fn report(&mut self, problem: String) {
        self.message = Some((problem, RED));
    }

    fn shown(&mut self) {
        if let Some(failure) = self.chats.iter().find_map(|chat| chat.take_failure()) {
            self.message = Some((failure, RED));
        }
        self.forget_ended_chats();
        let _ = crossterm::execute!(std::io::stdout(), SetTitle(TITLE));
    }

    fn tick(&mut self) -> Result<Option<Flow>> {
        if self.forget_ended_chats() {
            return Ok(Some(Flow::Stay));
        }
        if self.catalog.is_some() {
            let is_due = self.editor.as_ref().is_some_and(TemplateEditor::is_due);
            if is_due {
                self.keep_edits();
            }
            return Ok(is_due.then_some(Flow::Stay));
        }
        match self.loading.try_recv() {
            Ok(catalog) => {
                self.catalog = Some(catalog);
                if let Some(in_tab) = self.waiting_submit.take() {
                    self.message = None;
                    return self.submit(in_tab).map(Some);
                }
            }
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => self.catalog = Some(Catalog::default()),
        }
        Ok(Some(Flow::Stay))
    }
}
