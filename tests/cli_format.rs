//! CLI-level tests for `badness format --check`: the report a CI step or a
//! pre-commit hook configured with `args: [--check]` actually reads.
//!
//! Under `--check` nothing is written, so this output is the only account of
//! what would change - hence the diff. These run the real binary
//! (`CARGO_BIN_EXE_badness`) so they cover the stdout-vs-stderr split and exit
//! codes, not just the unit tests in `src/formatter/check.rs`. Each test works
//! in a tempdir containing a `.git` entry so the config ancestor walk stops
//! there and a developer's own `badness.toml` cannot leak in.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

/// Double spaces and an authored break the default `reflow` wrap would undo.
const UNFORMATTED: &str = "\\section{Hi}\nsome    text\nmore\n";

fn repo_dir() -> TempDir {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    dir
}

/// Run `badness format` with `input` on stdin (`None` closes it: `/dev/null` is
/// not a terminal, so the interactive-input gate never fires and the run is the
/// same whether or not `cargo test` was started from a terminal).
fn format_stdin(dir: &Path, args: &[&str], input: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_badness"));
    cmd.arg("format")
        .args(args)
        .current_dir(dir)
        .env_remove("BADNESS_CONFIG")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("run badness");
    if let Some(input) = input {
        let result = child.stdin.take().unwrap().write_all(input.as_bytes());
        if let Err(error) = result {
            // Rejected arguments can close stdin before this write finishes.
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::BrokenPipe,
                "failed to write stdin: {error}"
            );
        }
    }
    child.wait_with_output().expect("wait for badness")
}

fn format(dir: &Path, args: &[&str]) -> Output {
    format_stdin(dir, args, None)
}

#[test]
fn skip_environments_applies_to_stdin_files_and_check() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[format]\nskip-environments = ['IEEEeqnarray']\n",
    )
    .unwrap();
    let kept = "\\begin{IEEEeqnarray}{rCl}\na  & =   & b   \n\\end{IEEEeqnarray}\n";
    let starred = kept.replace("IEEEeqnarray", "IEEEeqnarray*");
    let input = format!("{kept}\n{starred}\n{kept}\nSome     prose.\n");
    let path = dir.path().join("doc.tex");
    std::fs::write(&path, &input).unwrap();

    let stdin = format_stdin(dir.path(), &[], Some(&input));
    assert!(stdin.status.success(), "{stdin:?}");
    let expected = String::from_utf8(stdin.stdout).unwrap();
    assert_eq!(expected.matches(kept).count(), 2, "{expected}");
    assert!(!expected.contains(&starred), "{expected}");
    assert!(expected.ends_with("Some prose.\n"), "{expected}");

    let check = format(dir.path(), &["--check", "doc.tex"]);
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), input);
    let output = format(dir.path(), &["doc.tex"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    let check = format(dir.path(), &["--check", "doc.tex"]);
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn formatting_does_not_create_label_diagnostics() {
    let dir = repo_dir();
    let path = dir.path().join("doc.tex");
    let input = include_str!(
        "../crates/badness-formatter/tests/fixtures/formatter/issue_222_label_keys/input.tex"
    );
    std::fs::write(&path, input).unwrap();
    for formatted in [false, true] {
        if formatted {
            let output = format(
                dir.path(),
                &["--no-config", "--indent-width", "4", "doc.tex"],
            );
            assert!(output.status.success(), "{output:?}");
        }
        let output = Command::new(env!("CARGO_BIN_EXE_badness"))
            .current_dir(dir.path())
            .args([
                "lint",
                "--no-config",
                "--select",
                "undefined-ref",
                "--select",
                "unreferenced-label",
                "--output",
                "json",
                "doc.tex",
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "formatted={formatted}: {output:?}");
        let diagnostics: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(diagnostics, serde_json::json!([]));
    }
}

#[test]
fn sentence_and_semantic_wrap_config_and_overrides() {
    let dir = repo_dir();
    let input = "Alpha beta gamma delta epsilon. Next sentence.\n";
    let narrow = "Alpha beta gamma\ndelta epsilon.\nNext sentence.\n";
    let unlimited = "Alpha beta gamma delta epsilon.\nNext sentence.\n";
    for wrap in ["sentence-wrap", "semantic-wrap"] {
        for (width, expected, override_width, overridden) in
            [(20, narrow, "0", unlimited), (0, unlimited, "20", narrow)]
        {
            std::fs::write(
                dir.path().join("badness.toml"),
                format!("[format]\nwrap = \"{wrap}\"\nline-width = {width}\n"),
            )
            .unwrap();
            for (args, expected) in [
                (vec![], expected),
                (vec!["--line-width", override_width], overridden),
                (vec!["--wrap", wrap.trim_end_matches("-wrap")], unlimited),
            ] {
                let output = format_stdin(dir.path(), &args, Some(input));
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
            }
        }
    }
}

#[test]
fn wrap_domains_can_set_different_policies_and_widths() {
    let dir = repo_dir();
    let config = dir.path().join("badness.toml");
    let input = "\\tikzset{first=one, second=two, third=three, fourth=four}\n\nAlpha beta gamma delta epsilon. Next sentence.\n\n\\[\na + b + c + d + e + f + g = h + i + j + k + l + m + n\n\\]\n";
    let preamble = "[format]\nline-width = 100\nwrap = 'preserve'\n[format.prose]\nwrap = 'sentence-wrap'\nline-width = 20\n[format.code]\nwrap = 'reflow'\nline-width = 28\n[format.math]\nwrap = 'reflow'\nline-width = 35\n";
    std::fs::write(&config, preamble).unwrap();
    let render = |args: &[&str], input: &str| {
        let output = format_stdin(dir.path(), args, Some(input));
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let output = render(&[], input);
    let blocks: Vec<_> = output.trim_end().split("\n\n").collect();
    assert_eq!(blocks.len(), 3, "{output}");
    assert!(blocks[0].starts_with("\\tikzset{\n"), "{output}");
    assert_eq!(
        blocks[1],
        "Alpha beta gamma\ndelta epsilon.\nNext sentence."
    );
    assert!(blocks[2].lines().count() > 3, "{output}");
    assert_eq!(render(&[], &output), output);

    let wide = render(&["--line-width", "100"], input);
    let blocks: Vec<_> = wide.trim_end().split("\n\n").collect();
    assert_eq!(blocks[0].lines().count(), 1, "{wide}");
    assert_eq!(blocks[1], "Alpha beta gamma delta epsilon.\nNext sentence.");
    assert_eq!(blocks[2].lines().count(), 3, "{wide}");
}

#[test]
fn sentence_preset_reflows_code_and_math() {
    let dir = repo_dir();
    let config = dir.path().join("badness.toml");
    let input = "\\tikzset{first=one, second=two, third=three, fourth=four}\n\nFirst sentence. Second sentence.\n\n\\[\na + b + c + d + e + f = g + h + i + j + k + l\n\\]\n";
    let render = |settings| {
        std::fs::write(&config, settings).unwrap();
        let output = format_stdin(dir.path(), &[], Some(input));
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let preset = render("[format]\nwrap = 'sentence'\nline-width = 30\n");
    let explicit = render(
        "[format]\nline-width = 30\n[format.prose]\nwrap = 'sentence'\n[format.code]\nwrap = 'reflow'\n[format.math]\nwrap = 'reflow'\n",
    );
    assert_eq!(preset, explicit);
    assert!(preset.contains("First sentence.\nSecond sentence."));
}

#[test]
fn ignored_prose_width_warns_without_failing_formatting() {
    let dir = repo_dir();
    let config = dir.path().join("badness.toml");
    let input = "This is a long sentence. Next.\n";
    for (settings, replacement) in [
        (
            "[format.prose]\nwrap = 'sentence'\nline-width = 10\n",
            Some("sentence-wrap"),
        ),
        (
            "[format]\nwrap = 'semantic'\n[format.prose]\nline-width = 10\n",
            Some("semantic-wrap"),
        ),
        (
            "[format]\nline-width = 10\n[format.prose]\nwrap = 'sentence'\n",
            None,
        ),
        ("[format.prose]\nwrap = 'semantic'\nline-width = 0\n", None),
        (
            "[format.prose]\nwrap = 'sentence-wrap'\nline-width = 10\n",
            None,
        ),
    ] {
        std::fs::write(&config, settings).unwrap();
        let output = format_stdin(dir.path(), &[], Some(input));
        assert!(output.status.success(), "{output:?}");
        let warning = String::from_utf8(output.stderr).unwrap();
        if let Some(replacement) = replacement {
            assert!(warning.contains("`format.prose.line-width` has no effect"));
            assert!(warning.contains(&format!("wrap = \"{replacement}\"")));
            assert_eq!(output.stdout, b"This is a long sentence.\nNext.\n");
        } else {
            assert!(warning.is_empty(), "{warning}");
        }
    }

    std::fs::write(
        &config,
        "[format.prose]\nwrap = 'sentence'\nline-width = 10\n",
    )
    .unwrap();
    for args in [["--wrap", "sentence-wrap"], ["--line-width", "10"]] {
        let output = format_stdin(dir.path(), &args, Some(input));
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn item_indent_flag_overrides_config() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[format]\nwrap = \"sentence\"\nitem-indent = \"none\"\n",
    )
    .unwrap();
    let input = "\\begin{itemize}\n\\item First sentence. Second sentence.\n\\end{itemize}\n";

    let configured = format_stdin(dir.path(), &[], Some(input));
    assert!(configured.status.success());
    assert_eq!(
        String::from_utf8(configured.stdout).unwrap(),
        "\\begin{itemize}\n  \\item First sentence.\n  Second sentence.\n\\end{itemize}\n",
    );

    let overridden = format_stdin(dir.path(), &["--item-indent", "indent"], Some(input));
    assert!(overridden.status.success());
    assert_eq!(
        String::from_utf8(overridden.stdout).unwrap(),
        "\\begin{itemize}\n  \\item First sentence.\n    Second sentence.\n\\end{itemize}\n",
    );
}

#[test]
fn declared_tasks_environment_inherits_header_and_items() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[environments.bubbles]\nlike = \"tasks\"\n",
    )
    .unwrap();
    let input = "\\begin{bubbles}[label=\\Alph*)](2)\\task One\\task![B] Two\\end{bubbles}\n";
    let output = format_stdin(dir.path(), &[], Some(input));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "\\begin{bubbles}[label=\\Alph*)](2)\n  \\task One\n  \\task![B] Two\n\\end{bubbles}\n"
    );
}

#[test]
fn check_prints_a_diff_on_stdout() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), UNFORMATTED).unwrap();

    let output = format(dir.path(), &["--check", "doc.tex"]);

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    // The rustfmt-style header names the file and the first changed line, then
    // the hunk shows both sides.
    assert!(
        stdout.contains("Diff in doc.tex:1:"),
        "missing diff header, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-some    text"),
        "missing removed line, got:\n{stdout}"
    );
    assert!(
        stdout.contains("+some text more"),
        "missing added line, got:\n{stdout}"
    );
    assert!(
        stdout.contains("1 of 1 file(s) would be reformatted"),
        "missing summary, got:\n{stdout}"
    );
    // Only the error path uses stderr, so the report stays pipeable.
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}

#[test]
fn check_is_not_colored_when_redirected() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), UNFORMATTED).unwrap();

    let output = format(dir.path(), &["--check", "doc.tex"]);

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        !stdout.contains('\x1b'),
        "piped output should carry no escapes, got:\n{stdout:?}"
    );
}

#[test]
fn check_colors_on_demand() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), UNFORMATTED).unwrap();

    let output = format(dir.path(), &["--check", "--color", "always", "doc.tex"]);

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("\x1b[31m-some    text"),
        "removed lines should be red, got:\n{stdout:?}"
    );
    assert!(
        stdout.contains("\x1b[32m+some text more"),
        "added lines should be green, got:\n{stdout:?}"
    );
}

#[test]
fn quiet_check_lists_files_without_the_diff() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), UNFORMATTED).unwrap();

    let output = format(dir.path(), &["--check", "--quiet", "doc.tex"]);

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout,
        "would reformat doc.tex\n1 of 1 file(s) would be reformatted\n"
    );
}

#[test]
fn check_is_silent_and_zero_when_formatted() {
    let dir = repo_dir();
    let path = dir.path().join("doc.tex");
    std::fs::write(&path, UNFORMATTED).unwrap();
    // Format in place first, so the check has nothing to report (idempotence).
    assert!(format(dir.path(), &["doc.tex"]).status.success());

    let output = format(dir.path(), &["--check", "doc.tex"]);

    assert!(output.status.success(), "formatted file should exit 0");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}

#[test]
fn check_errors_go_to_stderr() {
    let dir = repo_dir();

    let output = format(dir.path(), &["--check", "missing.tex"]);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("badness:"),
        "the error belongs on stderr"
    );
}

#[test]
fn format_errors_exit_two_for_files_and_stdin() {
    let dir = repo_dir();
    let invalid = "a{\n";
    std::fs::write(dir.path().join("bad.tex"), invalid).unwrap();

    for output in [
        format(dir.path(), &["bad.tex"]),
        format(dir.path(), &["--check", "bad.tex"]),
        format_stdin(dir.path(), &["-"], Some(invalid)),
    ] {
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("badness:"));
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("bad.tex")).unwrap(),
        invalid
    );
}

/// The positional-input contract: `-` is the explicit stdin spelling, an
/// implicit (piped) stdin still works, and neither can be mixed with paths.
/// The gated case - no paths at an interactive terminal - is a usage error
/// rather than a silent wait (issue #111); it needs a pty to reproduce, so the
/// decision itself is unit-tested in `main.rs` (`resolve_inputs`).
#[test]
fn dash_formats_stdin_to_stdout() {
    let dir = repo_dir();

    let output = format_stdin(dir.path(), &["-"], Some(UNFORMATTED));

    assert!(output.status.success(), "stdin should format cleanly");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "\\section{Hi}\n\nsome text more\n"
    );
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}

#[test]
fn piped_stdin_still_needs_no_dash() {
    // The pre-`-` spelling stays valid: a pipe is not a terminal, so nothing a
    // script or CI step does today changes behavior.
    let dir = repo_dir();

    let output = format_stdin(dir.path(), &[], Some(UNFORMATTED));

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "\\section{Hi}\n\nsome text more\n"
    );
}

#[test]
fn dash_cannot_be_mixed_with_paths() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), UNFORMATTED).unwrap();

    let output = format_stdin(dir.path(), &["-", "doc.tex"], None);

    // Clap's own usage-error exit code, so the message reads like any other
    // argument mistake.
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("cannot be combined with other paths"),
        "expected the conflict error, got:\n{stderr}"
    );
    assert!(
        stderr.contains("Usage: badness format"),
        "the usage line should name the subcommand, got:\n{stderr}"
    );
    // The named file must be left alone.
    assert_eq!(
        std::fs::read_to_string(dir.path().join("doc.tex")).unwrap(),
        UNFORMATTED
    );
}

#[test]
fn check_rejects_stdin() {
    let dir = repo_dir();

    let output = format_stdin(dir.path(), &["--check", "-"], Some(UNFORMATTED));

    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("cannot read from stdin"),
        "`--check` reports on files it leaves on disk"
    );
}

#[test]
fn check_rejects_large_stdin() {
    let dir = repo_dir();
    // Exceed the pipe capacity so rejection closes stdin during the write.
    let input = UNFORMATTED.repeat(64 * 1024);
    let output = format_stdin(dir.path(), &["--check", "-"], Some(&input));

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot read from stdin"),
        "stderr: {stderr}"
    );
}

/// Issue #109: the alias definition is outside the visible source, so only
/// project declarations can pair these commands as an environment.
const ALIAS_CONFIG: &str = "[environments.eqnarray]\nbegin = ['\\bea']\nend = ['\\eea']\n";
const ALIAS_DOC: &str = "\\bea a&=&b \\\\ &=&c \\eea\n";
/// What `\begin{eqnarray} ... \end{eqnarray}` formats to: body indented one step,
/// columns aligned on `&`.
const ALIAS_FORMATTED: &str = "\\bea\n  a & = & b \\\\\n    & = & c\n\\eea\n";

#[test]
fn a_declared_alias_formats_like_the_environment_it_names() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("badness.toml"), ALIAS_CONFIG).unwrap();
    std::fs::write(dir.path().join("doc.tex"), ALIAS_DOC).unwrap();

    let output = format(dir.path(), &["doc.tex"]);

    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(dir.path().join("doc.tex")).unwrap();
    assert_eq!(formatted, ALIAS_FORMATTED);
}

/// The control: without the declaration the same file has no environment in it,
/// so nothing indents. Keeps the test above from passing for some other reason.
#[test]
fn the_same_file_is_left_alone_without_the_declaration() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), ALIAS_DOC).unwrap();

    let output = format(dir.path(), &["doc.tex"]);

    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(dir.path().join("doc.tex")).unwrap();
    assert_ne!(formatted, ALIAS_FORMATTED);
    assert!(
        !formatted.contains("\\bea\n"),
        "an undeclared `\\bea` is a plain command, got:\n{formatted}"
    );
}

/// Issue #117: the literal `\end{split}` can close the alias `\bsplit`.
/// Test the source-defined alias and the declaration with an opener only.
#[test]
fn a_one_sided_alias_formats_like_the_environment_it_names() {
    let dir = repo_dir();
    let doc = "\\def\\bsplit{\\begin{split}}\n\\bsplit\na&=b,\\\\\nc&=d.\n\\end{split}\n";
    let expected =
        "\\def\\bsplit{\\begin{split}}\n\\bsplit\n  a & = b, \\\\\n  c & = d.\n\\end{split}\n";
    std::fs::write(dir.path().join("doc.tex"), doc).unwrap();

    let output = format(dir.path(), &["doc.tex"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("doc.tex")).unwrap(),
        expected
    );

    // The mirror, and the declared spelling of the same one-sided shape.
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[environments.equation]\nend = ['\\eeq']\n",
    )
    .unwrap();
    let doc = "\\begin{equation}\na&=b,\\\\\nc&=d.\n\\eeq\n";
    std::fs::write(dir.path().join("doc.tex"), doc).unwrap();

    let output = format(dir.path(), &["doc.tex"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("doc.tex")).unwrap(),
        "\\begin{equation}\n  a & = b, \\\\\n  c & = d.\n\\eeq\n"
    );
}

/// Stdin has no path to anchor package resolution against, but it does have a
/// project config - so it must honor declarations too. A formatter that treats
/// `badness format doc.tex` and `badness format < doc.tex` differently is a trap.
#[test]
fn stdin_honors_declarations() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("badness.toml"), ALIAS_CONFIG).unwrap();

    let output = format_stdin(
        dir.path(),
        &["--stdin-filepath", "doc.tex"],
        Some(ALIAS_DOC),
    );

    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), ALIAS_FORMATTED);
}

/// `--check` shares the format entry, so the two cannot disagree: a file already
/// laid out the way the declaration implies must check clean.
#[test]
fn check_agrees_with_format_under_a_declaration() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("badness.toml"), ALIAS_CONFIG).unwrap();
    std::fs::write(dir.path().join("doc.tex"), ALIAS_FORMATTED).unwrap();

    let output = format(dir.path(), &["--check", "doc.tex"]);

    assert!(
        output.status.success(),
        "formatted-under-declaration file should check clean, got:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

/// A declaration that breaks a rule fails at config load, before any file is
/// touched - the "never a silent no-op" contract, seen from the CLI.
#[test]
fn a_broken_declaration_is_a_config_error() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[environments.myenv]\nlike = \"algin\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("doc.tex"), UNFORMATTED).unwrap();

    let output = format(dir.path(), &["doc.tex"]);

    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("environments.myenv.like"), "{stderr}");
    assert!(stderr.contains("algin"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("doc.tex")).unwrap(),
        UNFORMATTED,
        "no file is touched when the config is rejected"
    );
}

#[test]
fn explicit_width_flags_match_toml_bounds() {
    let dir = repo_dir();
    for (flag, value, expected) in [
        ("--line-width", "0", 0),
        ("--line-width", "1000", 0),
        ("--line-width", "1001", 2),
        ("--indent-width", "0", 2),
        ("--indent-width", "1", 0),
        ("--indent-width", "1000", 0),
        ("--indent-width", "1001", 2),
    ] {
        let output = format_stdin(
            dir.path(),
            &["--no-config", flag, value, "-"],
            Some("Text.\n"),
        );
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{flag} {value}: {output:?}"
        );
    }
}
