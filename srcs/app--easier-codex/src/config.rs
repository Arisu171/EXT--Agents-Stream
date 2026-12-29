use crate::settings::parse_jsonc;
use crate::terminal::{Shortcut, Shortcuts};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const FILE: &str = "config.json";
const SLASH_COMMANDS: [&str; 5] = ["new", "open", "edit", "diff", "exit"];

/// Summary: The user's own settings of the command line tool.
/// Notice: `slash_commands` are the commands listed after `/`, in this order. Other commands still work when typed.
pub struct Config {
    pub slash_commands: Vec<String>,
    pub shortcuts: Shortcuts,
}

impl Config {
    /// Summary: Reads `config.json` in the state folder and creates it with the defaults when it is missing.
    /// Output: The settings, and a message when the file cannot be used. A damaged file is never overwritten.
    pub fn load(home: &Path) -> (Self, Option<String>) {
        let file = home.join(FILE);
        let keys = Shortcuts::default();
        let defaults = || Self { slash_commands: SLASH_COMMANDS.map(str::to_owned).to_vec(), shortcuts: keys };
        let Ok(text) = fs::read_to_string(&file) else {
            let initial = json!({
                "slashCommands": SLASH_COMMANDS,
                "switchKey": keys.switch.to_string(),
                "homeKey": keys.home.to_string(),
            });
            let text = serde_json::to_string_pretty(&initial).unwrap_or_default();
            if let Ok(mut created) = OpenOptions::new().write(true).create_new(true).open(&file) {
                let _ = writeln!(created, "{text}");
            }
            return (defaults(), None);
        };
        let Some(settings) = parse_jsonc(&text) else {
            return (defaults(), Some(format!("{FILE} is damaged, so the defaults are used: {}", file.display())));
        };
        let listed = settings.get("slashCommands").and_then(Value::as_array).map(|items| {
            items.iter().filter_map(Value::as_str).map(|name| name.trim().trim_start_matches('/').to_lowercase()).collect()
        });
        let mut config = defaults();
        config.slash_commands = listed.unwrap_or(config.slash_commands);
        let mut problem = None;
        for (name, key) in [("switchKey", &mut config.shortcuts.switch), ("homeKey", &mut config.shortcuts.home)] {
            let Some(text) = settings.get(name).and_then(Value::as_str) else { continue };
            match Shortcut::parse(text) {
                Some(shortcut) => *key = shortcut,
                None => problem = Some(format!("{name} in {FILE} must be a function key such as F12 or Shift+F12")),
            }
        }
        if config.shortcuts.switch == config.shortcuts.home {
            config.shortcuts = keys;
            problem = Some(format!("switchKey and homeKey in {FILE} are the same, so the defaults are used"));
        }
        (config, problem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_reads_and_never_overwrites() {
        let home = std::env::temp_dir().join(format!("easier-config-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        assert_eq!(Config::load(&home).0.slash_commands, SLASH_COMMANDS);
        assert_eq!(Config::load(&home).0.slash_commands, SLASH_COMMANDS);
        fs::write(home.join(FILE), "{ // mine\n \"slashCommands\": [\"/Exit\", 1, \"edit\",] }").unwrap();
        assert_eq!(Config::load(&home).0.slash_commands, ["exit", "edit"]);
        assert_eq!(Config::load(&home).0.shortcuts, Shortcuts::default());
        let load = |text: &str| {
            fs::write(home.join(FILE), text).unwrap();
            let (config, problem) = Config::load(&home);
            (config.shortcuts.switch.to_string(), config.shortcuts.home.to_string(), problem.is_some())
        };
        assert_eq!(load(r#"{"switchKey": "ctrl+f9"}"#), ("Ctrl+F9".into(), "Shift+F12".into(), false));
        assert_eq!(load(r#"{"switchKey": "Esc", "homeKey": "F8"}"#), ("F12".into(), "F8".into(), true));
        assert_eq!(load(r#"{"homeKey": "F12"}"#), ("F12".into(), "Shift+F12".into(), true));
        fs::write(home.join(FILE), "{ broken").unwrap();
        let (config, problem) = Config::load(&home);
        assert_eq!((config.slash_commands.len(), problem.is_some()), (5, true));
        assert_eq!(fs::read_to_string(home.join(FILE)).unwrap(), "{ broken");
        fs::remove_dir_all(home).unwrap();
    }
}
