use std::fs;
use std::path::PathBuf;
use std::process::Command;

use tempfile::tempdir;

fn notepad_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_notepad"))
}

fn run_ok(cmd: &mut Command) -> String {
    let output = cmd.output().expect("無法執行 notepad 二進位檔");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "指令失敗：{stderr}");
    String::from_utf8(output.stdout).expect("stdout 應為合法 UTF-8")
}

#[test]
fn render_produces_standalone_html_with_codebox_mermaid_and_escaped_script() {
    let dir = tempdir().unwrap();
    let md_path = dir.path().join("note.md");
    let default_html_path = dir.path().join("note.html");

    let md = "\
---
title: 渲染測試
created: 2026-12-02T10:00:00+08:00
---

# 筆記標題

安全測試：<script>alert('xss')</script>

```rust
fn main() {
    println!(\"你好\");
}
```

```mermaid
graph TD
    A --> B
```
";
    fs::write(&md_path, md).unwrap();

    let mut cmd = notepad_cmd();
    cmd.arg("render").arg(&md_path);
    run_ok(&mut cmd);

    let html = fs::read_to_string(&default_html_path).expect("應該產生預設 .html 檔案");

    assert!(html.contains("data-theme=\"light\""));
    assert!(html.contains("<div class=\"codebox\" data-lang=\"rust\">"));
    assert!(html.contains("class=\"codebox-copy\""));
    assert!(html.contains("<pre class=\"mermaid\">"));
    assert!(!html.contains("<!--BODY-->"));
    assert!(!html.contains("/*THEME_VARS*/"));
    assert!(!html.contains("href=\"style.css\""));
    assert!(!html.contains("src=\"mermaid.min.js\""));
    assert!(!html.contains("Content-Security-Policy"));
    assert!(html.contains("<style id=\"preview-style\">"));
    assert!(html.contains("--bg:"));
    assert!(html.contains("setupCopyButtons"));
    assert!(html.contains("&lt;script&gt;alert('xss')&lt;/script&gt;"));
    assert!(!html.contains("<script>alert('xss')</script>"));
    assert!(!html.contains("title: 渲染測試"));
}

#[test]
fn render_dark_sets_dark_data_theme_and_supports_theme_and_resources_flags() {
    let dir = tempdir().unwrap();
    let md_path = dir.path().join("dark.md");
    let out_path = dir.path().join("custom.html");
    let resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources");

    fs::write(&md_path, "# 深色模式\n\n內文段落。\n").unwrap();

    let mut cmd = notepad_cmd();
    cmd.arg("render")
        .arg(&md_path)
        .arg("-o")
        .arg(&out_path)
        .arg("--theme")
        .arg("solarized")
        .arg("--dark")
        .arg("--resources")
        .arg(&resources_dir);
    run_ok(&mut cmd);

    let html = fs::read_to_string(&out_path).unwrap();
    assert!(html.contains("data-theme=\"dark\""));
    assert!(html.contains("--bg: #002b36;"));
    assert!(!html.contains("<!--BODY-->"));
    assert!(!html.contains("/*THEME_VARS*/"));
}

#[test]
fn stats_counts_chinese_chars_and_utf16_range() {
    let dir = tempdir().unwrap();
    let md_path = dir.path().join("stats.md");
    let md = "---\ntitle: 標題不計入\n---\n\n今天測試 🦀 Rust 核心。\n";
    fs::write(&md_path, md).unwrap();

    let mut full_cmd = notepad_cmd();
    full_cmd.arg("stats").arg(&md_path);
    let full_out = run_ok(&mut full_cmd);
    assert!(
        full_out.contains("total=7 cjk=6 words=1"),
        "got: {full_out}"
    );

    let start = "---\ntitle: 標題不計入\n---\n\n今天測試 🦀 "
        .encode_utf16()
        .count();
    let end = "---\ntitle: 標題不計入\n---\n\n今天測試 🦀 Rust 核心"
        .encode_utf16()
        .count();
    let mut range_cmd = notepad_cmd();
    range_cmd
        .arg("stats")
        .arg(&md_path)
        .arg(start.to_string())
        .arg(end.to_string());
    let ranged_out = run_ok(&mut range_cmd);
    assert_eq!(ranged_out.trim(), "total=3 cjk=2 words=1 chars=7");
}

#[test]
fn format_bold_round_trip_and_additional_commands() {
    let dir = tempdir().unwrap();
    let md_path = dir.path().join("fmt.md");
    let bolded_path = dir.path().join("fmt_bolded.md");
    let original = "你好 🦀 world\n";
    fs::write(&md_path, original).unwrap();

    let start = "你好 🦀 ".encode_utf16().count();
    let end = "你好 🦀 world".encode_utf16().count();
    assert_eq!(start, 6);
    assert_eq!(end, 11);

    let mut step1 = notepad_cmd();
    step1
        .arg("format")
        .arg(&md_path)
        .arg(start.to_string())
        .arg(end.to_string())
        .arg("bold");
    let bolded = run_ok(&mut step1);
    assert_eq!(bolded, "你好 🦀 **world**\n");

    fs::write(&bolded_path, &bolded).unwrap();
    let mut step2 = notepad_cmd();
    step2
        .arg("format")
        .arg(&bolded_path)
        .arg((start + 2).to_string())
        .arg((end + 2).to_string())
        .arg("bold");
    let restored = run_ok(&mut step2);
    assert_eq!(restored, original);

    let mut table_cmd = notepad_cmd();
    table_cmd
        .arg("format")
        .arg(&md_path)
        .arg("0")
        .arg("0")
        .arg("table")
        .arg("2x3");
    let table_out = run_ok(&mut table_cmd);
    assert!(table_out.contains("| Column 1 | Column 2 | Column 3 |"));

    let mut cb_cmd = notepad_cmd();
    cb_cmd
        .arg("format")
        .arg(&md_path)
        .arg(start.to_string())
        .arg(end.to_string())
        .arg("codeblock")
        .arg("rust");
    let cb_out = run_ok(&mut cb_cmd);
    assert!(cb_out.contains("```rust\nworld\n```"));
}

#[test]
fn highlight_chinese_and_emoji_prints_utf16_offsets() {
    let dir = tempdir().unwrap();
    let md_path = dir.path().join("hl.md");
    let md = "# 你好🦀\n\n這是 **粗體** 與 `code`\n\n```rust\nfn main() {}\n```\n";
    fs::write(&md_path, md).unwrap();

    let mut cmd = notepad_cmd();
    cmd.arg("highlight").arg(&md_path);
    let stdout = run_ok(&mut cmd);
    let lines: Vec<&str> = stdout.lines().collect();

    let heading_end = "# 你好🦀".encode_utf16().count();
    assert_eq!(heading_end, 6);
    assert!(lines.contains(&"0 6 heading(1)"), "stdout:\n{stdout}");
    assert!(lines.contains(&"0 1 syntax_marker"));

    let strong_start = "# 你好🦀\n\n這是 **".encode_utf16().count();
    let strong_end = "# 你好🦀\n\n這是 **粗體".encode_utf16().count();
    assert_eq!(strong_start, 13);
    assert_eq!(strong_end, 15);
    assert!(lines.contains(&"13 15 strong"), "stdout:\n{stdout}");

    let box_start = "# 你好🦀\n\n這是 **粗體** 與 `code`\n\n"
        .encode_utf16()
        .count();
    let box_end = "# 你好🦀\n\n這是 **粗體** 與 `code`\n\n```rust\nfn main() {}\n```"
        .encode_utf16()
        .count();
    assert_eq!(box_start, 28);
    assert_eq!(box_end, 52);

    let prefix = format!("codebox {box_start} {box_end} ");
    let meta = "lang=rust mermaid=false";
    let has_box = lines
        .iter()
        .any(|l| l.starts_with(&prefix) && l.contains(meta));
    assert!(has_box, "stdout:\n{stdout}");
}

#[test]
fn themes_lists_builtin_theme_names() {
    let mut cmd = notepad_cmd();
    cmd.arg("themes");
    let stdout = run_ok(&mut cmd);
    let names: Vec<&str> = stdout.lines().collect();
    assert_eq!(names, vec!["default", "nord", "solarized"]);
}

#[test]
fn exit_codes_distinguish_usage_and_runtime_errors() {
    let dir = tempdir().unwrap();
    let md_path = dir.path().join("err.md");
    fs::write(&md_path, "hello\n").unwrap();

    let usage_err = notepad_cmd().arg("render").output().unwrap();
    assert_eq!(usage_err.status.code(), Some(2));
    assert!(!usage_err.stderr.is_empty());

    let mut bad_cmd = notepad_cmd();
    bad_cmd.args(["format", md_path.to_str().unwrap(), "0", "1", "bogus"]);
    let bad_out = bad_cmd.output().unwrap();
    assert_eq!(bad_out.status.code(), Some(2));
    assert!(!bad_out.stderr.is_empty());

    let mut missing_cmd = notepad_cmd();
    missing_cmd.arg("stats").arg(dir.path().join("missing.md"));
    let missing_out = missing_cmd.output().unwrap();
    assert_eq!(missing_out.status.code(), Some(1));
    assert!(!missing_out.stderr.is_empty());

    let mut theme_cmd = notepad_cmd();
    theme_cmd
        .arg("render")
        .arg(&md_path)
        .arg("--theme")
        .arg("nonexistent-theme");
    let theme_out = theme_cmd.output().unwrap();
    assert_eq!(theme_out.status.code(), Some(1));
    assert!(!theme_out.stderr.is_empty());
}

#[test]
fn standalone_images_use_the_source_vault_even_with_a_different_output_directory() {
    let dir = tempdir().unwrap();
    let vault = dir.path().join("my notes #中");
    fs::create_dir_all(vault.join(".notepad")).unwrap();
    fs::create_dir_all(vault.join("folder")).unwrap();
    fs::create_dir_all(vault.join("assets")).unwrap();
    fs::write(vault.join("assets/image.png"), b"image fixture").unwrap();
    let input = vault.join("folder/note.md");
    fs::write(&input, "![image](assets/image.png)").unwrap();
    let output = dir.path().join("preview.html");
    run_ok(
        notepad_cmd()
            .arg("render")
            .arg(&input)
            .arg("-o")
            .arg(&output),
    );
    let html = fs::read_to_string(output).unwrap();
    assert!(html.contains("src=\"file:"));
    assert!(html.contains("my%20notes%20%23%E4%B8%AD/assets/image.png"));
    assert!(!html.contains("vault://"));
    assert!(!html.contains("folder/assets"));
}

#[test]
fn formatted_backticks_render_as_one_code_span_or_block() {
    use notepad_format::{apply, utf16_to_utf8, Command};
    for (text, command, expected) in [
        ("a`b", Command::InlineCode, "<code>a`b</code>"),
        ("`", Command::InlineCode, "<code>`</code>"),
        (" a`b ", Command::InlineCode, "<code> a`b </code>"),
        (
            "before\n```\nafter",
            Command::CodeBlock {
                lang: String::new(),
            },
            "before\n```\nafter",
        ),
    ] {
        let edit = apply(text, 0..text.encode_utf16().count() as u32, command);
        let mut formatted = text.to_owned();
        formatted.replace_range(
            utf16_to_utf8(text, edit.range.start)..utf16_to_utf8(text, edit.range.end),
            &edit.new_text,
        );
        let html = notepad_markdown::render(&formatted, &Default::default());
        assert!(html.contains(expected), "{html}");
        assert_eq!(html.matches("<code>").count(), 1);
    }
}
