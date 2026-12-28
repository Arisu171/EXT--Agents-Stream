use crate::settings::parse_jsonc;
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
}

impl Config {
    /// Summary: Reads `config.json` in the state folder and creates it with the defaults when it is missing.
    /// Output: The settings, and a message when the file cannot be used. A damaged file is never overwritten.
    pub fn load(home: &Path) -> (Self, Option<String>) {
        let file = home.join(FILE);
        let defaults = || Self { slash_commands: SLASH_COMMANDS.map(str::to_owned).to_vec() };
        let Ok(text) = fs::read_to_string(&file) else {
            let text = serde_json::to_string_pretty(&json!({ "slashCommands": SLASH_COMMANDS })).unwrap_or_default();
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
        (listed.map_or_else(defaults, |slash_commands| Self { slash_commands }), None)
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
        fs::write(home.join(FILE), "{ broken").unwrap();
        let (config, problem) = Config::load(&home);
        assert_eq!((config.slash_commands.len(), problem.is_some()), (5, true));
        assert_eq!(fs::read_to_string(home.join(FILE)).unwrap(), "{ broken");
        fs::remove_dir_all(home).unwrap();
    }
}
