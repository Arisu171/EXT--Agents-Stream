use crate::settings::{editor_data_folder, editor_settings, editor_user_folders};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Extension ids that may hold saved launch templates, newest first.
const TEMPLATE_OWNERS: [&str; 2] = ["orias.easier-codex", "orias.agents-stream"];
const TEMPLATE_FILE: &str = "launch-templates.json";

/// Summary: A terminal the `open` command can open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, Option<String>>,
}

impl Profile {
    /// Summary: A second name to type, such as `cmd` for Command Prompt.
    pub fn alias(&self) -> Option<String> {
        let stem = self.program.file_stem()?.to_string_lossy().to_lowercase();
        (stem != "wsl" && !self.name.eq_ignore_ascii_case(&stem)).then_some(stem)
    }
}

/// Summary: A launch template: a terminal and the commands to run in it.
/// Notice: A draft was changed in this session and is not in the template file yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    pub profile_id: String,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(skip)]
    pub is_draft: bool,
}

impl Template {
    /// Summary: An empty draft with an id of the same form as the extension's.
    pub fn blank(profile_id: String) -> Self {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        Self { id: format!("tpl_{nanos:x}_{:x}", std::process::id()), profile_id, is_draft: true, ..Self::default() }
    }
}

/// Summary: Everything the `open` command can open.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub profiles: Vec<Profile>,
    pub templates: Vec<Template>,
    pub default_profile: usize,
}

impl Catalog {
    /// Summary: Loads the same terminals and templates as the + menu of Codex Agents.
    /// Notice: Lists WSL distributions with `wsl.exe`, which can take seconds. Call it off the UI thread.
    pub fn load() -> Self {
        let settings = editor_settings();
        let profiles = list_profiles(&settings);
        let default = settings.get("terminal.integrated.defaultProfile.windows").and_then(Value::as_str);
        Self {
            default_profile: profiles.iter().position(|p| Some(p.name.as_str()) == default).unwrap_or(0),
            profiles,
            templates: load_templates(),
        }
    }

    pub fn default_profile(&self) -> Option<&Profile> {
        self.profiles.get(self.default_profile)
    }

    /// Summary: The terminal of a template, or the default terminal when it no longer exists.
    pub fn profile_of(&self, template: &Template) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == template.profile_id).or(self.default_profile())
    }

    /// Summary: Takes over an edited template for this session.
    /// Notice: A template never loses its name: an empty one keeps the old name, and a new one waits for a name.
    pub fn keep(&mut self, mut template: Template) {
        let Some(known) = self.templates.iter_mut().find(|t| t.id == template.id) else {
            if !template.name.is_empty() {
                self.templates.push(template);
            }
            return;
        };
        if template.name.is_empty() {
            template.name = known.name.clone();
        }
        let is_same = (&template.name, &template.profile_id, &template.commands)
            == (&known.name, &known.profile_id, &known.commands);
        if !is_same {
            *known = Template { is_draft: true, ..template };
        }
    }
}

fn template_files() -> Vec<PathBuf> {
    let folders = editor_user_folders();
    let in_editor = |owner: &'static str| {
        folders.iter().map(move |folder| folder.join("globalStorage").join(owner).join(TEMPLATE_FILE))
    };
    let mut files: Vec<PathBuf> = TEMPLATE_OWNERS.into_iter().flat_map(in_editor).collect();
    if files.is_empty() {
        let folder = editor_data_folder().unwrap_or_else(std::env::temp_dir).join("Code").join("User");
        files.push(folder.join("globalStorage").join(TEMPLATE_OWNERS[0]).join(TEMPLATE_FILE));
    }
    files
}

/// Output: `None` when the file is missing or is not a list. An empty file counts as an empty list.
fn read_items(file: &Path) -> Option<Vec<Value>> {
    let bytes = fs::read(file).ok()?;
    if bytes.trim_ascii().is_empty() { Some(Vec::new()) } else { serde_json::from_slice(&bytes).ok() }
}

fn load_templates() -> Vec<Template> {
    let items = template_files().iter().find_map(|file| read_items(file)).unwrap_or_default();
    items
        .into_iter()
        .filter_map(|item| serde_json::from_value::<Template>(item).ok())
        .map(|t| Template {
            id: t.id.trim().to_owned(),
            name: single_spaced(&t.name),
            profile_id: t.profile_id.trim().to_owned(),
            commands: clean_commands(t.commands.iter().map(String::as_str)),
            is_draft: false,
        })
        .filter(|t| !t.id.is_empty() && !t.name.is_empty())
        .collect()
}

pub fn clean_commands<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    lines.map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect()
}

/// Summary: Writes one template into the file that the extension and `easier` load.
/// Notice: The file is read again first, so templates saved elsewhere in the meantime stay as they are.
pub fn save_template(template: &Template) -> Result<()> {
    let files = template_files();
    let found = files.iter().find_map(|file| Some((file, read_items(file)?)));
    let (file, mut items) = found.unwrap_or((&files[0], Vec::new()));
    if items.is_empty() && file.exists() && read_items(file).is_none() {
        bail!("{} is damaged; repair or delete it first", file.display());
    }
    let index = items.iter().position(|item| item.get("id").and_then(Value::as_str).map(str::trim) == Some(&template.id));
    let index = index.unwrap_or_else(|| {
        items.push(json!({}));
        items.len() - 1
    });
    items[index]["id"] = json!(template.id);
    items[index]["name"] = json!(template.name);
    items[index]["profileId"] = json!(template.profile_id);
    items[index]["commands"] = json!(template.commands);

    let write = || -> std::io::Result<()> {
        fs::create_dir_all(file.parent().unwrap_or(file))?;
        let temporary = file.with_extension("json.tmp");
        fs::write(&temporary, format!("{}\n", serde_json::to_string_pretty(&items)?))?;
        fs::rename(&temporary, file)
    };
    write().with_context(|| format!("cannot write {}", file.display()))
}

pub fn single_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Notice: The defaults are the built-in Windows profiles of VS Code, which are not stored in any file.
fn list_profiles(settings: &Map<String, Value>) -> Vec<Profile> {
    let mut raw = vec![
        ("PowerShell".to_owned(), json!({ "source": "PowerShell" })),
        ("Command Prompt".to_owned(), json!({ "source": "cmd" })),
        ("Git Bash".to_owned(), json!({ "source": "Git Bash" })),
    ];
    let own = settings.get("terminal.integrated.profiles.windows").and_then(Value::as_object);
    for (name, value) in own.into_iter().flatten() {
        match raw.iter_mut().find(|(known, _)| known == name) {
            Some(known) => known.1 = value.clone(),
            None => raw.push((name.clone(), value.clone())),
        }
    }

    let mut profiles: Vec<Profile> = raw.iter().filter_map(|(name, value)| resolve(name, value)).collect();
    let is_program = |p: &Profile, file: &str| crate::review::name(&p.program).eq_ignore_ascii_case(file);
    if let Some(bash) = git_bash().filter(|_| !profiles.iter().any(|p| is_program(p, "bash.exe"))) {
        profiles.push(Profile { name: "Git Bash".into(), program: bash, args: vec!["-i".into()], env: BTreeMap::new() });
    }
    if let Some(wsl) = system_file("wsl.exe") {
        for distro in wsl_distributions(&wsl) {
            let is_listed = |p: &Profile| {
                p.name == distro || is_program(p, "wsl.exe") && p.args.iter().any(|a| a.eq_ignore_ascii_case(&distro))
            };
            if !profiles.iter().any(is_listed) {
                let args = vec!["-d".into(), distro.clone()];
                profiles.push(Profile { name: distro, program: wsl.clone(), args, env: BTreeMap::new() });
            }
        }
    }
    profiles
}

fn resolve(name: &str, value: &Value) -> Option<Profile> {
    let strings = |value: Option<&Value>| -> Vec<String> {
        match value {
            Some(Value::String(one)) if !one.trim().is_empty() => vec![expand(one)],
            Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).map(expand).collect(),
            _ => Vec::new(),
        }
    };
    let mut args = strings(value.get("args"));
    let program = strings(value.get("path")).iter().find_map(|path| find_program(path.trim())).or_else(|| {
        let source = value.get("source")?.as_str()?.to_lowercase().replace(' ', "");
        let program = match source.as_str() {
            "powershell" => system_file("WindowsPowerShell/v1.0/powershell.exe"),
            "pwsh" => find_program("pwsh.exe"),
            "gitbash" => git_bash(),
            "wsl" => system_file("wsl.exe"),
            "cmd" | "commandprompt" => env::var_os("ComSpec").map(PathBuf::from).or_else(|| system_file("cmd.exe")),
            _ => None,
        };
        if source == "gitbash" && args.is_empty() {
            args = vec!["-i".into()];
        }
        program
    })?;
    if crate::review::name(&program).eq_ignore_ascii_case("bash.exe") && args.iter().any(|a| a == "--login") {
        args.retain(|a| a != "--login");
        if !args.iter().any(|a| a == "-i") {
            args.insert(0, "-i".into());
        }
    }
    let variables = value.get("env").and_then(Value::as_object).into_iter().flatten();
    Some(Profile {
        name: single_spaced(name),
        program,
        args,
        env: variables.map(|(key, value)| (key.clone(), value.as_str().map(expand))).collect(),
    })
}

/// Summary: Replaces `${env:NAME}`, `${userHome}`, and a leading `~`, as VS Code does.
fn expand(text: &str) -> String {
    let home = env::home_dir().unwrap_or_default().to_string_lossy().into_owned();
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        let variable = &rest[start + 2..start + length];
        out.push_str(&rest[..start]);
        match variable.split_once(':') {
            Some(("env", name)) => out.push_str(&env::var(name).unwrap_or_default()),
            _ if variable == "userHome" => out.push_str(&home),
            _ => out.push_str(&rest[start..=start + length]),
        }
        rest = &rest[start + length + 1..];
    }
    out.push_str(rest);
    match out.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => home + rest,
        _ => out,
    }
}

fn find_program(program: &str) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.components().count() > 1 {
        return path.is_file().then(|| path.to_owned());
    }
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths).map(|folder| folder.join(program)).find(|path| path.is_file())
}

fn system_file(relative: &str) -> Option<PathBuf> {
    let windows = env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    let file: PathBuf = windows.join("System32").join(relative).components().collect();
    file.is_file().then_some(file)
}

/// Notice: `bash.exe` on `PATH` is not used, because on Windows it usually is the WSL launcher.
fn git_bash() -> Option<PathBuf> {
    let from_git = find_program("git.exe").into_iter().flat_map(|git| {
        let folder = git.parent().map(Path::to_owned).unwrap_or_default();
        ["", "../bin", "../../bin"].map(|beside| folder.join(beside))
    });
    let installed = [("GIT_INSTALL_ROOT", "bin"), ("ProgramFiles", "Git/bin"), ("LOCALAPPDATA", "Programs/Git/bin")]
        .into_iter()
        .filter_map(|(variable, below)| Some(PathBuf::from(env::var_os(variable)?).join(below)));
    let file = installed.chain(from_git).map(|folder| folder.join("bash.exe")).find(|file| file.is_file())?;
    std::path::absolute(file).ok()
}

/// Notice: `wsl.exe` prints UTF-16, whose zero bytes are dropped because distribution names are ASCII.
fn wsl_distributions(wsl: &Path) -> Vec<String> {
    let Ok(output) = Command::new(wsl).args(["-l", "-q"]).output() else { return Vec::new() };
    if !output.status.success() {
        return Vec::new();
    }
    let bytes: Vec<u8> = output.stdout.into_iter().filter(|b| *b != 0 && b.is_ascii()).collect();
    String::from_utf8_lossy(&bytes).lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_profiles_replace_and_extend_the_defaults() {
        let settings = json!({ "terminal.integrated.profiles.windows": {
            "Git Bash": null,
            "Mine": { "path": ["C:\\missing.exe", "${env:ComSpec}"], "args": ["/d"], "env": { "A": "1", "B": null } },
        }});
        let profiles = list_profiles(settings.as_object().unwrap());
        let mine = profiles.iter().find(|p| p.name == "Mine").unwrap();
        assert_eq!((mine.args.as_slice(), mine.env["B"].clone()), (["/d".to_owned()].as_slice(), None));
        assert_eq!(mine.alias().as_deref(), Some("cmd"));
        assert_eq!(profiles[0].name, "PowerShell");
    }
}
