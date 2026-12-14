//! Exercise config discovery with the real CLI and temporary repositories.
//! A `.git` entry keeps discovery from picking up an ancestor's config.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

const LONG_LINE: &str = "aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp\n";

fn repo_dir() -> TempDir {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    dir
}

fn format_stdin(dir: &Path, env_config: Option<&str>, extra_args: &[&str]) -> Output {
    let input_path = dir.join("stdin.tex");
    std::fs::write(&input_path, LONG_LINE).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_badness"));
    cmd.arg("format")
        .args(extra_args)
        .current_dir(dir)
        .env_remove("BADNESS_CONFIG")
        .stdin(Stdio::from(std::fs::File::open(input_path).unwrap()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(value) = env_config {
        cmd.env("BADNESS_CONFIG", value);
    }
    cmd.output().expect("run badness")
}

fn max_line_width(stdout: &[u8]) -> usize {
    String::from_utf8_lossy(stdout)
        .lines()
        .map(|line| line.len())
        .max()
        .unwrap_or(0)
}

#[test]
fn env_config_applies_when_no_project_config() {
    let dir = repo_dir();
    let config = dir.path().join("elsewhere").join("badness.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "[format]\nline-width = 20\n").unwrap();

    let output = format_stdin(dir.path(), Some(config.to_str().unwrap()), &[]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(max_line_width(&output.stdout) <= 20);
}

#[test]
fn project_config_beats_env_config() {
    let dir = repo_dir();
    let env_config = dir.path().join("elsewhere").join("badness.toml");
    std::fs::create_dir_all(env_config.parent().unwrap()).unwrap();
    std::fs::write(&env_config, "[format]\nline-width = 60\n").unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[format]\nline-width = 25\n",
    )
    .unwrap();

    let output = format_stdin(dir.path(), Some(env_config.to_str().unwrap()), &[]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(max_line_width(&output.stdout) <= 25);
}

#[test]
fn dangling_env_config_is_a_hard_error() {
    let dir = repo_dir();
    let missing = dir.path().join("nowhere").join("badness.toml");

    let output = format_stdin(dir.path(), Some(missing.to_str().unwrap()), &[]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("badness:"), "stderr: {stderr}");
}

#[test]
fn no_config_flag_skips_env_config() {
    let dir = repo_dir();
    let missing = dir.path().join("nowhere").join("badness.toml");

    let output = format_stdin(
        dir.path(),
        Some(missing.to_str().unwrap()),
        &["--no-config"],
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn empty_env_config_counts_as_unset() {
    let dir = repo_dir();

    // An empty value must not be treated as a (dangling) path.
    let output = format_stdin(dir.path(), Some(""), &[]);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// The parse command must honor global config flags so its CST matches
// the tree used by the formatter and linter.

/// A declaration that visibly changes the tree: `\bea ... \eea` becomes an
/// `ENVIRONMENT` instead of two plain commands.
const ALIAS_CONFIG: &str = "[environments.eqnarray]\nbegin = ['\\bea']\nend = ['\\eea']\n";
const ALIAS_DOC: &str = "\\bea a = b \\eea\n";

fn parse_doc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_badness"))
        .arg("parse")
        .args(args)
        .arg("doc.tex")
        .current_dir(dir)
        .env_remove("BADNESS_CONFIG")
        .output()
        .expect("run badness")
}

/// The baseline the two flag tests below are measured against.
#[test]
fn parse_honors_a_discovered_declaration() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("badness.toml"), ALIAS_CONFIG).unwrap();
    std::fs::write(dir.path().join("doc.tex"), ALIAS_DOC).unwrap();

    let output = parse_doc(dir.path(), &[]);

    assert!(output.status.success(), "{output:?}");
    let tree = String::from_utf8(output.stdout).unwrap();
    assert!(tree.contains("ENVIRONMENT"), "got:\n{tree}");
}

#[test]
fn parse_honors_no_config() {
    let dir = repo_dir();
    std::fs::write(dir.path().join("badness.toml"), ALIAS_CONFIG).unwrap();
    std::fs::write(dir.path().join("doc.tex"), ALIAS_DOC).unwrap();

    let output = parse_doc(dir.path(), &["--no-config"]);

    assert!(output.status.success(), "{output:?}");
    let tree = String::from_utf8(output.stdout).unwrap();
    assert!(
        !tree.contains("ENVIRONMENT"),
        "`--no-config` must reach `parse` too, got:\n{tree}"
    );
}

#[test]
fn parse_honors_an_explicit_config_path() {
    let dir = repo_dir();
    // The declaration lives *outside* the ancestor walk, so only `--config`
    // being honored can bring it in.
    let elsewhere = repo_dir();
    let config = elsewhere.path().join("badness.toml");
    std::fs::write(&config, ALIAS_CONFIG).unwrap();
    std::fs::write(dir.path().join("doc.tex"), ALIAS_DOC).unwrap();

    let output = parse_doc(dir.path(), &["--config", config.to_str().unwrap()]);

    assert!(output.status.success(), "{output:?}");
    let tree = String::from_utf8(output.stdout).unwrap();
    assert!(tree.contains("ENVIRONMENT"), "got:\n{tree}");
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_badness"))
        .args(args)
        .current_dir(dir)
        .env_remove("BADNESS_CONFIG")
        .stdin(Stdio::null())
        .output()
        .expect("run badness")
}

#[test]
fn format_uses_each_files_config_for_direct_inputs_and_walks() {
    let dir = repo_dir();
    let root = dir.path();
    std::fs::create_dir(root.join("chapters")).unwrap();
    std::fs::write(root.join("badness.toml"), "[format]\nindent-width = 2\n").unwrap();
    std::fs::write(
        root.join("chapters/badness.toml"),
        "[format]\nindent-width = 4\n",
    )
    .unwrap();
    let input = "\\begin{itemize}\n\\item Text.\n\\end{itemize}\n";

    for args in [
        &["format", "doc.tex", "chapters/doc.tex"][..],
        &["format", "."][..],
    ] {
        for path in ["doc.tex", "chapters/doc.tex"] {
            std::fs::write(root.join(path), input).unwrap();
        }
        let output = run(root, args);
        assert!(output.status.success(), "{output:?}");
        for (path, indent) in [("doc.tex", "  "), ("chapters/doc.tex", "    ")] {
            let expected = input.replace("\\item", &format!("{indent}\\item"));
            assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), expected);
        }
        let output = run(root, &["format", "--check", "."]);
        assert!(output.status.success(), "{output:?}");
    }

    let output = run(root, &["--config", "badness.toml", "format", "."]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read(root.join("doc.tex")).unwrap(),
        std::fs::read(root.join("chapters/doc.tex")).unwrap()
    );
    let output = run(root, &["format", "--check", "."]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let output = run(root, &["--no-config", "format", "--check", "."]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn directory_walks_use_local_excludes_and_prune_before_loading_nested_configs() {
    let dir = repo_dir();
    let root = dir.path();
    for path in ["chapters", "pruned"] {
        std::fs::create_dir(root.join(path)).unwrap();
    }
    std::fs::write(root.join("badness.toml"), "extend-exclude = ['/pruned/']\n").unwrap();
    std::fs::write(
        root.join("chapters/badness.toml"),
        "extend-exclude = ['/skip.tex']\n",
    )
    .unwrap();
    std::fs::write(root.join("pruned/badness.toml"), "[broken").unwrap();
    for path in ["chapters/keep.tex", "chapters/skip.tex", "pruned/doc.tex"] {
        std::fs::write(root.join(path), "Some   text.\n").unwrap();
    }

    let output = run(root, &["format", "."]);
    assert!(output.status.success(), "{output:?}");
    for (path, expected) in [
        ("chapters/keep.tex", "Some text.\n"),
        ("chapters/skip.tex", "Some   text.\n"),
        ("pruned/doc.tex", "Some   text.\n"),
    ] {
        assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), expected);
    }
    let output = run(
        root,
        &["format", "--check", "--force-exclude", "chapters/skip.tex"],
    );
    assert!(output.status.success(), "{output:?}");
    let output = run(root, &["format", "--check", "chapters/skip.tex"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn lint_selects_and_fixes_rules_per_file() {
    let dir = repo_dir();
    let root = dir.path();
    std::fs::create_dir(root.join("chapters")).unwrap();
    std::fs::write(root.join("badness.toml"), "[lint]\nselect = ['ellipsis']\n").unwrap();
    std::fs::write(root.join("chapters/badness.toml"), "[lint]\nselect = []\n").unwrap();
    for path in ["doc.tex", "chapters/doc.tex"] {
        std::fs::write(root.join(path), "Wait ... what\n").unwrap();
    }

    let output = run(root, &["lint", "--output=json", "."]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = findings.as_array().unwrap();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0]["rule"], "ellipsis");
    assert_eq!(
        root.join(findings[0]["path"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        root.join("doc.tex").canonicalize().unwrap()
    );

    let output = run(root, &["lint", "--fix", "doc.tex", "chapters/doc.tex"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("doc.tex")).unwrap(),
        "Wait \\dots what\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("chapters/doc.tex")).unwrap(),
        "Wait ... what\n"
    );
}

#[test]
fn lint_resolves_references_across_files_with_different_declarations() {
    let dir = repo_dir();
    let root = dir.path();
    std::fs::create_dir(root.join("chapters")).unwrap();
    std::fs::write(
        root.join("badness.toml"),
        "[lint]\nselect = ['unreferenced-label']\n",
    )
    .unwrap();
    std::fs::write(
        root.join("chapters/badness.toml"),
        "[lint]\nselect = ['undefined-ref']\n[commands.chapterref]\nlike = 'ref'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("doc.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\label{intro}\n\\input{chapters/refs}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("chapters/refs.tex"),
        "See \\chapterref{intro} and \\chapterref{missing}.\n",
    )
    .unwrap();

    let output = run(root, &["lint", "--output=json", "."]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = findings.as_array().unwrap();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0]["rule"], "undefined-ref");
    let start = findings[0]["start"].as_u64().unwrap() as usize;
    let end = findings[0]["end"].as_u64().unwrap() as usize;
    let content = std::fs::read_to_string(root.join("chapters/refs.tex")).unwrap();
    assert_eq!(&content[start..end], "\\chapterref{missing}");
}

#[test]
fn parse_uses_the_named_files_config() {
    let dir = repo_dir();
    let root = dir.path();
    std::fs::create_dir(root.join("chapters")).unwrap();
    std::fs::write(root.join("badness.toml"), "").unwrap();
    std::fs::write(root.join("chapters/badness.toml"), ALIAS_CONFIG).unwrap();
    std::fs::write(root.join("chapters/doc.tex"), ALIAS_DOC).unwrap();

    let output = run(root, &["parse", "chapters/doc.tex"]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("ENVIRONMENT"));
}

#[test]
fn format_stdin_uses_the_filename_for_config_discovery() {
    let dir = repo_dir();
    let root = dir.path();
    std::fs::create_dir(root.join("chapters")).unwrap();
    std::fs::write(root.join("badness.toml"), "[format]\nline-width = 20\n").unwrap();
    std::fs::write(
        root.join("chapters/badness.toml"),
        "[format]\nline-width = 100\n",
    )
    .unwrap();

    let bare = format_stdin(root, None, &[]);
    assert!(bare.status.success(), "{bare:?}");
    assert!(max_line_width(&bare.stdout) <= 20, "{bare:?}");

    for name in ["chapters/doc.tex", "chapters/unsaved/doc.tex"] {
        let named = format_stdin(root, None, &["--stdin-filepath", name]);
        assert!(named.status.success(), "{named:?}");
        assert_eq!(named.stdout, LONG_LINE.as_bytes());
    }

    let explicit = format_stdin(
        root,
        None,
        &[
            "--config",
            "badness.toml",
            "--stdin-filepath",
            "chapters/doc.tex",
        ],
    );
    assert!(explicit.status.success(), "{explicit:?}");
    assert_eq!(explicit.stdout, bare.stdout);
}

#[test]
fn lint_stdin_uses_the_filename_for_config_discovery() {
    let dir = repo_dir();
    let root = dir.path();
    std::fs::create_dir(root.join("chapters")).unwrap();
    std::fs::write(root.join("badness.toml"), "[lint]\nselect = []\n").unwrap();
    std::fs::write(
        root.join("chapters/badness.toml"),
        "[lint]\nselect = ['ellipsis']\n",
    )
    .unwrap();
    std::fs::write(root.join("input.tex"), "Wait ... what\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_badness"))
        .args([
            "lint",
            "--output=json",
            "--stdin-filepath",
            "chapters/unsaved.tex",
            "-",
        ])
        .current_dir(root)
        .env_remove("BADNESS_CONFIG")
        .stdin(std::fs::File::open(root.join("input.tex")).unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(findings[0]["rule"], "ellipsis");
    assert_eq!(findings[0]["path"], "<stdin>");
}
