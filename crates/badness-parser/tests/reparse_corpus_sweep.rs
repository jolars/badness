//! Check incremental parsing against full parsing on pinned LaTeX corpora.
//!
//! Run with `task reparse-corpora:check`. The sweep compares parse trees and
//! errors for successful splices, checks a minimum splice rate per workload
//! and corpus, and compares exact per-tier tallies with the recorded baseline.
//! The rate check catches guards that pass the correctness checks by refusing
//! most edits. Exact tallies also catch shifts between tiers.
//!
//! The shared generator makes failures reproducible in the smaller test
//! suite. Relative paths seed each file's edits so the tally stays stable
//! across checkouts.

#[path = "support/reparse_harness.rs"]
mod reparse_harness;

use std::fs;
use std::path::{Path, PathBuf};

use badness_parser::parser::{LatexFlavor, LexConfig};
use badness_parser::syntax::{SyntaxKind, SyntaxToken};
use badness_parser::unstable::Edit;
use rayon::prelude::*;
use rowan::{TextRange, TextSize};

use reparse_harness::{
    Base, Lcg, Tally, assert_splice_floor, char_boundary_at_or_below, next_char_boundary,
    random_edit,
};

/// The corpora `scripts/fetch_gate_corpora.sh` pins, in the order it lists them.
const CORPORA: &[&str] = &["latex3", "latex2e", "pgf", "latexindent"];

/// The drivers, in report order, each with the splice-rate floor it must hold **in
/// every corpus**.
///
/// Each floor sits at roughly half the lowest rate any corpus recorded. The
/// exact tallies catch smaller changes. The per-corpus checks also cover different
/// mixes of file kinds. For example, `.dtx` makes up much of latex3 and its
/// docstrip modes limit which edits can splice.
const DRIVERS: &[(&str, usize)] = &[
    ("word-typing", 20),
    ("word-deleting", 20),
    ("protected-typing", 5),
    ("math-word-typing", 20),
    ("math-shape-typing", 1),
    ("hazard-single", 9),
    ("hazard-chain", 1),
    ("prose-spacing", 7),
];

/// Per-file edit counts. Fixed rather than scaled by an environment knob: the
/// recorded tallies are exact numbers, so a knob that changed them would make the
/// ratchet unreadable.
const HAZARD_EDITS: usize = 16;
const HAZARD_CHAINS: usize = 5;
/// Typing/deleting sites per file, and keystrokes at each.
const TYPING_SITES: usize = 3;
const KEYSTROKES: usize = 5;

/// One (corpus, driver) cell of the report.
#[derive(Default, Clone, Copy)]
struct Cell {
    tally: Tally,
    /// Files that offered this driver at least one edit. A driver whose sites are
    /// found in the tree (typing, protected) skips files that have none, and a
    /// skipped file is not a refusal -- recording the two separately keeps the
    /// splice rate meaning what it says.
    files: usize,
}

impl Cell {
    fn merge(&mut self, other: &Cell) {
        self.tally.merge(&other.tally);
        self.files += other.files;
    }
}

/// One file's tallies, one per driver, in `DRIVERS` order.
type FileCells = Vec<Cell>;

#[test]
#[ignore = "sweeps the pinned gate corpora; run via `task reparse-corpora:check`"]
fn reparse_corpus_sweep() {
    let root = corpora_root();
    assert!(
        root.is_dir(),
        "gate corpora not found at {root:?} — fetch them first:\n  task gate-corpora:fetch",
    );

    let selected = selected_corpora();
    assert!(!selected.is_empty(), "no corpora selected");

    // Every cell is reported before any floor is asserted. A tripped floor must
    // not truncate the report: `check_reparse_baselines.sh` diffs the whole thing,
    // and a run that fails one floor is exactly the run whose other numbers say
    // whether a guard narrowed or a workload moved.
    let mut cells = Vec::new();
    for corpus in &selected {
        let dir = root.join(corpus);
        assert!(
            dir.is_dir(),
            "corpus {corpus:?} not found at {dir:?} — fetch it first:\n  task gate-corpora:fetch",
        );
        cells.push((corpus.clone(), sweep_corpus(corpus, &dir)));
    }

    for (corpus, cells) in &cells {
        for (cell, (driver, floor)) in cells.iter().zip(DRIVERS) {
            assert_splice_floor(&format!("{corpus}/{driver}"), &cell.tally, *floor);
        }
    }
}

fn sweep_corpus(corpus: &str, dir: &Path) -> FileCells {
    let files = collect_files(dir);
    assert!(!files.is_empty(), "no source files under {dir:?}");

    let bytes: usize = files.iter().map(|(_, _, text)| text.len()).sum();
    println!(
        "sweep\t{corpus}\tcorpus\tfiles={}\tbytes={bytes}",
        files.len()
    );

    let cells = files
        .par_iter()
        .map(|(rel, _, text)| sweep_file(rel, text))
        .reduce(
            || vec![Cell::default(); DRIVERS.len()],
            |mut acc, one| {
                for (slot, cell) in acc.iter_mut().zip(one.iter()) {
                    slot.merge(cell);
                }
                acc
            },
        );

    for (cell, (driver, _)) in cells.iter().zip(DRIVERS) {
        let t = &cell.tally;
        println!(
            "sweep\t{corpus}\t{driver}\tspliced={}/{}\ttoken={}\tverbatim={}\tmath={}\tregion={}\tfiles={}",
            t.spliced, t.attempted, t.token, t.verbatim, t.math, t.region, cell.files,
        );
    }
    cells
}

/// Run every driver over one file. Pure, so the sweep parallelizes across files.
fn sweep_file(rel: &str, text: &str) -> FileCells {
    let mut cells = vec![Cell::default(); DRIVERS.len()];
    let seed = path_seed(rel);
    let config = lex_config(rel);
    let base = Base::with_config(text.to_string(), config);

    typing_driver(
        &mut cells[0],
        rel,
        text,
        config,
        &word_sites(&base, seed),
        false,
    );
    typing_driver(
        &mut cells[1],
        rel,
        text,
        config,
        &word_sites(&base, seed ^ 0xA5),
        true,
    );
    typing_driver(
        &mut cells[2],
        rel,
        text,
        config,
        &protected_sites(&base, seed),
        false,
    );
    typing_driver(
        &mut cells[3],
        rel,
        text,
        config,
        &math_word_sites(&base, seed),
        false,
    );
    math_shape_driver(
        &mut cells[4],
        rel,
        text,
        config,
        &math_shape_sites(&base, seed),
    );
    hazard_driver(&mut cells[5], rel, text, &base, seed);
    chain_driver(&mut cells[6], rel, text, &base, seed);
    prose_spacing_driver(&mut cells[7], rel, &base, seed);

    cells
}

/// Insert a space into a word or delete the gap between two words. Pick from
/// prose leaves before applying the tier's boundary checks so declines count too.
fn prose_spacing_driver(cell: &mut Cell, rel: &str, base: &Base, seed: u64) {
    let mut splits = Vec::new();
    let mut joins = Vec::new();
    for token in leaves(base) {
        if !token
            .parent()
            .is_some_and(|node| node.kind() == SyntaxKind::PARAGRAPH)
        {
            continue;
        }
        match token.kind() {
            SyntaxKind::WORD
                if token.text().len() >= 3
                    && token.text().bytes().all(|byte| byte.is_ascii_alphabetic()) =>
            {
                let range = token.text_range();
                let half = TextSize::from(u32::from(range.len()) / 2);
                splits.push(TextRange::empty(range.start() + half));
            }
            SyntaxKind::WHITESPACE
                if token
                    .prev_sibling_or_token()
                    .is_some_and(|element| element.kind() == SyntaxKind::WORD)
                    && token
                        .next_sibling_or_token()
                        .is_some_and(|element| element.kind() == SyntaxKind::WORD) =>
            {
                joins.push(token.text_range());
            }
            _ => {}
        }
    }
    let sites = pick(splits, seed)
        .into_iter()
        .chain(pick(joins, seed ^ 0xA5));
    let attempted = cell.tally.attempted;
    for (i, range) in sites.enumerate() {
        let edit = Edit {
            range: usize::from(range.start())..usize::from(range.end()),
            insert: if range.is_empty() {
                " ".to_owned()
            } else {
                String::new()
            },
        };
        base.check(&edit, i as u64, rel, &mut cell.tally);
    }
    cell.files += usize::from(cell.tally.attempted > attempted);
}

/// Type after a one-atom math `WORD`, advancing the caret after every edit. Each
/// new character becomes the scripted base and therefore changes the partition,
/// which is the delimiter-bearing tier's representative workload.
fn math_shape_driver(cell: &mut Cell, rel: &str, text: &str, config: LexConfig, sites: &[usize]) {
    if sites.is_empty() {
        return;
    }
    cell.files += 1;
    for (n, &at) in sites.iter().enumerate() {
        let mut current = text.to_string();
        let mut caret = at;
        for (k, ch) in "typed".chars().take(KEYSTROKES).enumerate() {
            let edit = Edit {
                range: caret..caret,
                insert: ch.to_string(),
            };
            let base = Base::with_config(current.clone(), config);
            base.check(&edit, (n * KEYSTROKES + k) as u64, rel, &mut cell.tally);
            current = edit.apply(&current);
            caret += ch.len_utf8();
        }
    }
}

/// How the CLI would parse this file, by extension.
///
/// A restatement of the root crate's `FileKind::lex_config` -- which is the source
/// of truth and lives in a crate this one cannot depend on. It is three lines and
/// two facts (`.sty`/`.cls`/`*.code.tex` start under an implicit `\makeatletter`;
/// a `.dtx` runs the docstrip mode), and getting it wrong would be visible: the
/// leaf tiers refuse `.dtx` outright, so a sweep that read `.dtx` as a plain
/// document would record splice rates no caller can ever obtain.
fn lex_config(rel: &str) -> LexConfig {
    let lower = rel.to_ascii_lowercase();
    let package =
        lower.ends_with(".sty") || lower.ends_with(".cls") || lower.ends_with(".code.tex");
    let flavor = if package {
        LatexFlavor::Package
    } else {
        LatexFlavor::Document
    };
    LexConfig::from(flavor).with_dtx(lower.ends_with(".dtx"))
}

/// `KEYSTROKES` single-character edits at each site, each against the text its
/// predecessor produced -- a caret held still while the document moves under it.
fn typing_driver(
    cell: &mut Cell,
    rel: &str,
    text: &str,
    config: LexConfig,
    sites: &[usize],
    deleting: bool,
) {
    if sites.is_empty() {
        return;
    }
    cell.files += 1;
    for (n, &at) in sites.iter().enumerate() {
        let mut current = text.to_string();
        for (k, ch) in "typed".chars().take(KEYSTROKES).enumerate() {
            let edit = if deleting {
                Edit {
                    range: at..next_char_boundary(&current, at),
                    insert: String::new(),
                }
            } else {
                Edit {
                    range: at..at,
                    insert: ch.to_string(),
                }
            };
            // A deletion that found nothing left to delete is not an edit; it is
            // still an attempt, so the rate cannot be inflated by dropping it.
            if !edit.fits(&current) || (deleting && edit.range.is_empty()) {
                cell.tally.record(None);
                continue;
            }
            let base = Base::with_config(current.clone(), config);
            base.check(&edit, (n * KEYSTROKES + k) as u64, rel, &mut cell.tally);
            current = edit.apply(&current);
        }
    }
}

fn hazard_driver(cell: &mut Cell, rel: &str, text: &str, base: &Base, seed: u64) {
    cell.files += 1;
    let mut rng = Lcg::new(seed);
    for n in 0..HAZARD_EDITS {
        let edit = random_edit(&mut rng, text);
        base.check(&edit, n as u64, rel, &mut cell.tally);
    }
}

fn chain_driver(cell: &mut Cell, rel: &str, text: &str, base: &Base, seed: u64) {
    cell.files += 1;
    let mut rng = Lcg::new(seed ^ 0x5EED);
    for n in 0..HAZARD_CHAINS {
        let mut current = text.to_string();
        let mut chain = Vec::new();
        for _ in 0..(2 + rng.below(3)) {
            let edit = random_edit(&mut rng, &current);
            if !edit.fits(&current) {
                break;
            }
            current = edit.apply(&current);
            chain.push(edit);
        }
        if chain.is_empty() {
            cell.tally.record(None);
            continue;
        }
        base.check_chain(&chain, &current, n as u64, rel, &mut cell.tally);
    }
}

// --- site selection --------------------------------------------------------

/// Offsets inside real words: the interior of a `WORD` token long enough that
/// `KEYSTROKES` deletions still leave one behind.
///
/// Restricted to alphabetic ASCII on purpose. A `WORD` is catcode-12 text, so it
/// also carries `(1,1);` and `12.5pt`; typing into those is a different question
/// (and one `hazard-single` already asks at random offsets). What this driver is
/// for is the prose caret.
fn word_sites(base: &Base, seed: u64) -> Vec<usize> {
    let candidates = leaves(base)
        .filter(|token| {
            token.kind() == SyntaxKind::WORD
                && token.text().len() >= KEYSTROKES + 3
                && token.text().chars().all(|c| c.is_ascii_alphabetic())
        })
        .map(|token| usize::from(token.text_range().start()) + 1)
        .collect();
    pick(candidates, seed)
}

/// Interior sites in unscripted math `WORD` leaves. These exercise the cheap
/// coalesced-word proof without moving an existing virtual-atom boundary.
fn math_word_sites(base: &Base, seed: u64) -> Vec<usize> {
    let candidates = leaves(base)
        .filter(|token| {
            token.kind() == SyntaxKind::WORD
                && token.text().len() >= 3
                && token
                    .text()
                    .chars()
                    .all(|character| character.is_ascii_alphabetic())
                && is_in_delimited_math(token)
                && !is_one_atom_word(token)
        })
        .map(|token| usize::from(token.text_range().start()) + 1)
        .collect();
    pick(candidates, seed)
}

/// The end of a one-scalar scripted base or bare script argument. Typing there
/// changes math's partition and must reach the delimiter-bearing tier.
fn math_shape_sites(base: &Base, seed: u64) -> Vec<usize> {
    let candidates = leaves(base)
        .filter(|token| {
            token.kind() == SyntaxKind::WORD
                && token.text().chars().count() == 1
                && is_in_delimited_math(token)
                && is_scripted_base(token)
        })
        .map(|token| usize::from(token.text_range().end()))
        .collect();
    pick(candidates, seed)
}

fn is_in_delimited_math(token: &SyntaxToken) -> bool {
    token.parent_ancestors().any(|node| {
        matches!(
            node.kind(),
            SyntaxKind::INLINE_MATH | SyntaxKind::DISPLAY_MATH
        ) || (node.kind() == SyntaxKind::ENVIRONMENT
            && node
                .children()
                .any(|child| child.kind() == SyntaxKind::MATH))
    })
}

fn is_one_atom_word(token: &SyntaxToken) -> bool {
    token.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            SyntaxKind::SCRIPTED | SyntaxKind::SUBSCRIPT | SyntaxKind::SUPERSCRIPT
        )
    })
}

fn is_scripted_base(token: &SyntaxToken) -> bool {
    token
        .parent()
        .is_some_and(|parent| parent.kind() == SyntaxKind::SCRIPTED)
}

/// Offsets inside a raw capture: a `VERBATIM_BODY` or an attached/self-delimited
/// `VERB`.
///
/// The site is just inside the leaf's end rather than at its middle, because a
/// `VERB` token carries its own opening delimiter (`\verb|`) and its middle can
/// land inside that; its end never can.
fn protected_sites(base: &Base, seed: u64) -> Vec<usize> {
    let candidates = leaves(base)
        .filter(|token| {
            matches!(token.kind(), SyntaxKind::VERBATIM_BODY | SyntaxKind::VERB)
                && token.text().len() >= 3
        })
        .filter_map(|token| {
            let text = token.text();
            let at = char_boundary_at_or_below(text, text.len() - 1);
            (at > 0).then(|| usize::from(token.text_range().start()) + at)
        })
        .collect();
    pick(candidates, seed)
}

/// Take up to [`TYPING_SITES`] candidates, spread across the file rather than
/// clustered: a corpus file's first three words are its `\documentclass` line in
/// every file, which would measure one construct 6205 times.
fn pick<T: Copy>(candidates: Vec<T>, seed: u64) -> Vec<T> {
    if candidates.len() <= TYPING_SITES {
        return candidates;
    }
    let mut rng = Lcg::new(seed);
    let stride = candidates.len() / TYPING_SITES;
    (0..TYPING_SITES)
        .map(|i| candidates[i * stride + rng.below(stride)])
        .collect()
}

fn leaves(base: &Base) -> impl Iterator<Item = SyntaxToken> {
    base.syntax()
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
}

// --- corpus discovery ------------------------------------------------------

fn corpora_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("corpora")
}

/// Which corpora to sweep. `BADNESS_REPARSE_SWEEP_CORPORA` restricts the set so
/// the script can take the same argument list `check_gate_baselines.sh` does, and
/// so a local iteration can run one corpus.
fn selected_corpora() -> Vec<String> {
    match std::env::var("BADNESS_REPARSE_SWEEP_CORPORA") {
        Ok(list) if !list.trim().is_empty() => list
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => CORPORA.iter().map(|s| s.to_string()).collect(),
    }
}

/// `(corpus-relative path, absolute path, contents)`, sorted by the relative path
/// so the sweep is independent of directory listing order.
fn collect_files(dir: &Path) -> Vec<(String, PathBuf, String)> {
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, out);
            continue;
        }
        // `.bib` is deliberately absent: the reparse tiers splice the LaTeX tree,
        // and the bib parser has none of them.
        let ext = path.extension().and_then(|e| e.to_str());
        if !matches!(ext, Some("tex" | "sty" | "cls" | "dtx" | "ins")) {
            continue;
        }
        // A file that is not UTF-8 is skipped rather than lossily decoded: the
        // oracle compares byte offsets, so a substituted character would make the
        // edit under test a different edit from the one reported.
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        out.push((rel, path, text));
    }
}

/// FNV-1a over the corpus-relative path.
///
/// Stable across machines and checkout locations, which the recorded tallies
/// depend on -- the in-crate harness seeds from `path.as_os_str().len()`, which is
/// fine for an assertion but would make a baseline a property of where the repo
/// lives.
fn path_seed(rel: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in rel.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}
