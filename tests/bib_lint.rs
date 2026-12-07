//! End-to-end tests for the bib lint driver (`bib::linter::check_document`): the
//! public entry the CLI calls for `.bib` inputs. Exercises rule collection,
//! cross-rule ordering, parse-error passthrough, and a clean file - complementing
//! the focused per-rule unit tests in `src/bib/linter/`.

use std::path::Path;

use badness_dev::bib::format;
use badness_dev::bib::linter::{Severity, apply_fixes, check_document};

/// Lint `src` through the public bib driver, returning `(rule, severity)` per
/// finding in driver order (sorted by byte position).
fn lint(src: &str) -> Vec<(&'static str, Severity)> {
    check_document(Path::new("refs.bib"), src)
        .into_iter()
        .map(|d| (d.rule, d.severity))
        .collect()
}

/// The rule ids of every finding, in order.
fn rules(src: &str) -> Vec<&'static str> {
    lint(src).into_iter().map(|(rule, _)| rule).collect()
}

#[test]
fn clean_file_is_silent() {
    let src = "\
@article{knuth1984,
  author = {Knuth, Donald E.},
  title = {Literate Programming},
  journaltitle = {The Computer Journal},
  year = 1984,
}
";
    assert!(lint(src).is_empty(), "got: {:?}", lint(src));
}

#[test]
fn collects_findings_across_rules_sorted_by_position() {
    // An unused @string, then an entry that is a duplicate-key target, missing a
    // required field, carrying an unknown field and an empty field.
    let src = "\
@string{unused = {Cambridge University Press}}
@article{dup,
  title = {First},
  journaltitle = {J},
  author = {A},
  year = 2020,
}
@article{dup,
  title = {Second},
  bogusfield = {x},
  note = {},
}
";
    let found = rules(src);
    // The unused @string comes first (earliest byte), then the duplicate-key entry's
    // findings. All five rule families are exercised here.
    assert_eq!(found.first(), Some(&"unused-string"));
    for expected in [
        "unused-string",
        "duplicate-key",
        "missing-required-field",
        "unknown-field",
        "empty-field",
    ] {
        assert!(found.contains(&expected), "missing {expected}: {found:?}");
    }

    // Findings are sorted by byte position (non-decreasing start offsets).
    let diags = check_document(Path::new("refs.bib"), src);
    assert!(
        diags.windows(2).all(|w| w[0].start <= w[1].start),
        "diagnostics not sorted by position"
    );
}

#[test]
fn parse_errors_pass_through_as_diagnostics() {
    // An unterminated entry: the parser recovers and reports an error, which the
    // driver folds in as a `parse` diagnostic (Severity::Error).
    let diags = check_document(Path::new("refs.bib"), "@article{k, title = {unterminated\n");
    assert!(
        diags
            .iter()
            .any(|d| d.rule == "parse" && d.severity == Severity::Error),
        "expected a parse diagnostic, got: {:?}",
        diags
            .iter()
            .map(|d| (d.rule, d.severity))
            .collect::<Vec<_>>()
    );
}

#[test]
fn paths_are_stamped() {
    let diags = check_document(Path::new("refs.bib"), "@string{x = {y}}\n");
    assert!(!diags.is_empty());
    assert!(diags.iter().all(|d| d.path == Path::new("refs.bib")));
}

#[test]
fn phase_4b_rules_surface() {
    // undefined-string, title-capitalization, and encoding-hints all fire.
    let src = "@article{k,\n  title = {The DNA of Erdős},\n  publisher = nope,\n}\n";
    let found = rules(src);
    assert!(found.contains(&"undefined-string"), "{found:?}");
    assert!(found.contains(&"title-capitalization"), "{found:?}");
    assert!(found.contains(&"encoding-hints"), "{found:?}");
}

#[test]
fn comment_directive_suppresses_following_entry() {
    // A `@comment{badness-lint skip ...}` carrier suppresses the named rule on the next
    // entry only.
    let src = "\
@comment{badness-lint skip unused-string: intentional}
@string{cup = {Cambridge University Press}}
@string{other = {O}}
";
    let found = rules(src);
    // Only the second @string's unused-string survives.
    assert_eq!(
        found.iter().filter(|r| **r == "unused-string").count(),
        1,
        "{found:?}"
    );
}

#[test]
fn formatting_preserves_comment_directive_target_during_sort() {
    let src = "\
@comment{badness-lint skip unknown-field: intentional}
@book{zulu, title={Z}, unknown={U}}
@book{alpha, title={A}}
";
    let formatted = format(src).expect("formats");

    assert!(
        formatted.find("@book{zulu").unwrap() < formatted.find("@book{alpha").unwrap(),
        "the directive target moved during formatting: {formatted}"
    );
    assert!(
        !rules(&formatted).contains(&"unknown-field"),
        "the directive no longer suppresses its target: {formatted}"
    );
}

#[test]
fn field_directives_follow_their_fields_through_sorting() {
    let src = "\
@misc{k,
  unknownz = {visible},
  % badness-lint skip unknown-field: custom field
  unknownc = {},
  unknownb = {custom}, % badness-lint skip unknown-field: custom field
  unknownm = % badness-lint skip: placeholder field
    {},
  unknowna = {visible},
}
";
    for ending in ["\n", "\r\n", "\r"] {
        let src = src.replace('\n', ending);
        let formatted = format(&src).expect("formats");
        assert!(formatted.find("unknowna").unwrap() < formatted.find("unknownz").unwrap());
        assert_eq!(format(&formatted).unwrap(), formatted);

        for text in [&src, &formatted] {
            let diags = check_document(Path::new("refs.bib"), text);
            let mut findings: Vec<_> = diags
                .iter()
                .map(|d| {
                    (
                        d.rule,
                        text[d.start..d.end].split_whitespace().next().unwrap(),
                    )
                })
                .collect();
            findings.sort_unstable();
            assert_eq!(
                findings,
                [
                    ("empty-field", "unknownc"),
                    ("missing-required-field", "k"),
                    ("missing-required-field", "k"),
                    ("unknown-field", "unknowna"),
                    ("unknown-field", "unknownz"),
                ],
                "{text}"
            );
        }
    }
}

#[test]
fn misplaced_field_directives_are_inert() {
    let src = "\
% badness-lint skip-file unknown-field
@misc{k,
  % badness-lint off unknown-field
  unknowna = {visible},
  % badness-lint on unknown-field
  % badness-lint skip-file unknown-field
  % badness-ignore-file unknown-field
  % badness skip
  % badness-format skip
  unknownb = {visible},
  note = {% badness-lint skip unknown-field},
  % badness-lint skip unknown-field
}
";
    let diags = check_document(Path::new("refs.bib"), src);
    let inert: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == "inert-suppression")
        .map(|d| (&src[d.start..d.end], d.message.as_str()))
        .collect();
    let (dangling, unsupported) = inert.split_last().expect("has dangling directive");
    assert_eq!(unsupported.len(), 6, "{diags:?}");
    assert!(
        unsupported
            .iter()
            .all(|(_, message)| message.contains("@comment"))
    );
    assert_eq!(dangling.0, "% badness-lint skip unknown-field");
    assert!(dangling.1.contains("no field to suppress"));
    assert!(
        !diags
            .iter()
            .any(|d| d.rule == "deprecated-suppression-syntax")
    );
    let unknowns: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == "unknown-field")
        .map(|d| &src[d.start..d.end])
        .collect();
    assert_eq!(unknowns, ["unknowna", "unknownb"]);
}

#[test]
fn field_deletion_fixes_preserve_directives_and_their_targets() {
    let src = "\
@misc{k,
  note = {},
  % badness-lint skip unknown-field: custom field
  localid = {},
  title = {},
  year = 2020
}
";
    let diags = check_document(Path::new("refs.bib"), src);
    let fixable: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == "empty-field")
        .map(|d| (&src[d.start..d.end], d.fix.is_some()))
        .collect();
    assert_eq!(
        fixable,
        [
            ("note = {}", false),
            ("localid = {}", false),
            ("title = {}", true)
        ]
    );
}

#[test]
fn file_directive_suppresses_all() {
    let src = "\
@comment{badness-lint skip-file: quiet}
@string{a = {A}}
@misc{k, title = {DNA}}
";
    assert!(rules(src).is_empty(), "got: {:?}", rules(src));
}

#[test]
fn retired_suppression_reports_and_fixes_end_to_end() {
    let src = "@comment{badness-ignore unused-string: intentional}\n@string{x = {X}}\n";
    let diagnostics = check_document(Path::new("refs.bib"), src);
    assert_eq!(
        diagnostics.iter().map(|d| d.rule).collect::<Vec<_>>(),
        vec!["deprecated-suppression-syntax"]
    );
    let fixes: Vec<_> = diagnostics.into_iter().filter_map(|d| d.fix).collect();
    assert_eq!(
        apply_fixes(src, &fixes, false).output,
        "@comment{badness-lint skip unused-string: intentional}\n@string{x = {X}}\n"
    );
}

#[test]
fn retired_field_suppression_can_be_rewritten_in_place() {
    let src = "@misc{k, title = {T}, author = {A}, year = 2020,\n\
               % badness-ignore unknown-field: custom field\nlocalid = {123}}\n";
    let diagnostics = check_document(Path::new("refs.bib"), src);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].rule, "deprecated-suppression-syntax");
    let fix = diagnostics[0].fix.as_ref().expect("has fix");
    let fixed = apply_fixes(src, std::slice::from_ref(fix), false).output;
    assert_eq!(fixed, src.replace("badness-ignore", "badness-lint skip"));
    assert!(rules(&fixed).is_empty(), "{fixed}");
}

#[test]
fn retired_file_suppression_cannot_hide_its_own_deprecation() {
    let src = "@comment{badness-ignore-file: vendored}\n@string{x = {X}}\n";
    assert_eq!(rules(src), vec!["deprecated-suppression-syntax"]);
}

#[test]
fn valid_format_directives_do_not_trigger_inert_suppression() {
    let src = "@comment{badness-format skip-file: hand formatted}\n\
               @article{k, author={A}, title={T}, journaltitle={J}, year=2020}\n";
    assert!(rules(src).is_empty());
}

#[test]
fn inert_suppression_cannot_be_hidden_by_a_blanket_directive() {
    let src = "@comment{badness-lint skip-file: vendored}\n\
               @comment{badness-lint on missing-required-field}\n";
    assert_eq!(rules(src), vec!["inert-suppression"]);
}

#[test]
fn empty_field_fix_survives_format_roundtrip() {
    // The empty-field deletion isn't required to be format-clean (layout is the
    // formatter's job), but this one is designed to be: it edits byte ranges so
    // already-formatted input stays formatted. Start messy, format, apply the fix,
    // then assert a second format is a no-op.
    let messy = "@article{k, title = {T}, note = {}, year = 2020}\n";
    let formatted = format(messy).unwrap();

    // Apply every available fix (the empty-field deletion) to the formatted text.
    let fixes: Vec<_> = check_document(Path::new("refs.bib"), &formatted)
        .into_iter()
        .filter_map(|d| d.fix)
        .collect();
    assert!(!fixes.is_empty(), "expected an empty-field fix");
    let fixed = apply_fixes(&formatted, &fixes, false).output;

    // The empty field is gone and the fixed text is already format-clean.
    assert!(
        !fixed.contains("note"),
        "empty field not removed: {fixed:?}"
    );
    assert_eq!(
        format(&fixed).unwrap(),
        fixed,
        "fix output is not format-clean"
    );

    // And no empty-field finding remains.
    let remaining = rules(&fixed);
    assert!(
        !remaining.contains(&"empty-field"),
        "empty-field should be cleared: {remaining:?}"
    );
}

#[test]
fn duplicate_field_fix_survives_format_roundtrip() {
    // A field repeated with an identical value gets a deletion fix. Like the
    // empty-field deletion, it isn't required to be format-clean, but is designed
    // to leave already-formatted input formatted.
    let messy = "@article{k, author = {A}, author = {A}, title = {T}, year = 2020}\n";
    let formatted = format(messy).unwrap();

    let fixes: Vec<_> = check_document(Path::new("refs.bib"), &formatted)
        .into_iter()
        .filter_map(|d| d.fix)
        .collect();
    assert!(!fixes.is_empty(), "expected a duplicate-field fix");
    let fixed = apply_fixes(&formatted, &fixes, false).output;

    // Exactly one `author` survives, and the fixed text is already format-clean.
    assert_eq!(fixed.matches("author").count(), 1, "got: {fixed:?}");
    assert_eq!(
        format(&fixed).unwrap(),
        fixed,
        "fix output is not format-clean"
    );

    // And no duplicate-field finding remains.
    let remaining = rules(&fixed);
    assert!(
        !remaining.contains(&"duplicate-field"),
        "duplicate-field should be cleared: {remaining:?}"
    );
}
