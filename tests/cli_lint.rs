//! CLI-level tests for `badness lint --output json`: the machine-readable
//! findings contract consumed by external tools (e.g. panache's external
//! linter integration).
//!
//! These run the real binary (`CARGO_BIN_EXE_badness`) so they cover the
//! stdout-vs-stderr split and exit codes, not just the serialization unit
//! tests in `src/linter/render.rs`. Each test works in a tempdir containing a
//! `.git` entry so the config ancestor walk stops there and a developer's own
//! `badness.toml` cannot leak in.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

/// Triggers the `ellipsis` rule, which carries a safe fix (`...` -> `\dots`).
const FIXABLE: &str = "Wait ... what\n";
const CLEAN: &str = "Nothing to see here.\n";
const OPT_IN_DASH: &str = "A global--local search.\n";

#[test]
fn extend_select_adds_rules_and_ignore_takes_precedence() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("doc.tex"),
        format!("{FIXABLE}{OPT_IN_DASH}"),
    )
    .unwrap();
    for (config, flags, expected) in [
        ("extend-select = []", vec![], vec!["ellipsis"]),
        (
            "extend-select = ['dash-length']",
            vec![],
            vec!["dash-length", "ellipsis"],
        ),
        (
            "select = ['ellipsis']\nextend-select = ['dash-length', 'dash-length']",
            vec![],
            vec!["dash-length", "ellipsis"],
        ),
        (
            "select = []\nextend-select = ['dash-length']",
            vec![],
            vec!["dash-length"],
        ),
        (
            "extend-select = ['dash-length']\nignore = ['dash-length']",
            vec![],
            vec!["ellipsis"],
        ),
        (
            "",
            vec!["--extend-select", "dash-length"],
            vec!["dash-length", "ellipsis"],
        ),
        (
            "extend-select = ['dash-length']",
            vec!["--select", "ellipsis"],
            vec!["dash-length", "ellipsis"],
        ),
        (
            "select = []\nextend-select = ['dash-length']",
            vec![
                "--extend-select",
                "ellipsis",
                "--extend-select",
                "dash-length",
            ],
            vec!["dash-length", "ellipsis"],
        ),
        (
            "",
            vec!["--extend-select", "dash-length", "--ignore", "dash-length"],
            vec!["ellipsis"],
        ),
    ] {
        std::fs::write(
            dir.path().join("badness.toml"),
            format!("[lint]\n{config}\n"),
        )
        .unwrap();
        let mut args = vec!["--output=json", "doc.tex"];
        args.extend(flags);
        let output = lint(dir.path(), &args, None);
        assert_eq!(output.status.code(), Some(1), "{config}: {args:?}");
        assert!(output.stderr.is_empty(), "{config}: {:?}", output.stderr);
        let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut rules: Vec<_> = findings
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["rule"].as_str().unwrap())
            .collect();
        rules.sort_unstable();
        assert_eq!(rules, expected, "{config}: {args:?}");
    }
}

#[test]
fn extend_select_warns_once_for_unknown_rules() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), CLEAN).unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[lint]\nextend-select = ['future-rule', 'future-rule']\nignore = ['future-rule']\n",
    )
    .unwrap();
    let output = lint(
        dir.path(),
        &["--output=json", "--extend-select", "future-rule", "doc.tex"],
        None,
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"[]\n");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "badness: warning: unknown lint rule `future-rule`\n"
    );
}

#[test]
fn extend_select_applies_fixes_from_additional_rules() {
    let dir = repo_dir();
    let path = dir.path().join("doc.tex");
    std::fs::write(&path, FIXABLE).unwrap();
    let output = lint(
        dir.path(),
        &[
            "--select",
            "duplicate-label",
            "--extend-select",
            "ellipsis",
            "--fix",
            "doc.tex",
        ],
        None,
    );
    assert!(output.status.success());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Wait \\dots what\n");
}

#[test]
fn extend_select_enables_bib_rules() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[lint]\nselect = []\nextend-select = ['missing-required-field']\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{key, title = {Example}}\n",
    )
    .unwrap();
    let output = lint(dir.path(), &["--output=json", "refs.bib"], None);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = findings.as_array().unwrap();
    assert!(!findings.is_empty());
    assert!(
        findings
            .iter()
            .all(|d| d["rule"] == "missing-required-field")
    );
}

#[test]
fn expl3_rules_are_selectable_report_only_and_default_enabled() {
    let dir = repo_dir();
    let source = "\\ExplSyntaxOn\n\
        \\cs_generate_variant:Nn \\demo:n {nn}\n\
        \\prg_new_protected_conditional:Nnn \\demo: {p} {\\prg_return_true:}\n\
        \\msg_new:nnn{demo}{bad}{#5}\n\\ExplSyntaxOff\n";
    let path = dir.path().join("demo.tex");
    std::fs::write(&path, source).unwrap();
    let ids = [
        "expl3-variant-type",
        "expl3-protected-predicate",
        "expl3-invalid-message-parameter",
    ];
    let output = lint(dir.path(), &["--output=json", "demo.tex"], None);
    let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    for id in ids {
        assert!(findings.as_array().unwrap().iter().any(|d| d["rule"] == id));
        let selected = lint(
            dir.path(),
            &["--output=json", "--select", id, "demo.tex"],
            None,
        );
        let findings: serde_json::Value = serde_json::from_slice(&selected.stdout).unwrap();
        assert_eq!(findings.as_array().unwrap().len(), 1);
        assert_eq!(findings[0]["rule"], id);
        assert_eq!(findings[0]["severity"], "warning");
        assert!(findings[0].get("fix").is_none());
        for flags in [vec!["--fix"], vec!["--fix", "--unsafe-fixes"]] {
            let mut args = vec!["--output=json", "--select", id, "demo.tex"];
            args.extend(flags);
            let output = lint(dir.path(), &args, None);
            assert_eq!(output.status.code(), Some(1));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        }
    }
    let ignored = lint(
        dir.path(),
        &[
            "--output=json",
            "--select",
            ids[0],
            "--ignore",
            ids[0],
            "demo.tex",
        ],
        None,
    );
    assert!(ignored.status.success());
    assert_eq!(String::from_utf8(ignored.stdout).unwrap(), "[]\n");
}

#[test]
fn redundant_script_braces_leaves_unproven_scripts_alone() {
    let dir = repo_dir();
    let path = dir.path().join("scripts.tex");
    let source = r"\documentclass{article}
\usepackage{amsmath}
\DeclareMathOperator{\ad}{ad}
\newcommand{\cyl}{\Omega\times T}
\begin{document}
$x_{\dots} + 1$, $x_{\ad} + 1$, $x_{\neq} + 1$, $x_{\cyl} + 1$
$x^{2}$, $x^{*}$, $x_{\alpha}$, $x_{\infty}$
\end{document}
";
    let expected = source.replace(
        r"$x^{2}$, $x^{*}$, $x_{\alpha}$, $x_{\infty}$",
        r"$x^2$, $x^*$, $x_\alpha$, $x_\infty$",
    );
    std::fs::write(&path, source).unwrap();
    let output = lint(
        dir.path(),
        &[
            "--output=json",
            "--select",
            "redundant-script-braces",
            "--fix",
            "scripts.tex",
        ],
        None,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"[]\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
}

fn repo_dir() -> TempDir {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    dir
}

fn lint(dir: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    lint_with_env(dir, args, stdin, &[])
}

fn lint_with_env(dir: &Path, args: &[&str], stdin: Option<&str>, env: &[(&str, &Path)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_badness"));
    cmd.arg("lint")
        .args(args)
        .current_dir(dir)
        .env_remove("BADNESS_CONFIG")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in env {
        cmd.env(name, value);
    }
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().expect("run badness");
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().expect("wait for badness")
}

#[test]
fn dash_length_is_disabled_by_default_and_selectable() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), OPT_IN_DASH).unwrap();

    let default = lint(dir.path(), &["--output=json", "doc.tex"], None);
    assert!(default.status.success());
    assert_eq!(String::from_utf8(default.stdout).unwrap(), "[]\n");

    let selected = lint(
        dir.path(),
        &["--output=json", "--select", "dash-length", "doc.tex"],
        None,
    );
    assert!(!selected.status.success());
    let stdout = String::from_utf8(selected.stdout).unwrap();
    let findings: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    assert_eq!(findings[0]["rule"], "dash-length");
}

#[test]
fn unexplained_suppression_is_opt_in_for_tex_and_bib() {
    let dir = repo_dir();
    for (file, source) in [
        ("doc.tex", "% badness-lint skip-file\nText.\n"),
        ("refs.bib", "@comment{badness-lint skip-file}\n@book{k}\n"),
    ] {
        std::fs::write(dir.path().join(file), source).unwrap();
        let default = lint(dir.path(), &["--output=json", file], None);
        assert!(default.status.success());
        assert_eq!(default.stdout, b"[]\n");

        for flag in ["--select", "--extend-select"] {
            let selected = lint(
                dir.path(),
                &["--output=json", flag, "unexplained-suppression", file],
                None,
            );
            assert_eq!(selected.status.code(), Some(1));
            assert!(selected.stderr.is_empty());
            let findings: serde_json::Value = serde_json::from_slice(&selected.stdout).unwrap();
            let findings = findings.as_array().unwrap();
            assert_eq!(findings.len(), 1, "{file} {flag}: {findings:?}");
            let finding = &findings[0];
            assert_eq!(finding["rule"], "unexplained-suppression");
            assert_eq!(finding["severity"], "warning");
            let start = finding["start"].as_u64().unwrap() as usize;
            let end = finding["end"].as_u64().unwrap() as usize;
            assert_eq!(&source[start..end], source.lines().next().unwrap());
            assert!(finding.get("fix").is_none());
        }

        let ignored = lint(
            dir.path(),
            &[
                "--output=json",
                "--extend-select",
                "unexplained-suppression",
                "--ignore",
                "unexplained-suppression",
                file,
            ],
            None,
        );
        assert!(ignored.status.success());
        assert_eq!(ignored.stdout, b"[]\n");
    }
}

#[test]
fn encoding_hints_is_disabled_by_default_and_selectable() {
    let dir = repo_dir();
    let source = "@misc{k, author = {Schölkopf, Bernhard}, title = {Example}, year = {2026}}\n";
    std::fs::write(dir.path().join("refs.bib"), source).unwrap();

    let default = lint(dir.path(), &["--output=json", "refs.bib"], None);
    assert!(default.status.success());
    assert!(default.stderr.is_empty());
    assert_eq!(default.stdout, b"[]\n");

    for flag in ["--select", "--extend-select"] {
        let selected = lint(
            dir.path(),
            &["--output=json", flag, "encoding-hints", "refs.bib"],
            None,
        );
        assert_eq!(selected.status.code(), Some(1));
        assert!(selected.stderr.is_empty());
        let findings: serde_json::Value = serde_json::from_slice(&selected.stdout).unwrap();
        let findings = findings.as_array().unwrap();
        assert_eq!(findings.len(), 1, "{flag}: {findings:?}");
        let finding = &findings[0];
        assert_eq!(finding["rule"], "encoding-hints");
        assert_eq!(finding["severity"], "hint");
        let start = finding["start"].as_u64().unwrap() as usize;
        let end = finding["end"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], "ö");
        assert!(finding.get("fix").is_none());
    }
}

#[test]
fn hard_coded_reference_is_disabled_by_default_and_selectable() {
    let dir = repo_dir();
    let source = "Bob's Lemma~1 matches what we have here.\nSee Figure 3 for the results.\n";
    std::fs::write(dir.path().join("doc.tex"), source).unwrap();

    let default = lint(dir.path(), &["--output=json", "doc.tex"], None);
    assert!(default.status.success());
    assert_eq!(String::from_utf8(default.stdout).unwrap(), "[]\n");

    let selected = lint(
        dir.path(),
        &[
            "--output=json",
            "--select",
            "hard-coded-reference",
            "doc.tex",
        ],
        None,
    );
    assert_eq!(selected.status.code(), Some(1));
    let findings: serde_json::Value = serde_json::from_slice(&selected.stdout).unwrap();
    let findings = findings.as_array().unwrap();
    assert_eq!(findings.len(), 2);
    for (finding, phrase) in findings.iter().zip(["Lemma~1", "Figure 3"]) {
        assert_eq!(finding["rule"], "hard-coded-reference");
        assert_eq!(finding["severity"], "warning");
        assert_eq!(
            finding["message"],
            format!(
                "possible hard-coded reference `{phrase}`; if this refers to this document, use `\\ref` or `\\cref`"
            ),
        );
        assert!(finding.get("fix").is_none());
    }
}

#[test]
fn json_reports_findings_with_fix_on_stdout() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();

    let output = lint(dir.path(), &["--output=json", "doc.tex"], None);

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    let findings = value.as_array().expect("top-level array");
    let ellipsis = findings
        .iter()
        .find(|d| d["rule"] == "ellipsis")
        .expect("ellipsis finding");
    assert_eq!(ellipsis["severity"], "warning");
    assert_eq!(ellipsis["path"], "doc.tex");
    // `...` sits at bytes 5..8 of `Wait ... what\n`.
    assert_eq!(ellipsis["start"], 5);
    assert_eq!(ellipsis["end"], 8);
    assert_eq!(ellipsis["fix"]["applicability"], "safe");
    assert_eq!(ellipsis["fix"]["edits"][0]["start"], 5);
    assert!(output.stderr.is_empty());
}

#[test]
fn json_reads_stdin_with_stdin_filepath() {
    let dir = repo_dir();

    let output = lint(
        dir.path(),
        &["--output=json", "--stdin-filepath", "doc.tex"],
        Some(FIXABLE),
    );

    assert!(!output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    // The stdin buffer is always reported as `<stdin>`, never the named path.
    assert_eq!(value[0]["path"], "<stdin>");
}

#[test]
fn json_clean_file_emits_empty_array_and_exits_zero() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), CLEAN).unwrap();

    let output = lint(dir.path(), &["--output=json", "doc.tex"], None);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"[]\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn json_emits_empty_array_when_all_files_are_force_excluded() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();
    for flags in [&[][..], &["--fix"][..]] {
        let mut args = vec![
            "--output=json",
            "--force-exclude",
            "--exclude",
            "doc.tex",
            "doc.tex",
        ];
        args.extend_from_slice(flags);
        let output = lint(dir.path(), &args, None);

        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, b"[]\n");
        assert!(output.stderr.is_empty());
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("doc.tex")).unwrap(),
        FIXABLE
    );
}

#[test]
fn json_read_failure_takes_precedence_over_findings() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();
    std::fs::write(dir.path().join("unreadable.tex"), [0xff]).unwrap();

    let output = lint(dir.path(), &["--output=json", "."], None);

    assert_eq!(output.status.code(), Some(2));
    let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(findings[0]["rule"], "ellipsis");
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot read"));
}

// The fixture needs a filesystem that accepts non-UTF-8 filenames. The
// macOS CI filesystem rejects these bytes when creating the file.
#[test]
#[cfg(target_os = "linux")]
fn json_rejects_unrepresentable_filenames() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = repo_dir();
    std::fs::write(dir.path().join(OsStr::from_bytes(b"bad-\xff.tex")), FIXABLE).unwrap();

    let output = lint(dir.path(), &["--output=json", "."], None);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot serialize lint findings"));
}

#[test]
fn default_output_keeps_findings_on_stderr() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();

    let output = lint(dir.path(), &["doc.tex"], None);

    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "pretty mode writes nothing to stdout"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("ellipsis"), "got: {stderr}");
}

#[test]
fn fix_preserves_pgfplots_ranges() {
    let dir = repo_dir();
    let path = dir.path().join("doc.tex");
    let plot = r"\documentclass{article}
\usepackage{pgfplots}
\pgfplotsset{compat=1.18}
\begin{document}
\begin{tikzpicture}
  \begin{axis}[xtick={0,2,...,10}]
    \addplot+ [samples at={0,1,...,10}] {x^2};
  \end{axis}
\end{tikzpicture}
";
    std::fs::write(&path, format!("{plot}And so...\n\\end{{document}}\n")).unwrap();

    let output = lint(dir.path(), &["--no-config", "--fix", "doc.tex"], None);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        format!("{plot}And so\\dots\n\\end{{document}}\n")
    );
}

/// `-` is the explicit stdin spelling here too, and `--fix` has nowhere to write
/// it back (issue #111 added the spelling; the no-paths-at-a-terminal gate it
/// pairs with is unit-tested in `main.rs`).
#[test]
fn dash_lints_stdin() {
    let dir = repo_dir();

    let output = lint(dir.path(), &["--output=json", "-"], Some(FIXABLE));

    assert!(!output.status.success(), "findings should exit non-zero");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    assert_eq!(value[0]["path"], "<stdin>");
}

#[test]
fn fix_leaves_stdin_alone() {
    let dir = repo_dir();

    let output = lint(dir.path(), &["--fix", "--output=json", "-"], Some(FIXABLE));

    // Nothing to write back to, so the finding is still reported, not silently
    // fixed into stdout.
    let stdout = String::from_utf8(output.stdout).unwrap();
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    assert_eq!(value.as_array().expect("top-level array").len(), 1);
    assert_eq!(value[0]["path"], "<stdin>");
}

/// The pretty report is piped here (`Stdio::piped`), so `--color auto` must
/// resolve to plain - the same contract `format --check` keeps for its diff.
#[test]
fn pretty_is_not_colored_when_redirected() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();

    let output = lint(dir.path(), &["doc.tex"], None);

    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        !stderr.contains('\x1b'),
        "piped output should carry no escapes, got:\n{stderr:?}"
    );
}

#[test]
fn pretty_colors_on_demand() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();

    let output = lint(dir.path(), &["--color", "always", "doc.tex"], None);

    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains('\x1b'),
        "`--color always` should style the snippet, got:\n{stderr:?}"
    );
}

/// `--color always` is about the human-facing report; JSON is a data contract
/// and stays plain no matter what.
#[test]
fn json_is_never_colored() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), FIXABLE).unwrap();

    let output = lint(
        dir.path(),
        &["--color", "always", "--output=json", "doc.tex"],
        None,
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str::<serde_json::Value>(&stdout).expect("stdout is JSON");
    assert!(!stdout.contains('\x1b'), "got:\n{stdout:?}");
}

/// Recognize a custom verbatim environment from project configuration
/// when its type cannot be inferred from the document.
const DECLARES_VERBATIM: &str = "[environments.mycode]\nlike = 'lstlisting'\n";

/// The same `...` the `ellipsis` rule flags in prose, inside that environment.
const IN_MYCODE: &str = "\\begin{mycode}\nWait ... what\n\\end{mycode}\n";

/// The linter parses through the project's declarations, so a declared verbatim
/// body is protected from lint rules exactly as `lstlisting`'s own is. The
/// no-config half of the pair is what keeps this from passing vacuously.
#[test]
fn lint_honors_declared_environments() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("doc.tex"), IN_MYCODE).unwrap();

    let blind = lint(dir.path(), &["--output=json", "doc.tex"], None);
    let stdout = String::from_utf8(blind.stdout).unwrap();
    let findings: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    assert_eq!(
        findings.as_array().expect("array").len(),
        1,
        "undeclared, the body is ordinary prose: {stdout}"
    );

    std::fs::write(dir.path().join("badness.toml"), DECLARES_VERBATIM).unwrap();
    let declared = lint(dir.path(), &["--output=json", "doc.tex"], None);
    let stdout = String::from_utf8(declared.stdout).unwrap();
    assert!(
        declared.status.success(),
        "a declared verbatim body carries no findings: {stdout}"
    );
    assert_eq!(stdout.trim(), "[]");
}

/// The `--fix` fixpoint loop reparses each round through its own entry
/// (`check_document_fixable`), so it needs the declarations too - otherwise a
/// clean report and a rewritten file would disagree.
#[test]
fn fix_honors_declared_environments() {
    let dir = repo_dir();
    let doc = dir.path().join("doc.tex");
    std::fs::write(&doc, IN_MYCODE).unwrap();
    std::fs::write(dir.path().join("badness.toml"), DECLARES_VERBATIM).unwrap();

    let output = lint(dir.path(), &["--fix", "doc.tex"], None);

    assert!(output.status.success());
    assert_eq!(
        std::fs::read_to_string(&doc).unwrap(),
        IN_MYCODE,
        "`\\dots` must not be spliced into a protected body"
    );
}

#[test]
fn lint_resolves_lstinputlisting_label() {
    let dir = repo_dir();
    let doc = r"\documentclass{article}
\usepackage{listings}
\begin{document}
\lstinputlisting[label={lst:a}]{test.py}
\ref{lst:a}
\end{document}
";
    std::fs::write(dir.path().join("doc.tex"), doc).unwrap();
    std::fs::write(dir.path().join("test.py"), "print(1)\n").unwrap();

    let output = lint(dir.path(), &["--no-config", "--output=json", "."], None);
    assert_eq!(
        output.stdout,
        b"[]\n",
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(output.status.success());
}

#[test]
fn lint_recognizes_cleveref_label_and_page_references() {
    let dir = repo_dir();
    for name in ["labelcref", "Cpageref", "labelcpageref"] {
        let doc = format!(
            "\\documentclass{{article}}\n\\usepackage{{cleveref}}\n\\begin{{document}}\n\\section{{A}}\\label{{sec:a}}\nSee~\\{name}{{sec:a}} and~\\{name}{{sec:typo}}.\n\\end{{document}}\n"
        );
        std::fs::write(dir.path().join("rep.tex"), doc).unwrap();
        let output = lint(
            dir.path(),
            &["--no-config", "--output=json", "rep.tex"],
            None,
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(findings.len(), 1, "\\{name}: {findings:?}");
        assert_eq!(findings[0]["rule"], "undefined-ref");
        assert_eq!(
            findings[0]["message"],
            "reference to undefined label `sec:typo`"
        );
    }
}

#[test]
fn lint_honors_declared_reference_commands() {
    let dir = repo_dir();
    let doc = "\\documentclass{article}\n\\begin{document}\n\\label{a}\\label{b}\\eqrefs{a,b}\n\\end{document}\n";
    std::fs::write(dir.path().join("doc.tex"), doc).unwrap();

    let blind = lint(dir.path(), &["--output=json", "doc.tex"], None);
    let blind_json: serde_json::Value =
        serde_json::from_slice(&blind.stdout).expect("stdout is JSON");
    assert_eq!(
        blind_json
            .as_array()
            .expect("array")
            .iter()
            .filter(|finding| finding["rule"] == "unreferenced-label")
            .count(),
        2,
        "{}",
        String::from_utf8_lossy(&blind.stdout)
    );

    std::fs::write(
        dir.path().join("badness.toml"),
        "[commands.eqrefs]\nlike = 'cref'\n",
    )
    .unwrap();
    let declared = lint(dir.path(), &["--output=json", "doc.tex"], None);
    assert!(
        declared.status.success(),
        "{}",
        String::from_utf8_lossy(&declared.stdout)
    );
    assert_eq!(String::from_utf8(declared.stdout).unwrap().trim(), "[]");
}

#[test]
fn lint_infers_equation_range_across_includes() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\input{first}\\input{last}\nSee \\eqref{A}--\\eqref{D}.\n\\end{document}\n",
    ).unwrap();
    std::fs::write(
        dir.path().join("first.tex"),
        "\\begin{align}a&=1\\label{A}\\\\\nb&=2\\label{B}\\end{align}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("last.tex"),
        "\\begin{gather}c=3\\label{C}\\\\\nd=4\\label{D}\\end{gather}\n",
    )
    .unwrap();

    let output = lint(
        dir.path(),
        &[
            "--output=json",
            "--select",
            "unreferenced-label",
            "main.tex",
            "first.tex",
            "last.tex",
        ],
        None,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "[]");
}

#[test]
fn lint_honors_declared_citation_commands() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("doc.tex"),
        "\\documentclass{article}\n\\addbibresource{refs.bib}\n\\begin{document}\n\\projectcite{missing}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{present, title = {Present}}\n",
    )
    .unwrap();

    let blind = lint(dir.path(), &["--output=json", "doc.tex", "refs.bib"], None);
    let blind_json: serde_json::Value =
        serde_json::from_slice(&blind.stdout).expect("stdout is JSON");
    assert!(
        blind_json
            .as_array()
            .expect("array")
            .iter()
            .all(|finding| finding["rule"] != "undefined-citation")
    );

    std::fs::write(
        dir.path().join("badness.toml"),
        "[commands.projectcite]\nlike = 'parencite'\n",
    )
    .unwrap();
    let declared = lint(dir.path(), &["--output=json", "doc.tex", "refs.bib"], None);
    let declared_json: serde_json::Value =
        serde_json::from_slice(&declared.stdout).expect("stdout is JSON");
    assert!(
        declared_json
            .as_array()
            .expect("array")
            .iter()
            .any(|finding| finding["rule"] == "undefined-citation"),
        "{}",
        String::from_utf8_lossy(&declared.stdout)
    );
}

#[test]
fn undefined_citation_resolves_bibinputs_bibliography() {
    let project = repo_dir();
    let bibliographies = TempDir::new().unwrap();
    std::fs::write(
        project.path().join("doc.tex"),
        "\\documentclass{article}\n\\bibliography{shared}\n\\begin{document}\n\\cite{present,missing}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        bibliographies.path().join("shared.bib"),
        "@article{present, title = {Present}}\n",
    )
    .unwrap();

    let output = lint_with_env(
        project.path(),
        &["--output=json", "doc.tex"],
        None,
        &[("BIBINPUTS", bibliographies.path())],
    );

    let findings: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let undefined: Vec<_> = findings
        .as_array()
        .expect("array")
        .iter()
        .filter(|finding| finding["rule"] == "undefined-citation")
        .collect();
    assert_eq!(
        undefined.len(),
        1,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        undefined[0]["message"]
            .as_str()
            .unwrap()
            .contains("missing")
    );
}

#[cfg(unix)]
#[test]
fn undefined_citation_follows_symlinked_bibliography() {
    use std::os::unix::fs::symlink;

    let project = repo_dir();
    let bibliography = TempDir::new().unwrap();
    std::fs::write(
        project.path().join("doc.tex"),
        "\\documentclass{article}\n\\addbibresource{shared.bib}\n\\begin{document}\n\\cite{present,missing}\n\\end{document}\n",
    )
    .unwrap();
    let target = bibliography.path().join("shared.bib");
    std::fs::write(&target, "@article{present, title = {Present}}\n").unwrap();
    symlink(&target, project.path().join("shared.bib")).unwrap();

    let output = lint(project.path(), &["--output=json", "."], None);

    let findings: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let undefined: Vec<_> = findings
        .as_array()
        .expect("array")
        .iter()
        .filter(|finding| finding["rule"] == "undefined-citation")
        .collect();
    assert_eq!(
        undefined.len(),
        1,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        undefined[0]["message"]
            .as_str()
            .unwrap()
            .contains("missing")
    );
}

#[test]
fn expl3_braced_n_argument_is_opt_in_and_suppressible() {
    let dir = repo_dir();
    let file = dir.path().join("demo.tex");
    let source = "\\ExplSyntaxOn\n\\tl_clear:N { \\l_tmpa_tl }\n\\ExplSyntaxOff\n";
    let rule = "expl3-braced-n-argument";
    std::fs::write(&file, source).unwrap();

    let default = lint(dir.path(), &["--output=json", "demo.tex"], None);
    assert!(default.status.success());
    assert_eq!(default.stdout, b"[]\n");

    let args = ["--output=json", "--extend-select", rule, "demo.tex"];
    let selected = lint(dir.path(), &args, None);
    assert_eq!(selected.status.code(), Some(1));
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&selected.stdout).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["rule"], rule);

    std::fs::write(
        file,
        source.replace(
            "\\tl_clear:N",
            &format!("% badness-lint skip {rule}\n\\tl_clear:N"),
        ),
    )
    .unwrap();
    let suppressed = lint(dir.path(), &args, None);
    assert!(suppressed.status.success());
    assert_eq!(suppressed.stdout, b"[]\n");
}

#[test]
fn lint_uses_separate_scopes_for_documents_with_shared_inputs() {
    let dir = repo_dir();
    for (file, source) in [
        (
            "a.tex",
            "\\documentclass{article}\n\\input{shared}\n\\begin{document}\n\\label{a}\\ref{b}\\ref{common}\n\\end{document}\n",
        ),
        (
            "b.tex",
            "\\documentclass{article}\n\\input{shared}\n\\begin{document}\n\\label{b}\\ref{a}\\ref{common}\n\\end{document}\n",
        ),
        ("shared.tex", "\\input{nested}\n"),
        ("nested.tex", "\\label{common}\n"),
    ] {
        std::fs::write(dir.path().join(file), source).unwrap();
    }
    for paths in [
        vec!["."],
        vec![dir.path().to_str().unwrap()],
        vec!["a.tex", "./b.tex", "shared.tex", "./nested.tex"],
    ] {
        let mut args = vec!["--no-config", "--output=json"];
        args.extend(paths);
        let output = lint(dir.path(), &args, None);
        assert_eq!(output.status.code(), Some(1));
        let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(findings.len(), 4, "{findings:?}");
        for (file, missing) in [("a.tex", "b"), ("b.tex", "a")] {
            assert!(findings.iter().any(|finding| {
                finding["path"].as_str().unwrap().ends_with(file)
                    && finding["rule"] == "undefined-ref"
                    && finding["message"]
                        .as_str()
                        .unwrap()
                        .ends_with(&format!("\x60{missing}\x60"))
            }));
            assert!(findings.iter().any(|finding| {
                finding["path"].as_str().unwrap().ends_with(file)
                    && finding["rule"] == "unreferenced-label"
            }));
        }
    }

    std::fs::write(dir.path().join("b.tex"),
        "\\documentclass{article}\n\\input{shared}\n\\input{missing.tikz}\n\\begin{document}\n\\label{b}\\ref{a}\n\\end{document}\n",
    ).unwrap();
    let output = lint(dir.path(), &["--no-config", "--output=json", "."], None);
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(
        findings
            .iter()
            .all(|finding| Path::new(finding["path"].as_str().unwrap()) == Path::new("./a.tex"))
    );
}

#[test]
fn lint_resolves_labels_in_tikz_and_pgf_inputs() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("image.PGF"),
        b"PGF\x76\x10\x00\x00\x00\x01\x00\x00\x00\x01\x00\x00\x00\xff",
    )
    .unwrap();
    for (file, source) in [
        (
            "main.tex",
            "\\documentclass{article}\n\\usepackage{tikz}\n\\begin{document}\n\
             \\input{figure.tikz}\n\\input{plot.pgf}\n\
             See~\\ref{fig:figure}, also~\\ref{fig:plot}, and~\\ref{sec:missing}.\n\\end{document}\n",
        ),
        ("figure.tikz", "\\label{fig:figure}\n"),
        ("plot.pgf", "PGF figure.\\label{fig:plot}\n"),
    ] {
        std::fs::write(dir.path().join(file), source).unwrap();
    }

    for paths in [vec!["."], vec!["main.tex", "figure.tikz", "plot.pgf"]] {
        let mut args = vec!["--no-config", "--output=json"];
        args.extend(paths);
        let output = lint(dir.path(), &args, None);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0]["rule"], "undefined-ref");
        assert_eq!(
            findings[0]["message"],
            "reference to undefined label `sec:missing`"
        );
    }
}

#[test]
fn lint_prefers_tex_suffix_for_dotted_figure_inputs() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("figure.tikz"), "Literal.\n").unwrap();
    std::fs::write(dir.path().join("figure.tikz.tex"), "\\label{fig:tex}\n").unwrap();
    for command in ["input", "include"] {
        std::fs::write(
            dir.path().join("main.tex"),
            format!(
                "\\documentclass{{article}}\n\\begin{{document}}\n\\{command}{{figure.tikz}}\nSee~\\ref{{fig:tex}}.\n\\end{{document}}\n"
            ),
        )
        .unwrap();
        let output = lint(dir.path(), &["--no-config", "--output=json", "."], None);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"[]\n");
    }
}

#[test]
fn lint_fix_deduplicates_relative_and_absolute_inputs() {
    let dir = repo_dir();
    let root = dir.path().join("a.tex");
    std::fs::write(
        &root,
        "\\documentclass{article}\n\\input{shared}\n\\ref{missing}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("shared.tex"), FIXABLE).unwrap();
    let output = lint(
        dir.path(),
        &[
            "--no-config",
            "--fix",
            "--output=json",
            ".",
            root.to_str().unwrap(),
            "shared.tex",
        ],
        None,
    );
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0]["rule"], "undefined-ref");
    assert!(
        std::fs::read_to_string(dir.path().join("shared.tex"))
            .unwrap()
            .contains("\\dots")
    );
}

#[test]
fn lint_shared_fragments_require_all_documents_to_agree() {
    let dir = repo_dir();
    for (file, source) in [
        (
            "a.tex",
            "\\documentclass{article}\n\\input{shared}\n\\label{a}\\ref{a}\\ref{used}\n\\bibliography{local}\n\\cite{sibling}\n",
        ),
        (
            "b.tex",
            "\\documentclass{article}\n\\input{shared}\n\\bibliography{sibling}\\nocite{*}\n",
        ),
        (
            "shared.tex",
            "\\ref{a}\\ref{never}\\label{used}\\label{unused}\\cite{missing}\n",
        ),
        (
            "local.bib",
            "@book{local, title={Local}, author={Jane Smith}, year={2025}}\n",
        ),
        (
            "sibling.bib",
            "@book{sibling, title={Sibling}, author={Jane Smith}, year={2025}}\n",
        ),
    ] {
        std::fs::write(dir.path().join(file), source).unwrap();
    }
    let output = lint(dir.path(), &["--no-config", "--output=json", "."], None);
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    let actual: Vec<_> = findings
        .iter()
        .map(|finding| {
            (
                Path::new(finding["path"].as_str().unwrap()),
                finding["rule"].as_str().unwrap(),
                finding["message"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            (
                Path::new("./a.tex"),
                "undefined-citation",
                "citation of undefined key \x60sibling\x60"
            ),
            (
                Path::new("./shared.tex"),
                "undefined-ref",
                "reference to undefined label \x60never\x60"
            ),
            (
                Path::new("./shared.tex"),
                "unreferenced-label",
                "label \x60unused\x60 is never referenced"
            ),
        ]
    );
}

#[cfg(unix)]
#[test]
fn lint_keeps_distinct_inputs_through_symlinked_parents() {
    let dir = repo_dir();
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir(other.path().join("child")).unwrap();
    std::os::unix::fs::symlink(other.path().join("child"), dir.path().join("link")).unwrap();
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(other.path(), &alias).unwrap();
    std::fs::write(dir.path().join("a.tex"), CLEAN).unwrap();
    std::fs::write(
        other.path().join("a.tex"),
        "\\documentclass{article}\n\\input{part}\n\\ref{missing}\n",
    )
    .unwrap();
    std::fs::write(other.path().join("part.tex"), CLEAN).unwrap();
    let output = lint(
        dir.path(),
        &[
            "--no-config",
            "--output=json",
            "a.tex",
            "link/../a.tex",
            alias.join("part.tex").to_str().unwrap(),
        ],
        None,
    );
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0]["path"], "link/../a.tex");
    assert_eq!(findings[0]["rule"], "undefined-ref");
}

#[test]
fn lint_keeps_absence_diagnostics_when_a_wrapper_loads_a_complete_document() {
    let dir = repo_dir();
    std::fs::write(
        dir.path().join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\label{unused}\\ref{missing}\\cite{missing}\n\\end{document}\n",
    ).unwrap();
    std::fs::write(
        dir.path().join("draft.tex"),
        "\\PassOptionsToClass{twocolumn}{article}\n\\input{main}\n",
    )
    .unwrap();
    let output = lint(dir.path(), &["--no-config", "--output=json", "."], None);
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        findings
            .iter()
            .map(|finding| finding["rule"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["unreferenced-label", "undefined-ref", "undefined-citation"],
    );
}

#[cfg(unix)]
#[test]
fn lint_resolves_literal_includes_through_symlinked_parents() {
    let dir = repo_dir();
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir(other.path().join("child")).unwrap();
    std::os::unix::fs::symlink(other.path().join("child"), dir.path().join("link")).unwrap();
    std::fs::write(
        dir.path().join("main.tex"),
        "\\documentclass{article}\n\\input{link/../part}\n\\ref{actual}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("part.tex"), "\\label{local}\n").unwrap();
    std::fs::write(other.path().join("part.tex"), "\\label{actual}\n").unwrap();

    let output = lint(
        dir.path(),
        &[
            "--no-config",
            "--output=json",
            "main.tex",
            "part.tex",
            other.path().join("part.tex").to_str().unwrap(),
        ],
        None,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::json!([])
    );
}

#[test]
fn lint_duplicate_from_rootless_wrapper_has_no_empty_scope_suffix() {
    let dir = repo_dir();
    for (name, source) in [
        ("main.tex", "\\documentclass{article}\n\\input{shared}\n"),
        ("shared.tex", "\\label{key}\n"),
        ("wrapper.tex", "\\input{shared}\n\\label{key}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let output = lint(
        dir.path(),
        &[
            "--no-config",
            "--output=json",
            "--select",
            "duplicate-label",
            "main.tex",
            "shared.tex",
            "wrapper.tex",
        ],
        None,
    );
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    let shared = findings
        .iter()
        .find(|finding| finding["path"] == "shared.tex")
        .unwrap();
    assert_eq!(
        shared["message"],
        "label \x60key\x60 is also defined in \x60wrapper.tex\x60"
    );
}

#[test]
fn lint_duplicate_scope_suffix_requires_all_listed_definitions_in_the_scope() {
    let dir = repo_dir();
    for (name, source) in [
        (
            "main.tex",
            "\\documentclass{article}\n\\input{shared}\n\\label{key}\n",
        ),
        ("shared.tex", "\\label{key}\n"),
        ("wrapper.tex", "\\input{shared}\n\\label{key}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let output = lint(
        dir.path(),
        &[
            "--no-config",
            "--output=json",
            "--select",
            "duplicate-label",
            "main.tex",
            "shared.tex",
            "wrapper.tex",
        ],
        None,
    );
    let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    let shared = findings
        .iter()
        .find(|finding| finding["path"] == "shared.tex")
        .unwrap();
    assert_eq!(
        shared["message"],
        "label \x60key\x60 is also defined in \x60main.tex\x60, \x60wrapper.tex\x60"
    );
}
