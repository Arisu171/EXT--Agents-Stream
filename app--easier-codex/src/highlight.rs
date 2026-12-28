use ratatui::style::Color;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;
use syntect::highlighting::{HighlightIterator, HighlightState, Highlighter, Theme};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use two_face::theme::EmbeddedThemeName;

const MAX_LINE_BYTES: usize = 2000;
const LINES_ABOVE: usize = 60;
const MAX_LINES_ABOVE: usize = 200;

struct Assets {
    syntaxes: SyntaxSet,
    theme: Theme,
}

fn assets() -> &'static Assets {
    static ASSETS: OnceLock<Assets> = OnceLock::new();
    ASSETS.get_or_init(|| Assets {
        syntaxes: two_face::syntax::extra_newlines(),
        theme: two_face::theme::extra().get(EmbeddedThemeName::TwoDark).clone(),
    })
}

/// Summary: Colours of one line: each piece ends at a byte offset.
pub type Colors = Vec<(usize, Color)>;

type State = (ParseState, HighlightState);

/// Summary: Colours the part of a file that is shown.
/// Notice: Colouring starts a little above the visible lines, because a whole large file takes seconds. A comment
/// or string that began much earlier can therefore get the wrong colour.
/// `states[n]` is the parser state before line `base + n`, so an edit only recolours the lines from there on.
pub struct Highlight {
    initial: Option<State>,
    base: usize,
    states: Vec<State>,
    lines: Vec<Colors>,
}

impl Highlight {
    /// Output: No colours at all when the file type is unknown.
    pub fn new(path: &Path, first_line: &str) -> Self {
        let initial = syntax_of(path, first_line).map(|syntax| {
            let highlighter = Highlighter::new(&assets().theme);
            (ParseState::new(syntax), HighlightState::new(&highlighter, ScopeStack::new()))
        });
        Self { states: initial.iter().cloned().collect(), initial, base: 0, lines: Vec::new() }
    }

    pub fn forget_from(&mut self, line: usize) {
        let kept = line.saturating_sub(self.base);
        self.lines.truncate(kept);
        self.states.truncate(kept + 1);
    }

    /// Summary: Colours the visible lines, from `first` up to but not including `until`.
    /// Output: false when the deadline came first; call again to go on.
    pub fn prepare(&mut self, text: &[String], first: usize, until: usize, deadline: Instant) -> bool {
        let Some(initial) = &self.initial else { return true };
        if first < self.base || first > self.base + self.lines.len() + MAX_LINES_ABOVE {
            self.base = first.saturating_sub(LINES_ABOVE);
            self.states = vec![initial.clone()];
            self.lines.clear();
        }
        while self.base + self.lines.len() < until.min(text.len()) {
            if Instant::now() > deadline {
                return false;
            }
            let mut state = self.states[self.lines.len()].clone();
            self.lines.push(color_line(&mut state, &text[self.base + self.lines.len()]));
            self.states.push(state);
        }
        true
    }

    pub fn line(&self, line: usize) -> &[(usize, Color)] {
        line.checked_sub(self.base).and_then(|index| self.lines.get(index)).map_or(&[], Vec::as_slice)
    }

    /// Summary: Colours lines that are no longer in the file, as if they stood before `line`.
    pub fn removed(&self, texts: &[String], line: usize) -> Vec<Colors> {
        let state = line.checked_sub(self.base).and_then(|index| self.states.get(index));
        let Some(mut state) = state.cloned() else { return vec![Vec::new(); texts.len()] };
        texts.iter().map(|text| color_line(&mut state, text)).collect()
    }
}

fn color_line((parser, colors): &mut State, text: &str) -> Colors {
    if text.len() > MAX_LINE_BYTES {
        return Vec::new();
    }
    let line = format!("{text}\n");
    let Ok(operations) = parser.parse_line(&line, &assets().syntaxes) else { return Vec::new() };
    let highlighter = Highlighter::new(&assets().theme);
    let mut end = 0;
    HighlightIterator::new(colors, &operations, &line, &highlighter)
        .map(|(style, piece)| {
            end += piece.len();
            (end, Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b))
        })
        .collect()
}

fn syntax_of(path: &Path, first_line: &str) -> Option<&'static SyntaxReference> {
    let syntaxes = &assets().syntaxes;
    let extension = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    syntaxes
        .find_syntax_by_extension(&crate::review::name(path))
        .or_else(|| syntaxes.find_syntax_by_extension(&extension))
        .or_else(|| syntaxes.find_syntax_by_first_line(first_line))
        .filter(|syntax| syntax.name != "Plain Text")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn colours_common_files_and_recolours_after_edits() {
        for (file, line) in [("a.ts", "const x = 1;"), ("a.rs", "let x = 1;"), ("Dockerfile", "FROM x"), ("a.json", "{\"a\": 1}")] {
            let text = vec![line.to_owned(); 3];
            let mut colors = Highlight::new(Path::new(file), line);
            assert!(colors.prepare(&text, 0, 3, Instant::now() + Duration::from_secs(20)), "{file}");
            assert!(colors.line(2).iter().any(|(_, color)| *color != colors.line(2)[0].1), "{file}");
            assert_eq!(colors.removed(&text[..1], 1).len(), 1);
            colors.forget_from(1);
            assert!(colors.line(1).is_empty() && !colors.line(0).is_empty());
        }
        assert!(Highlight::new(Path::new("a.unknown"), "x").states.is_empty());
    }

    #[test]
    fn colours_far_lines_without_the_ones_before() {
        let text = vec!["const x = 1;".to_owned(); 4000];
        let mut colors = Highlight::new(Path::new("a.ts"), "");
        let deadline = Instant::now() + Duration::from_secs(20);
        assert!(colors.prepare(&text, 3900, 3930, deadline));
        assert!(colors.lines.len() < 100 && !colors.line(3929).is_empty() && colors.line(0).is_empty());
        assert!(colors.prepare(&text, 0, 30, deadline));
        assert!(!colors.line(0).is_empty() && colors.line(3929).is_empty());
    }
}
