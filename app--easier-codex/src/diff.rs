use similar::{Algorithm, DiffOp, capture_diff_slices};

/// Lines at least this similar are shown as one edited line, as in the extension's `hunkCalculator.ts`.
const LINE_PAIR_THRESHOLD: f64 = 0.35;

/// Summary: One reviewable change block.
/// Notice: Starts are 0-based. `orig_start` counts lines of the before-image, `mod_start` lines of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub orig_start: usize,
    pub mod_start: usize,
    pub removed: Vec<String>,
    pub added: Vec<String>,
}

pub fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n').collect()
}

pub fn to_lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// Summary: Tells whether most line breaks of a text are CRLF.
pub fn uses_crlf(text: &str) -> bool {
    let total = text.matches('\n').count();
    total > 0 && text.matches("\r\n").count() * 2 > total
}

pub fn from_lf(text: &str, crlf: bool) -> String {
    if crlf { text.replace('\n', "\r\n") } else { text.to_owned() }
}

/// Summary: Computes the change blocks between two LF texts, split the same way as in the extension.
pub fn change_blocks<S: AsRef<str>>(before: &[S], current: &[S]) -> Vec<Block> {
    let before: Vec<&str> = before.iter().map(AsRef::as_ref).collect();
    let current: Vec<&str> = current.iter().map(AsRef::as_ref).collect();
    let mut blocks = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &before, &current) {
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        let (old, new) = (op.old_range(), op.new_range());
        let mut last: Option<Block> = None;
        for (r, a) in aligned_pieces(&before[old.clone()], &current[new.clone()]) {
            let removed = before[old.start + r.start..old.start + r.end].iter().map(|s| s.to_string());
            let added = current[new.start + a.start..new.start + a.end].iter().map(|s| s.to_string());
            match &mut last {
                Some(block) if r.is_empty() || block.added.is_empty() => {
                    block.removed.extend(removed);
                    block.added.extend(added);
                }
                _ => {
                    blocks.extend(last.take());
                    last = Some(Block {
                        orig_start: old.start + r.start,
                        mod_start: new.start + a.start,
                        removed: removed.collect(),
                        added: added.collect(),
                    });
                }
            }
        }
        blocks.extend(last);
    }
    blocks
}

type Piece = (std::ops::Range<usize>, std::ops::Range<usize>);

/// Summary: Pairs up similar lines inside one replaced region.
/// Output: Consecutive (removed, added) index ranges that cover the whole region.
fn aligned_pieces(removed: &[&str], added: &[&str]) -> Vec<Piece> {
    if removed.is_empty() || added.is_empty() {
        return vec![(0..removed.len(), 0..added.len())];
    }
    if removed.len() == added.len() {
        return (0..removed.len()).map(|i| (i..i + 1, i..i + 1)).collect();
    }

    let similar_at = |i: usize, j: usize| match (removed.get(i), added.get(j)) {
        (Some(a), Some(b)) => line_similarity(a, b),
        _ => -1.0,
    };
    let mut out: Vec<Piece> = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut from_i, mut from_j) = (0, 0);
    while i < removed.len() && j < added.len() {
        if similar_at(i, j) >= LINE_PAIR_THRESHOLD {
            if from_i < i || from_j < j {
                out.push((from_i..i, from_j..j));
            }
            out.push((i..i + 1, j..j + 1));
            i += 1;
            j += 1;
            (from_i, from_j) = (i, j);
            continue;
        }
        let (skip_removed, skip_added) = (similar_at(i + 1, j), similar_at(i, j + 1));
        if skip_removed >= LINE_PAIR_THRESHOLD && skip_removed >= skip_added {
            i += 1;
        } else if skip_added >= LINE_PAIR_THRESHOLD {
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }
    if from_i < removed.len() || from_j < added.len() {
        out.push((from_i..removed.len(), from_j..added.len()));
    }
    out
}

fn line_similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let min = a.len().min(b.len());
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a.iter().rev().zip(b.iter().rev()).take(min - prefix).take_while(|(x, y)| x == y).count();
    (prefix + suffix) as f64 / a.len().max(b.len()) as f64
}

/// Summary: Replaces `count` lines at `start` with other lines.
pub fn splice(lines: &[&str], start: usize, count: usize, with: &[String]) -> String {
    let mut out: Vec<&str> = lines[..start].to_vec();
    out.extend(with.iter().map(String::as_str));
    out.extend(&lines[start + count..]);
    out.join("\n")
}

/// Summary: Reverses a content change while keeping edits made after it.
/// Input: `current` is the text now; `before` and `after` are the texts around the change being reversed.
/// Output: The restored text, or `None` when later edits touch the same or neighbouring lines.
pub fn reverse_change(current: &str, before: &str, after: &str) -> Option<String> {
    let (current_lf, before_lf, after_lf) = (to_lf(current), to_lf(before), to_lf(after));
    if current_lf == after_lf {
        return Some(before.to_owned());
    }
    if current_lf == before_lf {
        return Some(current.to_owned());
    }

    let after_lines = split_lines(&after_lf);
    let before_lines = split_lines(&before_lf);
    let current_lines = split_lines(&current_lf);
    let later: Vec<_> = capture_diff_slices(Algorithm::Myers, &after_lines, &current_lines)
        .into_iter()
        .filter(|op| !matches!(op, DiffOp::Equal { .. }))
        .collect();
    let mut out: Vec<&str> = current_lines.clone();
    for op in capture_diff_slices(Algorithm::Myers, &after_lines, &before_lines).iter().rev() {
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        let target = op.old_range();
        if later.iter().any(|l| l.old_range().end >= target.start && l.old_range().start <= target.end) {
            return None;
        }
        let shift: isize = later
            .iter()
            .filter(|l| l.old_range().end <= target.start)
            .map(|l| l.new_range().len() as isize - l.old_range().len() as isize)
            .sum();
        let start = (target.start as isize + shift) as usize;
        out.splice(start..start + target.len(), before_lines[op.new_range()].iter().copied());
    }
    Some(from_lf(&out.join("\n"), uses_crlf(current)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(before: &str, current: &str) -> Vec<Block> {
        change_blocks(&split_lines(before), &split_lines(current))
    }

    #[test]
    fn equal_sized_regions_split_per_line() {
        let found = blocks("a\nb\nc\n", "A\nB\nc\n");
        assert_eq!(found.len(), 2);
        assert_eq!((found[1].orig_start, found[1].mod_start), (1, 1));
    }

    #[test]
    fn unequal_regions_pair_similar_lines() {
        let found = blocks("let value = 1;\nend\n", "brand new\nlet value = 2;\nend\n");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].added, ["brand new"]);
        assert_eq!(found[1].removed, ["let value = 1;"]);
        assert_eq!((found[1].orig_start, found[1].mod_start), (0, 1));
    }

    #[test]
    fn accepting_or_rejecting_every_block_converges() {
        let before = "1\n2\n3\n4\n5\n6\nsame\nx\ny";
        let current = "1\nTWO\n2b\n3\n5\nsix\nsame\ny\nz\n";
        for accept in [true, false] {
            let (mut b, mut c) = (before.to_owned(), current.to_owned());
            let mut rounds = 0;
            while let Some(block) = blocks(&b, &c).first() {
                if accept {
                    b = splice(&split_lines(&b), block.orig_start, block.removed.len(), &block.added);
                } else {
                    c = splice(&split_lines(&c), block.mod_start, block.added.len(), &block.removed);
                }
                rounds += 1;
                assert!(rounds < 50);
            }
            assert_eq!(b, c);
            assert_eq!(b, if accept { current } else { before });
        }
    }

    #[test]
    fn reversing_keeps_later_edits_and_reports_conflicts() {
        let before = "1\nA\n3\n4\n5\n";
        let after = "1\n2\n3\n4\n5\n";
        assert_eq!(reverse_change(after, before, after).unwrap(), before);
        assert_eq!(reverse_change("0\n1\n2\n3\n4\n5\nend\n", before, after).unwrap(), "0\n1\nA\n3\n4\n5\nend\n");
        assert_eq!(reverse_change("1\nuser\n3\n4\n5\n", before, after), None);
        assert_eq!(reverse_change("1\r\n2\r\n3\r\n4\r\nX\r\n", before, after).unwrap(), "1\r\nA\r\n3\r\n4\r\nX\r\n");
    }
}
