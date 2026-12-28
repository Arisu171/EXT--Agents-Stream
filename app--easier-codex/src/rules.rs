use crate::settings::CheckSettings;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const BYTES_PER_LINE_HEADROOM: u64 = 200;
const BINARY_PROBE_BYTES: usize = 8192;

const EXCLUDED_SEGMENTS: &[&str] = &[
    "node_modules", ".git", ".next", ".nuxt", "out", "dist", "build", ".vscode", ".idea", ".claude", "bin",
    "obj", "TestResults", "artifacts", ".vs", "target", ".gradle", ".settings", ".classpath", ".project",
    "venv", ".venv", "env", ".env", "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache",
    "site-packages", "dist-info", "egg-info",
];

const TEXT_EXTENSIONS: &[&str] = &[
    ".agent.md", ".astro", ".ascx", ".asp", ".aspx", ".atom", ".axaml", ".axml", ".bash", ".bash_aliases",
    ".bash_login", ".bash_logout", ".bash_profile", ".bashrc", ".bat", ".bbx", ".bib", ".bpmn", ".brs",
    ".c", ".c++", ".c++m", ".cake", ".cbx", ".cc", ".ccm", ".cfg", ".cginc", ".chatmode.md", ".cjs", ".clj",
    ".cljc", ".cljs", ".cljx", ".clojure", ".cmake", ".cmd", ".code-profile", ".code-search",
    ".code-snippets", ".code-workspace", ".coffee", ".conf", ".containerfile", ".copilotmd", ".cpp",
    ".cppm", ".cs", ".csh", ".cshrc", ".cshtml", ".cson", ".css", ".css.map", ".csx", ".cts", ".cu", ".cuh",
    ".cxx", ".cxxm", ".dart", ".diff", ".directory", ".dita", ".ditamap", ".dsql", ".dtd", ".dtml",
    ".ebuild", ".eclass", ".edn", ".ejs", ".ent", ".erb", ".es6", ".eslintrc", ".eslintrc.json", ".eyaml",
    ".eyml", ".fish", ".fs", ".fsi", ".fsproj", ".fsscript", ".fsx", ".fxml", ".fx", ".fxh", ".geojson",
    ".git-blame-ignore-revs", ".gitattributes", ".gitconfig", ".gitignore", ".gitignore_global",
    ".gitmodules", ".go", ".gradle", ".gradle.kts", ".groovy", ".gvy", ".gyp", ".gypi", ".h", ".h++",
    ".h.in", ".handlebars", ".har", ".hbs", ".hh", ".hintrc", ".hjs", ".hlsl", ".hlsli", ".hpp", ".hpp.in",
    ".htm", ".html", ".hxx", ".i", ".iced", ".iml", ".ini", ".ino", ".inl", ".instructions.md", ".ipy",
    ".ipp", ".ipynb", ".isml", ".ixx", ".j2", ".jade", ".java", ".jav", ".jl", ".jmd", ".jenkinsfile",
    ".jinja2", ".jmx", ".js", ".js.map", ".jsfmtrc", ".jshintrc", ".jshtm", ".jslintrc", ".json", ".jsonc",
    ".jsonl", ".jsonld", ".jsp", ".jsx", ".ksh", ".launch", ".less", ".litcoffee", ".log", ".ltx", ".lua",
    ".m", ".mak", ".markdown", ".markdn", ".md", ".mdoc", ".mdown", ".mdtext", ".mdtxt", ".mk", ".mkd",
    ".mkdn", ".mjs", ".mm", ".mod", ".mts", ".mxml", ".ndjson", ".nf", ".nqp", ".npmignore", ".npmrc",
    ".nuspec", ".opml", ".owl", ".p6", ".pac", ".patch", ".php", ".php4", ".php5", ".phtml", ".pl", ".pl6",
    ".pm", ".pm6", ".pod", ".podspec", ".profile", ".proj", ".prompt.md", ".properties", ".props", ".ps1",
    ".psd1", ".psgi", ".psh", ".psm1", ".psrc", ".pssc", ".pt", ".pubxml", ".pubxml.user",
    ".publishsettings", ".pug", ".py", ".pyi", ".pyt", ".pyw", ".r", ".rake", ".raku", ".rakudoc",
    ".rakumod", ".rakutest", ".razor", ".rb", ".rbi", ".rbx", ".rbxlx", ".rbxmx", ".rdf", ".rej", ".repo",
    ".rhtml", ".rjs", ".rng", ".ron", ".ronn", ".rprofile", ".rpy", ".rs", ".rst", ".rt", ".ru", ".sass",
    ".scss", ".shader", ".sh", ".shproj", ".shtml", ".slnx", ".sql", ".storyboard", ".sty", ".svg",
    ".svelte", ".swift", ".swcrc", ".t", ".targets", ".tcshrc", ".tex", ".tld", ".tmx", ".toml", ".tpp",
    ".ts", ".ts.map", ".tsbuildinfo", ".tsx", ".txx", ".txt", ".vba", ".vb", ".vbs", ".vbproj",
    ".vbproj.user", ".vcxproj", ".vcxproj.filters", ".volt", ".vue", ".wat", ".webmanifest", ".winget",
    ".workbook", ".wsdl", ".wxi", ".wxl", ".wxs", ".xaml", ".xbl", ".xht", ".xhtml", ".xib", ".xlf",
    ".xliff", ".xml", ".xoml", ".xpdl", ".xprofile", ".xsession", ".xsessionrc", ".xsl", ".xslt", ".xsd",
    ".xul", ".yaml", ".yaml-tmlanguage", ".yaml-tmpreferences", ".yaml-tmtheme", ".yash_profile", ".yashrc",
    ".yml", ".zlogin", ".zlogout", ".zprofile", ".zsh", ".zsh-theme", ".zshenv", ".zshrc",
];

const TEXT_FILENAMES: &[&str] = &[
    ".babelrc", ".condarc", ".containerignore", ".devcontainer-internal.json", ".dockerignore",
    ".editorconfig", ".env", ".envrc", ".flake8", ".flaskenv", ".git-blame-ignore-revs", ".gitattributes",
    ".gitconfig", ".gitignore", ".gitignore_global", ".gitmodules", ".hushlogin", ".jscsrc", ".jshintrc",
    ".npmignore", ".npmrc", ".pep8", ".pylintrc", ".pypirc", ".vuerc", "apkbuild", "cmakecache.txt",
    "cmakelists.txt", "containerfile", "constraints.txt", "devcontainer-feature.json", "dockerfile",
    "gnumakefile", "jenkinsfile", "makefile", "ocamlmakefile", "pipfile", "pipfile.lock", "pkgbuild",
    "poetry.lock", "requirements.in", "requirements.txt", "uv.lock", "user-dirs.dirs",
];

/// Summary: Decides which files are watched, with the same rules and settings as the extension.
/// Notice: The three lists above mirror `fileTypeRules.ts` and `pathExclusions.ts`; a test compares them.
pub struct Rules {
    root: PathBuf,
    settings: CheckSettings,
    included: Option<Gitignore>,
    excluded: Option<Gitignore>,
    folders: HashMap<PathBuf, Folder>,
    /// Folders below the root that hold a git repository, as far as `files_below` has seen them.
    pub repos: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct Folder {
    is_repo: bool,
    has_solution: bool,
    ignore: Option<Gitignore>,
}

pub enum Text {
    Content(String),
    TooLarge,
    Binary,
}

fn matcher<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<Gitignore> {
    let mut builder = GitignoreBuilder::new("");
    let _ = builder.case_insensitive(!cfg!(target_os = "linux"));
    let mut is_empty = true;
    for line in lines {
        is_empty = false;
        let _ = builder.add_line(None, line);
    }
    if is_empty { None } else { builder.build().ok() }
}

impl Rules {
    pub fn new(root: PathBuf, settings: CheckSettings) -> Self {
        Self {
            included: matcher(settings.included_paths.iter().map(String::as_str)),
            excluded: matcher(settings.excluded_paths.iter().map(String::as_str)),
            folders: HashMap::new(),
            repos: BTreeSet::new(),
            root,
            settings,
        }
    }

    /// Summary: Drops cached `.gitignore` files after one of them changed.
    pub fn forget_ignore_files(&mut self) {
        self.folders.clear();
    }

    /// Summary: Tells whether a path below the root is left out of the review.
    /// Notice: As in git, nothing inside an ignored folder can be included again.
    pub fn is_excluded(&mut self, path: &Path, is_dir: bool) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else { return true };
        let relative = relative.to_owned();
        let mut folder = self.root.clone();
        for part in relative.components() {
            let part = part.as_os_str().to_string_lossy();
            if EXCLUDED_SEGMENTS.contains(&&*part) || (part == "packages" && self.folder(&folder).has_solution) {
                return true;
            }
            folder.push(&*part);
        }
        if self.excluded.as_ref().is_some_and(|m| m.matched_path_or_any_parents(&relative, is_dir).is_ignore()) {
            return true;
        }
        self.settings.respect_gitignore && self.is_git_ignored(path, is_dir)
    }

    fn is_git_ignored(&mut self, path: &Path, is_dir: bool) -> bool {
        let folders: Vec<PathBuf> = path.ancestors().skip(1).map(Path::to_owned).collect();
        let root = self.root.clone();
        let base = folders
            .iter()
            .position(|folder| self.folder(folder).is_repo)
            .or_else(|| folders.iter().position(|folder| *folder == root))
            .unwrap_or(0);
        let mut targets: Vec<(PathBuf, bool)> = folders[..base].iter().rev().map(|f| (f.clone(), true)).collect();
        targets.push((path.to_owned(), is_dir));
        targets.iter().any(|(target, target_is_dir)| {
            for folder in target.ancestors().skip(1) {
                if let (Some(ignore), Ok(relative)) = (&self.folder(folder).ignore, target.strip_prefix(folder)) {
                    let found = ignore.matched(relative, *target_is_dir);
                    if !found.is_none() {
                        return found.is_ignore();
                    }
                }
                if *folder == folders[base] {
                    break;
                }
            }
            false
        })
    }

    fn folder(&mut self, path: &Path) -> &Folder {
        self.folders.entry(path.to_owned()).or_insert_with(|| {
            let is_repo = path.join(".git").exists();
            let exclude = if is_repo { fs::read_to_string(path.join(".git/info/exclude")).ok() } else { None };
            let ignore = fs::read_to_string(path.join(".gitignore")).ok();
            let lines = exclude.iter().chain(&ignore).flat_map(|text| text.lines());
            let has_solution = path.join("packages").is_dir()
                && fs::read_dir(path).is_ok_and(|mut files| {
                    files.any(|f| f.is_ok_and(|f| f.file_name().to_string_lossy().to_lowercase().ends_with(".sln")))
                });
            Folder { is_repo, has_solution, ignore: matcher(lines) }
        })
    }

    pub fn is_text_file(&self, path: &Path) -> bool {
        if let (Some(included), Ok(relative)) = (&self.included, path.strip_prefix(&self.root)) {
            let found = included.matched_path_or_any_parents(relative, false);
            if !found.is_none() {
                return found.is_ignore();
            }
        }
        if !self.settings.built_in_file_types {
            return false;
        }
        let name = crate::review::name(path).to_lowercase();
        TEXT_FILENAMES.contains(&name.as_str())
            || matches_text_pattern(&name)
            || TEXT_EXTENSIONS.iter().any(|extension| name.ends_with(extension))
    }

    /// Summary: Reads a file for review.
    /// Notice: Text that is not valid UTF-8 counts as binary, because writing it back would damage it.
    pub fn read(&self, path: &Path) -> std::io::Result<Text> {
        let max = self.settings.max_file_lines;
        if max > 0 && fs::metadata(path)?.len() > max as u64 * BYTES_PER_LINE_HEADROOM {
            return Ok(Text::TooLarge);
        }
        let bytes = fs::read(path)?;
        if bytes[..bytes.len().min(BINARY_PROBE_BYTES)].contains(&0) {
            return Ok(Text::Binary);
        }
        let Ok(content) = String::from_utf8(bytes) else { return Ok(Text::Binary) };
        if max > 0 && content.lines().count() > max {
            return Ok(Text::TooLarge);
        }
        Ok(Text::Content(content))
    }

    /// Summary: Lists every watched file below a folder.
    /// Notice: Links are not followed, so a link to a parent folder cannot loop.
    pub fn files_below(&mut self, folder: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut pending = vec![folder.to_owned()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if entry.file_name() == ".git" {
                    self.repos.insert(folder.clone());
                }
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !self.is_excluded(&path, true) => pending.push(path),
                    Ok(kind) if kind.is_file() && self.is_text_file(&path) && !self.is_excluded(&path, false) => {
                        files.push(path);
                    }
                    _ => {}
                }
            }
        }
        files
    }
}

/// Notice: Mirrors `DEFAULT_TEXT_FILENAME_PATTERNS` of the extension.
fn matches_text_pattern(name: &str) -> bool {
    let requirement = |word: &str, endings: &[&str]| name.contains(word) && endings.iter().any(|e| name.ends_with(e));
    [".containerfile", ".dockerignore", ".dockerfile"].iter().any(|ending| name.ends_with(ending))
        || ["containerfile.", "dockerfile.", "jenkinsfile"].iter().any(|start| name.starts_with(start))
        || requirement("constraints", &[".txt"])
        || requirement("requirements", &[".txt", ".in"])
        || name.contains(".env.")
        || name.contains(".log.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(source: &str, list: &str) -> Vec<String> {
        let start = source.find(&format!("const {list} ")).unwrap();
        let body = &source[start..];
        let body = &body[..body.find("]);").unwrap()];
        body.split('\'').skip(1).step_by(2).map(str::to_owned).collect()
    }

    #[test]
    fn lists_match_the_extension() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ext--easier-codex/code-checkex/src/watcher");
        let types = fs::read_to_string(folder.join("fileTypeRules.ts")).unwrap();
        let paths = fs::read_to_string(folder.join("pathExclusions.ts")).unwrap();
        assert_eq!(quoted(&types, "DEFAULT_TEXT_EXTS"), TEXT_EXTENSIONS);
        assert_eq!(quoted(&types, "DEFAULT_TEXT_FILENAMES"), TEXT_FILENAMES);
        assert_eq!(quoted(&paths, "EXCLUDED_SEGMENTS"), EXCLUDED_SEGMENTS);
    }

    #[test]
    fn follows_git_and_user_rules() {
        let base = std::env::temp_dir().join(format!("easier-rules-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("repo/app");
        let files = [
            "a.rs", "skip.log", "keep.log", "node_modules/x.js", "gen/x.ts", "gen/keep.ts", "nested/skip.log",
            "docs/a.md", "docs/b.md", "image.png", "custom.xyz", ".github/w.yml", "parent.txt",
        ];
        for file in files {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), "x").unwrap();
        }
        fs::create_dir_all(base.join("repo/.git")).unwrap();
        fs::create_dir_all(root.join("nested/.git")).unwrap();
        fs::write(base.join("repo/.gitignore"), "parent.txt\n").unwrap();
        fs::write(root.join(".gitignore"), "*.log\n!keep.log\ngen/\n!gen/keep.ts\n").unwrap();
        let settings = CheckSettings {
            included_paths: vec!["*.xyz".into()],
            excluded_paths: vec!["docs/*".into(), "!docs/b.md".into()],
            ..CheckSettings::default()
        };
        let mut rules = Rules::new(root.clone(), settings);
        let mut found: Vec<String> = rules
            .files_below(&root)
            .iter()
            .map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        found.sort();
        let expected =
            [".github/w.yml", ".gitignore", "a.rs", "custom.xyz", "docs/b.md", "keep.log", "nested/skip.log"];
        assert_eq!(found, expected);
        for path in ["gen/keep.ts", "skip.log", "parent.txt", "node_modules/x.js"] {
            assert!(rules.is_excluded(&root.join(path), false), "{path}");
        }
        fs::remove_dir_all(base).unwrap();
    }
}
