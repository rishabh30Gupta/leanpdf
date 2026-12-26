// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `leanpdf` command line: options, output and the exit codes for bad input.
use std::path::PathBuf;
use std::process::{Command, Output};

fn leanpdf(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_leanpdf")).args(args).output().expect("run leanpdf")
}

fn leanpdf_env(args: &[&str], key: &str, value: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_leanpdf")).args(args).env(key, value).output().expect("run leanpdf")
}

/// A fresh directory for one test, holding `in.html` with the given HTML.
fn workdir(name: &str, html: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leanpdf-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("in.html"), html).unwrap();
    dir
}

fn s(p: &std::path::Path) -> &str {
    p.to_str().unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn help_and_version() {
    for flag in ["-h", "--help"] {
        let o = leanpdf(&[flag]);
        assert!(o.status.success());
        assert!(String::from_utf8_lossy(&o.stdout).contains("usage: leanpdf IN.html OUT.pdf"));
    }
    let o = leanpdf(&["--version"]);
    assert!(o.status.success());
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("leanpdf {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn renders_a_pdf_with_every_layout_option() {
    let dir = workdir("options", "<h1>Invoice</h1><p>Total <b>42.00</b></p>");
    let (input, out) = (dir.join("in.html"), dir.join("out.pdf"));
    let o = leanpdf(&[
        s(&input),
        s(&out),
        "--zoom",
        "1.25",
        "--page-size",
        "Letter",
        "--landscape",
        "--margin-mm",
        "15",
        "--compression",
        "0",
        "--pixel-snap",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stderr(&o).contains("bytes of PDF"));
    let pdf = std::fs::read(&out).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    // Letter turned sideways: 792 x 612 points
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("792") && text.contains("612"), "landscape Letter page size missing");
}

#[test]
fn dump_tree_prints_the_parsed_document() {
    let dir = workdir("dump", "<div><p>hello</p></div>");
    let out = dir.join("out.pdf");
    let o = leanpdf_env(&[s(&dir.join("in.html")), s(&out)], "DUMP_TREE", "1");
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(!out.exists(), "DUMP_TREE only prints the tree");
}

#[test]
fn render_errors_exit_with_1() {
    let dir = workdir("badimage", "<img src=x.png>");
    std::fs::write(dir.join("x.bin"), b"not a png").unwrap();
    let image = format!("x.png={}", s(&dir.join("x.bin")));
    let o = leanpdf(&[s(&dir.join("in.html")), s(&dir.join("out.pdf")), "--image", &image]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("x.png"));
}

#[test]
fn usage_errors_exit_with_2() {
    let dir = workdir("usage", "<p>x</p>");
    let (input, out) = (dir.join("in.html"), dir.join("out.pdf"));
    let (i, o) = (s(&input), s(&out));
    let missing = dir.join("missing.html");
    std::fs::write(dir.join("latin1.html"), b"caf\xe9").unwrap();
    let latin1 = dir.join("latin1.html");
    let unwritable = dir.join("no-such-dir").join("out.pdf");
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec![], "one input HTML file and one output PDF file"),
        (vec![i], "one input HTML file and one output PDF file"),
        (vec![i, o, "--frobnicate"], "unknown option --frobnicate"),
        (vec![i, o, "--zoom"], "--zoom needs a value"),
        (vec![i, o, "--zoom", "big"], "--zoom needs a number"),
        (vec![i, o, "--compression", "x"], "--compression needs 0-10"),
        (vec![i, o, "--margin-mm", "x"], "--margin-mm needs a number"),
        (vec![i, o, "--page-size", "B9"], "unknown page size"),
        (vec![i, o, "--image", "nofile"], "--image needs SRC=FILE"),
        (vec![i, o, "--font", s(&missing), s(&missing)], "cannot read"),
        (vec![s(&missing), o], "cannot read"),
        (vec![s(&latin1), o], "is not UTF-8 text"),
        (vec![i, s(&unwritable)], "cannot write"),
    ];
    for (args, message) in cases {
        let r = leanpdf(&args);
        assert_eq!(r.status.code(), Some(2), "{args:?}");
        let err = stderr(&r);
        assert!(err.contains(message), "{args:?}: {err}");
        assert!(err.contains("usage: leanpdf"), "{args:?}: usage is printed");
    }
}
