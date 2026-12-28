use crate::buffer::fold;
use crate::profiles::{Catalog, Profile, Template, single_spaced};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Terminal,
    NewTemplate,
    Template,
}

impl Kind {
    /// Summary: The title of the group this entry is listed in.
    pub fn group(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Terminal => "terminal",
            Self::NewTemplate | Self::Template => "template",
        }
    }
}

/// Every command that can follow a slash, with its description.
const COMMANDS: [(&str, &str); 5] = [
    ("new", "open the default terminal in the folder"),
    ("open", "open a terminal or a template in the folder"),
    ("edit", "change the launch templates"),
    ("diff", "review the pending files of the folder"),
    ("exit", "leave Easier Codex"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Open,
    Edit,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Edit => "edit",
        }
    }
}

/// Summary: One selectable row below the prompt.
/// Notice: `matched` counts the leading characters to highlight, in the alias when `in_alias` is set.
/// `id` is set for templates only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub alias: Option<String>,
    pub detail: String,
    pub matched: usize,
    pub in_alias: bool,
    pub is_draft: bool,
}

impl Suggestion {
    fn new(kind: Kind, name: &str) -> Self {
        Self {
            kind,
            id: String::new(),
            name: name.to_owned(),
            alias: None,
            detail: String::new(),
            matched: 0,
            in_alias: false,
            is_draft: false,
        }
    }

    /// Summary: The complete command that acts on this entry, in the style of the input that listed it.
    pub fn command(&self, input: &str) -> String {
        match self.kind {
            Kind::Command => format!("/{}", self.name),
            Kind::Terminal => format!("{} {}", list_command(input), self.name),
            Kind::NewTemplate | Kind::Template => format!("{} -t {}", list_command(input), self.name),
        }
    }

    /// Summary: Tells whether the entry leads to another list.
    pub fn has_list(&self) -> bool {
        self.kind == Kind::Command && verb(&self.name).is_some()
    }
}

/// Summary: What a complete command asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Open(&'a Profile, Option<&'a Template>),
    Edit(&'a Template),
}

enum Query {
    All,
    Terminals(String),
    Templates(String),
}

/// Summary: Splits off the slash that marks the input as a command of `easier`.
/// Output: Whether there was one, and the rest with single spaces.
pub fn split_slash(input: &str) -> (bool, String) {
    let input = input.trim_start();
    let rest = input.strip_prefix('/');
    (rest.is_some(), single_spaced(rest.unwrap_or(input)))
}

/// Summary: The command word of the input's list, with its slash if it has one.
pub fn list_command(input: &str) -> String {
    let slash = if split_slash(input).0 { "/" } else { "" };
    format!("{slash}{}", verb(input).unwrap_or(Verb::Open).word())
}

/// Summary: Lists the commands that match the word after a slash, in the given order.
/// Output: `None` when the input has no slash, or when its command has a list of its own.
pub fn slash_commands(input: &str, order: &[String]) -> Option<Vec<Suggestion>> {
    let (true, typed) = split_slash(input) else { return None };
    if verb(input).is_some() {
        return None;
    }
    let known = order.iter().filter_map(|name| COMMANDS.iter().find(|(known, _)| known == name));
    let listed = known.filter_map(|(name, detail)| {
        let matched = matched_prefix(name, &typed)?;
        Some(Suggestion { detail: (*detail).to_owned(), matched, ..Suggestion::new(Kind::Command, name) })
    });
    Some(listed.collect())
}

/// Summary: The command word at the start of the input, if it is one with a list.
pub fn verb(input: &str) -> Option<Verb> {
    let (_, input) = split_slash(input);
    let word = input.split_whitespace().next()?;
    [Verb::Open, Verb::Edit].into_iter().find(|verb| word.eq_ignore_ascii_case(verb.word()))
}

fn parse(input: &str) -> Option<(Verb, Query)> {
    let verb = verb(input)?;
    let (_, input) = split_slash(input);
    let rest = input.split_once(' ').map_or("", |(_, rest)| rest);
    let (flag, name) = rest.split_once(' ').unwrap_or((rest, ""));
    let query = match flag {
        "" if verb == Verb::Open => Query::All,
        "-" | "-t" | "-T" => Query::Templates(name.to_owned()),
        _ if verb == Verb::Edit => Query::Templates(rest.to_owned()),
        _ => Query::Terminals(rest.to_owned()),
    };
    Some((verb, query))
}

fn matched_prefix(name: &str, typed: &str) -> Option<usize> {
    let mut name = name.chars().map(fold);
    typed.chars().map(fold).all(|c| name.next() == Some(c)).then(|| typed.chars().count())
}

/// Summary: Lists what can complete the input: terminals, the entry that adds a template, and templates.
/// Input: `always` is the id of a template to list even when its name does not match.
/// Output: `None` when the input is not a `open` or `edit` command.
pub fn suggestions(input: &str, catalog: &Catalog, always: Option<&str>) -> Option<Vec<Suggestion>> {
    let (_, query) = parse(input)?;
    let (terminals, templates) = match &query {
        Query::All => (Some(""), Some("")),
        Query::Terminals(typed) => (Some(typed.as_str()), None),
        Query::Templates(typed) => (None, Some(typed.as_str())),
    };
    let mut out = Vec::new();
    for (index, profile) in terminals.iter().flat_map(|_| catalog.profiles.iter().enumerate()) {
        let typed = terminals.unwrap_or_default();
        let alias = profile.alias();
        let by_name = matched_prefix(&profile.name, typed);
        let by_alias = alias.as_deref().and_then(|alias| matched_prefix(alias, typed));
        if let Some(matched) = by_name.or(by_alias) {
            let detail = if index == catalog.default_profile { "default".to_owned() } else { String::new() };
            let is_alias = by_name.is_none();
            out.push(Suggestion { alias, detail, matched, in_alias: is_alias, ..Suggestion::new(Kind::Terminal, &profile.name) });
        }
    }
    if templates.is_some() {
        out.push(Suggestion::new(Kind::NewTemplate, "new template"));
    }
    for template in templates.iter().flat_map(|_| &catalog.templates) {
        let matched = matched_prefix(&template.name, templates.unwrap_or_default());
        if let Some(matched) = matched.or((always == Some(template.id.as_str())).then_some(0)) {
            let terminal = catalog.profile_of(template).map_or("", |p| p.name.as_str());
            out.push(Suggestion {
                id: template.id.clone(),
                detail: format!("{terminal}: {}", template.commands.join("; ")),
                matched,
                is_draft: template.is_draft,
                ..Suggestion::new(Kind::Template, &template.name)
            });
        }
    }
    Some(out)
}

/// Summary: Finds what a complete `open` or `edit` command names. `open` alone and `new` name the default terminal.
pub fn resolve<'a>(input: &str, catalog: &'a Catalog) -> Option<Request<'a>> {
    let same = |a: &str, b: &str| matched_prefix(a, b) == Some(a.chars().count());
    if split_slash(input).1.eq_ignore_ascii_case("new") {
        return Some(Request::Open(catalog.default_profile()?, None));
    }
    match parse(input)? {
        (_, Query::All) => Some(Request::Open(catalog.default_profile()?, None)),
        (_, Query::Terminals(name)) => {
            let profiles = &catalog.profiles;
            let found = profiles.iter().find(|p| p.name == name);
            let found = found.or_else(|| profiles.iter().find(|p| same(&p.name, &name)));
            let found = found.or_else(|| profiles.iter().find(|p| p.alias().is_some_and(|a| same(&a, &name))));
            Some(Request::Open(found?, None))
        }
        (verb, Query::Templates(name)) => {
            let templates = &catalog.templates;
            let found = templates.iter().find(|t| t.name == name);
            let template = found.or_else(|| templates.iter().find(|t| same(&t.name, &name)))?;
            match verb {
                Verb::Open => Some(Request::Open(catalog.profile_of(template)?, Some(template))),
                Verb::Edit => Some(Request::Edit(template)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let profile = |name: &str, program: &str| Profile {
            name: name.into(),
            program: program.into(),
            args: Vec::new(),
            env: Default::default(),
        };
        let template = |name: &str, profile: &str| Template {
            id: name.to_uppercase(),
            name: name.into(),
            profile_id: profile.into(),
            commands: vec!["run".into()],
            is_draft: false,
        };
        Catalog {
            profiles: vec![
                profile("PowerShell", "powershell.exe"),
                profile("Command Prompt", "cmd.exe"),
                profile("Ubuntu", "wsl.exe"),
            ],
            templates: vec![template("claude1", "PowerShell"), template("Codex", "gone")],
            default_profile: 1,
        }
    }

    fn names(input: &str) -> Vec<String> {
        suggestions(input, &catalog(), None).unwrap_or_default().into_iter().map(|s| s.name).collect()
    }

    #[test]
    fn filters_by_group_and_prefix() {
        assert_eq!(names("ope"), [""; 0]);
        assert_eq!(names("open"), ["PowerShell", "Command Prompt", "Ubuntu", "new template", "claude1", "Codex"]);
        assert_eq!(names("open -t"), ["new template", "claude1", "Codex"]);
        assert_eq!(names("  open   -t   CL"), ["new template", "claude1"]);
        assert_eq!(names("open c"), ["Command Prompt"]);
        assert_eq!(names("open laude"), [""; 0]);
        let by_alias = &suggestions("open cm", &catalog(), None).unwrap()[0];
        assert_eq!((by_alias.name.as_str(), by_alias.matched, by_alias.in_alias), ("Command Prompt", 2, true));
    }

    #[test]
    fn edit_lists_templates_only() {
        for input in ["edit", "edit -t", " EDIT  -t "] {
            assert_eq!(names(input), ["new template", "claude1", "Codex"], "{input}");
        }
        assert_eq!(names("edit co"), ["new template", "Codex"]);
        assert_eq!(names("edit -t cl"), ["new template", "claude1"]);
        assert_eq!(names("editor"), [""; 0]);
        let kept = suggestions("edit -t cl", &catalog(), Some("CODEX")).unwrap();
        assert_eq!((kept.len(), kept[2].name.as_str(), kept[2].matched), (3, "Codex", 0));
    }

    #[test]
    fn slash_lists_commands_in_the_given_order() {
        let order = ["exit", "nonsense", "open", "edit", "new"].map(str::to_owned);
        let names = |input: &str| {
            slash_commands(input, &order).map(|list| list.iter().map(|s| s.command(input)).collect::<Vec<_>>())
        };
        assert_eq!(names(" /").unwrap(), ["/exit", "/open", "/edit", "/new"]);
        assert_eq!(names("/E").unwrap(), ["/exit", "/edit"]);
        assert_eq!(names("/new x").unwrap(), [""; 0]);
        assert_eq!((names("/open"), names("/edit c"), names("exit")), (None, None, None));
        let listed = suggestions("/open -t cl", &catalog(), None).unwrap();
        assert_eq!(listed[1].command("/open -t cl"), "/open -t claude1");
    }

    #[test]
    fn resolves_only_complete_commands() {
        let catalog = catalog();
        let name = |input: &str| match resolve(input, &catalog)? {
            Request::Open(profile, template) => Some((profile.name.clone(), template.map(|t| t.name.clone()))),
            Request::Edit(template) => Some(("edit".into(), Some(template.name.clone()))),
        };
        assert_eq!(name("/open cmd"), name("open cmd"));
        for input in ["new", "/new", " New ", "/open"] {
            assert_eq!(name(input), Some(("Command Prompt".into(), None)), "{input}");
        }
        assert_eq!((name("new cmd"), name("/new cmd"), name("/"), name("/foo")), (None, None, None, None));
        assert_eq!(name("open cmd"), Some(("Command Prompt".into(), None)));
        assert_eq!(name(" open  command   prompt "), Some(("Command Prompt".into(), None)));
        assert_eq!(name("open -t claude1"), Some(("PowerShell".into(), Some("claude1".into()))));
        assert_eq!(name("open -t codex"), Some(("Command Prompt".into(), Some("Codex".into()))));
        assert_eq!(name("edit codex"), Some(("edit".into(), Some("Codex".into()))));
        assert_eq!(name("edit -t claude1"), Some(("edit".into(), Some("claude1".into()))));
        assert_eq!(name(" OPEN "), Some(("Command Prompt".into(), None)));
        for input in ["open -t", "open comm", "open claude1", "opencmd", "cmd", "edit", "edit -t", "edit cod", "edit cmd"] {
            assert_eq!(name(input), None, "{input}");
        }
        for s in suggestions("open", &catalog, None).unwrap().iter().filter(|s| s.kind != Kind::NewTemplate) {
            assert!(resolve(&s.command("open"), &catalog).is_some());
        }
    }

    #[test]
    fn drafts_replace_their_template_and_need_a_name() {
        let mut catalog = catalog();
        let edited = Template { name: String::new(), commands: vec!["other".into()], ..catalog.templates[0].clone() };
        catalog.keep(catalog.templates[1].clone());
        assert!(!catalog.templates[1].is_draft);
        catalog.keep(edited);
        assert_eq!((catalog.templates[0].name.as_str(), catalog.templates[0].is_draft), ("claude1", true));
        catalog.keep(Template::blank("Ubuntu".into()));
        assert_eq!(catalog.templates.len(), 2);
        catalog.keep(Template { name: "mine".into(), ..Template::blank("Ubuntu".into()) });
        assert!(matches!(resolve("open -t mine", &catalog), Some(Request::Open(p, _)) if p.name == "Ubuntu"));
    }
}
