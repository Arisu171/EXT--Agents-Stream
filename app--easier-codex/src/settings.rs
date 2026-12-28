use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;

/// Editors whose user folder may hold terminal profiles, templates, and review settings, best match first.
const EDITORS: [&str; 5] = ["Code", "Cursor", "Code - Insiders", "VSCodium", "Windsurf"];
const DEFAULT_MAX_FILE_LINES: usize = 5000;

/// Summary: The `code-checkex.*` settings that also apply in the terminal.
#[derive(Clone)]
pub struct CheckSettings {
    pub included_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub respect_gitignore: bool,
    pub built_in_file_types: bool,
    pub max_file_lines: usize,
}

impl Default for CheckSettings {
    fn default() -> Self {
        Self {
            included_paths: Vec::new(),
            excluded_paths: Vec::new(),
            respect_gitignore: true,
            built_in_file_types: true,
            max_file_lines: DEFAULT_MAX_FILE_LINES,
        }
    }
}

/// Summary: The folder in which editors keep their user folders, for example `%APPDATA%`.
pub fn editor_data_folder() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::home_dir().map(|home| home.join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".config" }))
    }
}

/// Summary: User folders of the installed editors, for example `%APPDATA%/Code/User`.
pub fn editor_user_folders() -> Vec<PathBuf> {
    let Some(base) = editor_data_folder() else { return Vec::new() };
    EDITORS.iter().map(|editor| base.join(editor).join("User")).filter(|folder| folder.is_dir()).collect()
}

/// Summary: Reads the first editor settings file that exists.
/// Output: An empty map when no editor is installed; the editor is never required.
pub fn editor_settings() -> Map<String, Value> {
    editor_user_folders()
        .iter()
        .find_map(|folder| fs::read_to_string(folder.join("settings.json")).ok())
        .and_then(|text| parse_jsonc(&text))
        .unwrap_or_default()
}

pub fn check_settings(settings: &Map<String, Value>) -> CheckSettings {
    let get = |key: &str| settings.get(&format!("code-checkex.{key}"));
    let list = |key: &str| -> Vec<String> {
        let items = get(key).and_then(Value::as_array).into_iter().flatten();
        items.filter_map(|v| Some(v.as_str()?.trim().to_owned())).filter(|s| !s.is_empty()).collect()
    };
    CheckSettings {
        included_paths: list("includedPaths"),
        excluded_paths: list("excludedPaths"),
        respect_gitignore: get("respectGitignore").and_then(Value::as_bool).unwrap_or(true),
        built_in_file_types: get("supportedFileDetectionMode").and_then(Value::as_str) != Some("customOnly"),
        max_file_lines: get("maxFileLines")
            .and_then(Value::as_f64)
            .map_or(DEFAULT_MAX_FILE_LINES, |lines| lines.max(0.0) as usize),
    }
}

/// Summary: Parses JSON that may contain comments and trailing commas.
pub fn parse_jsonc(text: &str) -> Option<Map<String, Value>> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_string => {
                out.push(c);
                out.extend(chars.next());
            }
            '"' => {
                in_string = !in_string;
                out.push(c);
            }
            '/' if !in_string && chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            '/' if !in_string && chars.peek() == Some(&'*') => {
                let mut previous = ' ';
                chars.next();
                for c in chars.by_ref() {
                    if previous == '*' && c == '/' {
                        break;
                    }
                    previous = c;
                }
            }
            '}' | ']' if !in_string => {
                let kept = out.trim_end().trim_end_matches(',').len();
                out.truncate(kept);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    serde_json::from_str(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_settings_with_comments() {
        let text = "\u{feff}{\n// note\n\"code-checkex.excludedPaths\": [\"a//b\", \"c\\\"/*d*/\",], /* x */\n\"code-checkex.maxFileLines\": 10,\n}";
        let settings = check_settings(&parse_jsonc(text).unwrap());
        assert_eq!(settings.excluded_paths, ["a//b", "c\"/*d*/"]);
        assert_eq!((settings.max_file_lines, settings.respect_gitignore), (10, true));
    }
}
