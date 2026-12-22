//! The differences between two texts, line by line, in the unified format.
//!
//! `inspect` asks the `diff` program on Linux. Windows has none, so this module
//! writes the same layout there, with one line of context. It finds the fewest
//! changes by Myers' method ("An O(ND) Difference Algorithm", 1986) after
//! leaving out what both texts begin and end with. Texts that differ in more
//! than `MOST` lines are shown as one block replaced by another, which bounds
//! the time and the memory. Pure computation, for a thread that may wait.

const CONTEXT: usize = 1;
/// Changed lines to look for. The memory grows with its square: 16 MB here.
const MOST: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Keep,
    Remove,
    Add,
}

/// The hunks that turn `old` into `new`, below a heading with both names.
/// Texts that are the same give the heading alone.
pub(super) fn unified(old: &str, new: &str, names: (&str, &str)) -> String {
    // A last line without its line break differs from one that has it.
    let old: Vec<_> = old.split_inclusive('\n').collect();
    let new: Vec<_> = new.split_inclusive('\n').collect();
    let edits = script(&old, &new);
    let mut out = format!("--- {}\n+++ {}\n", names.0, names.1);
    let (mut at, mut a, mut b) = (0, 0, 0);
    while let Some(next) = edits[at..].iter().position(|&e| e != Edit::Keep) {
        let before = next.min(CONTEXT);
        let skipped = next - before;
        (at, a, b) = (at + skipped, a + skipped, b + skipped);
        let hunk = &edits[at..at + length(&edits[at..])];
        let count = |edit| hunk.iter().filter(|&&e| e == edit).count();
        let kept = count(Edit::Keep);
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            range(a, kept + count(Edit::Remove)),
            range(b, kept + count(Edit::Add))
        ));
        for edit in hunk {
            let (sign, line) = match edit {
                Edit::Keep => (' ', old[a]),
                Edit::Remove => ('-', old[a]),
                Edit::Add => ('+', new[b]),
            };
            a += usize::from(*edit != Edit::Add);
            b += usize::from(*edit != Edit::Remove);
            out.push(sign);
            out.push_str(line.trim_end_matches(['\r', '\n']));
            out.push('\n');
        }
        at += hunk.len();
    }
    out
}
/// How many edits belong to the hunk that `edits` begins with: changes that lie
/// close together share one, and context follows the last.
fn length(edits: &[Edit]) -> usize {
    let mut end = 0;
    for (at, edit) in edits.iter().enumerate() {
        if *edit != Edit::Keep {
            end = at + 1;
        } else if end > 0 && at - end >= 2 * CONTEXT {
            break;
        }
    }
    (end + CONTEXT).min(edits.len())
}
/// Lines of a hunk as the format writes them. An empty range names the line before.
fn range(start: usize, count: usize) -> String {
    match count {
        0 => format!("{start},0"),
        1 => (start + 1).to_string(),
        _ => format!("{},{count}", start + 1),
    }
}

fn script(old: &[&str], new: &[&str]) -> Vec<Edit> {
    let same = |(a, b): &(&&str, &&str)| a == b;
    let head = old.iter().zip(new).take_while(same).count();
    let (a, b) = (&old[head..], &new[head..]);
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(same).count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    let mut edits = vec![Edit::Keep; head];
    edits.extend(fewest(a, b).unwrap_or_else(|| {
        let mut all = vec![Edit::Remove; a.len()];
        all.resize(a.len() + b.len(), Edit::Add);
        all
    }));
    edits.resize(edits.len() + tail, Edit::Keep);
    edits
}
/// Myers' greedy search. Diagonal `k` holds the points with `x - y = k`, and
/// `reached` how far along `x` each diagonal got with the changes so far.
fn fewest(a: &[&str], b: &[&str]) -> Option<Vec<Edit>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (n + m).min(MOST as isize);
    let mut reached = vec![0i32; 2 * most as usize + 3];
    let slot = |k: isize| (k + most + 1) as usize;
    let mut rounds = Vec::new();
    for d in 0..=most {
        rounds.push(reached[slot(-d - 1)..=slot(d + 1)].to_vec());
        for k in (-d..=d).step_by(2) {
            let down = k == -d || k != d && reached[slot(k - 1)] < reached[slot(k + 1)];
            let mut x = if down {
                reached[slot(k + 1)] as isize
            } else {
                reached[slot(k - 1)] as isize + 1
            };
            while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            reached[slot(k)] = x as i32;
            if x >= n && x - k >= m {
                return Some(back(&rounds, n, m));
            }
        }
    }
    None
}
/// Follow the rounds back from the end of both texts to their beginning.
fn back(rounds: &[Vec<i32>], n: isize, m: isize) -> Vec<Edit> {
    let (mut x, mut y) = (n, m);
    let mut edits = Vec::new();
    for (d, round) in rounds.iter().enumerate().skip(1).rev() {
        let d = d as isize;
        let reached = |k: isize| round[(k + d + 1) as usize] as isize;
        let k = x - y;
        let down = k == -d || k != d && reached(k - 1) < reached(k + 1);
        let from = if down { k + 1 } else { k - 1 };
        let (before_x, before_y) = (reached(from), reached(from) - from);
        let start = if down { before_x } else { before_x + 1 };
        edits.extend((start..x).map(|_| Edit::Keep));
        edits.push(if down { Edit::Add } else { Edit::Remove });
        (x, y) = (before_x, before_y);
    }
    edits.extend((0..x).map(|_| Edit::Keep));
    edits.reverse();
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_shown_with_one_line_around_them() {
        let old = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
        let new = "one\n2\nthree\nfour\nfive\nsix\nand\nseven\n";
        assert_eq!(
            unified(old, new, ("a", "b")),
            "--- a\n+++ b\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n@@ -6,2 +6,3 @@\n six\n+and\n seven\n"
        );
        assert_eq!(unified(old, old, ("a", "b")), "--- a\n+++ b\n");
        assert_eq!(
            unified("", "x\n", ("a", "b")),
            "--- a\n+++ b\n@@ -0,0 +1 @@\n+x\n"
        );
        assert_eq!(
            unified("x\r\ny", "x\r\n", ("a", "b")),
            "--- a\n+++ b\n@@ -1,2 +1 @@\n x\n-y\n"
        );
    }

    #[test]
    fn every_script_turns_the_old_text_into_the_new_one() {
        // A fixed sequence of numbers that looks random, for repeatable runs.
        let mut state = 7u32;
        let mut number = |below: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % below
        };
        for _ in 0..300 {
            let mut text = |lines: u32| -> Vec<&str> {
                (0..number(lines))
                    .map(|_| ["a\n", "b\n", "c\n", "d\n"][number(4) as usize])
                    .collect()
            };
            let (old, new) = (text(14), text(14));
            let (mut a, mut b, mut made) = (0, 0, vec![]);
            for edit in script(&old, &new) {
                match edit {
                    Edit::Keep => {
                        assert_eq!(old[a], new[b]);
                        made.push(old[a]);
                        (a, b) = (a + 1, b + 1);
                    }
                    Edit::Remove => a += 1,
                    Edit::Add => {
                        made.push(new[b]);
                        b += 1;
                    }
                }
            }
            assert_eq!((a, made), (old.len(), new));
        }
    }

    #[test]
    fn very_different_texts_become_one_block() {
        let lines = |sign: char| -> String { (0..3000).map(|n| format!("{sign}{n}\n")).collect() };
        let shown = unified(&lines('a'), &lines('b'), ("a", "b"));
        assert_eq!(shown.matches("@@ -").count(), 1);
        assert_eq!(shown.lines().count(), 3 + 6000);
    }
}
