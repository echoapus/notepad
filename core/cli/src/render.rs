//! B｜編輯與渲染：CLI 子指令（render、highlight、stats、format、themes）。

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use notepad_format::{Command as FormatCommand, Edit};
use notepad_highlight::{CodeStyle, StyleKind};
use notepad_markdown::RenderOptions;
use notepad_theme::{Appearance, Theme, ThemeRegistry};

pub const USAGE: &str = "\
  render <file.md> [-o out.html] [--theme <name>] [--dark] [--resources <dir>]
  highlight <file.md> [--theme <name>] [--dark]
  stats <file.md> [start end]
  format <file.md> <start> <end> <command> [arg]
  themes [--resources <dir>]";

const RENDER_USAGE: &str =
    "用法：notepad render <file.md> [-o out.html] [--theme <name>] [--dark] [--resources <dir>]";

const STANDALONE_CSP_COMMENT: &str = "<!-- Standalone CLI export for local viewing: CSP meta removed so inlined style.css and mermaid.min.js can run directly in a browser. -->";

#[derive(Debug)]
enum CliError {
    Usage(String),
    Runtime(String),
}

impl CliError {
    fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) => 2,
            Self::Runtime(_) => 1,
        }
    }

    fn message(&self) -> &str {
        match self {
            Self::Usage(msg) | Self::Runtime(msg) => msg,
        }
    }
}

pub fn run(args: &[String]) -> Option<i32> {
    let cmd = args.first()?.as_str();
    let rest = &args[1..];
    let result = match cmd {
        "render" => cmd_render(rest),
        "highlight" => cmd_highlight(rest),
        "stats" => cmd_stats(rest),
        "format" => cmd_format(rest),
        "themes" => cmd_themes(rest),
        _ => return None,
    };
    match result {
        Ok(()) => Some(0),
        Err(err) => {
            eprintln!("error: {}", err.message());
            Some(err.exit_code())
        }
    }
}

struct RenderArgs {
    input: PathBuf,
    output: Option<PathBuf>,
    theme: String,
    dark: bool,
    resources: Option<PathBuf>,
}

fn parse_render_args(args: &[String]) -> Result<RenderArgs, CliError> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut theme = "default".to_string();
    let mut dark = false;
    let mut resources: Option<PathBuf> = None;
    let mut positional_only = false;
    let mut i = 0usize;

    while i < args.len() {
        let arg = args[i].as_str();
        if !positional_only {
            if arg == "--" {
                positional_only = true;
                i += 1;
                continue;
            }
            if arg == "-o" || arg == "--output" {
                let Some(val) = args.get(i + 1) else {
                    return Err(CliError::Usage(format!("{arg} 需要指定輸出檔案路徑")));
                };
                output = Some(PathBuf::from(val));
                i += 2;
                continue;
            }
            if let Some(val) = arg.strip_prefix("--output=") {
                if val.is_empty() {
                    return Err(CliError::Usage("--output 需要指定輸出檔案路徑".to_string()));
                }
                output = Some(PathBuf::from(val));
                i += 1;
                continue;
            }
            if arg == "--theme" {
                let Some(val) = args.get(i + 1) else {
                    return Err(CliError::Usage("--theme 需要指定主題名稱".to_string()));
                };
                theme = val.clone();
                i += 2;
                continue;
            }
            if let Some(val) = arg.strip_prefix("--theme=") {
                if val.is_empty() {
                    return Err(CliError::Usage("--theme 需要指定主題名稱".to_string()));
                }
                theme = val.to_string();
                i += 1;
                continue;
            }
            if arg == "--dark" {
                dark = true;
                i += 1;
                continue;
            }
            if arg == "--resources" {
                let Some(val) = args.get(i + 1) else {
                    return Err(CliError::Usage(
                        "--resources 需要指定資料夾路徑".to_string(),
                    ));
                };
                resources = Some(PathBuf::from(val));
                i += 2;
                continue;
            }
            if let Some(val) = arg.strip_prefix("--resources=") {
                if val.is_empty() {
                    return Err(CliError::Usage(
                        "--resources 需要指定資料夾路徑".to_string(),
                    ));
                }
                resources = Some(PathBuf::from(val));
                i += 1;
                continue;
            }
            if arg.starts_with('-') {
                return Err(CliError::Usage(format!("未知選項：{arg}")));
            }
        }

        if input.is_some() {
            return Err(CliError::Usage(format!("多餘的參數：{arg}")));
        }
        input = Some(PathBuf::from(arg));
        i += 1;
    }

    let Some(input) = input else {
        return Err(CliError::Usage(RENDER_USAGE.to_string()));
    };

    Ok(RenderArgs {
        input,
        output,
        theme,
        dark,
        resources,
    })
}

fn local_asset_base(input: &Path) -> Result<String, CliError> {
    let input = input
        .canonicalize()
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    let parent = input.parent().expect("absolute file path");
    let root = parent
        .ancestors()
        .find(|dir| dir.join(".notepad").is_dir())
        .unwrap_or(parent);
    let path = root
        .to_str()
        .ok_or_else(|| CliError::Runtime("圖片路徑不是 UTF-8".into()))?;
    let path = if cfg!(windows) {
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        let path = path
            .strip_prefix(r"UNC\")
            .map_or_else(|| path.to_owned(), |rest| format!("//{rest}"));
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let mut url = if path.starts_with("//") {
        "file:".to_owned()
    } else if path.starts_with('/') {
        "file://".to_owned()
    } else {
        "file:///".to_owned()
    };
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            url.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(url, "%{byte:02X}").expect("write to String");
        }
    }
    if !url.ends_with('/') {
        url.push('/');
    }
    Ok(url)
}

fn cmd_render(args: &[String]) -> Result<(), CliError> {
    let parsed = parse_render_args(args)?;
    let resources_dir = match parsed.resources {
        Some(dir) => dir,
        None => match find_resources_dir() {
            Some(dir) => dir,
            None => {
                let msg = "找不到 resources/ 資料夾（請使用 --resources <dir> 指定）";
                return Err(CliError::Runtime(msg.to_string()));
            }
        },
    };

    let markdown = read_text_file(&parsed.input)?;
    let template = read_text_file(&resources_dir.join("preview.html"))?;
    let style_css = read_text_file(&resources_dir.join("style.css"))?;
    let mermaid_js = read_text_file(&resources_dir.join("mermaid.min.js"))?;

    let appearance = if parsed.dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let custom_registry = load_theme_registry(Some(&resources_dir))?;
    let theme = resolve_theme(&parsed.theme, appearance, custom_registry.as_ref())?;

    let render_theme = if notepad_theme::get(&theme.id, theme.appearance).is_some() {
        theme.id.clone()
    } else {
        theme.syntect_theme.clone()
    };
    let opts = RenderOptions {
        theme: render_theme,
        appearance: theme.appearance,
        asset_base_url: local_asset_base(&parsed.input)?,
    };
    let body_html = notepad_markdown::render(&markdown, &opts);
    let html = assemble_standalone_html(&template, &style_css, &mermaid_js, &theme, &body_html)?;

    let out_path = parsed
        .output
        .unwrap_or_else(|| parsed.input.with_extension("html"));
    fs::write(&out_path, html)
        .map_err(|e| CliError::Runtime(format!("無法寫入檔案 {}：{e}", out_path.display())))?;

    let stdout = io::stdout();
    let mut out = stdout.lock();
    writeln!(out, "{}", out_path.display()).map_err(write_err)
}

struct HighlightArgs {
    path: PathBuf,
    theme: String,
    dark: bool,
}

fn parse_highlight_args(args: &[String]) -> Result<HighlightArgs, CliError> {
    let mut path: Option<PathBuf> = None;
    let mut theme = "default".to_string();
    let mut dark = false;
    let mut positional_only = false;
    let mut i = 0usize;

    while i < args.len() {
        let arg = args[i].as_str();
        if !positional_only {
            if arg == "--" {
                positional_only = true;
                i += 1;
                continue;
            }
            if arg == "--theme" {
                let Some(val) = args.get(i + 1) else {
                    return Err(CliError::Usage("--theme 需要指定主題名稱".to_string()));
                };
                theme = val.clone();
                i += 2;
                continue;
            }
            if let Some(val) = arg.strip_prefix("--theme=") {
                if val.is_empty() {
                    return Err(CliError::Usage("--theme 需要指定主題名稱".to_string()));
                }
                theme = val.to_string();
                i += 1;
                continue;
            }
            if arg == "--dark" {
                dark = true;
                i += 1;
                continue;
            }
            if arg.starts_with('-') {
                return Err(CliError::Usage(format!("未知選項：{arg}")));
            }
        }

        if path.is_some() {
            return Err(CliError::Usage(format!("多餘的參數：{arg}")));
        }
        path = Some(PathBuf::from(arg));
        i += 1;
    }

    let Some(path) = path else {
        let msg = "用法：notepad highlight <file.md> [--theme <name>] [--dark]";
        return Err(CliError::Usage(msg.to_string()));
    };

    Ok(HighlightArgs { path, theme, dark })
}

fn cmd_highlight(args: &[String]) -> Result<(), CliError> {
    let parsed = parse_highlight_args(args)?;
    let content = read_text_file(&parsed.path)?;
    let appearance = if parsed.dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let theme = resolve_theme(&parsed.theme, appearance, None)?;
    let result = notepad_highlight::highlight(&content, &theme);

    let stdout = io::stdout();
    let mut out = stdout.lock();
    for span in &result.spans {
        let style = format_style(span.style);
        writeln!(out, "{} {} {style}", span.start, span.end).map_err(write_err)?;
    }
    for cb in &result.code_boxes {
        let lang = cb.language.as_deref().unwrap_or("-");
        writeln!(
            out,
            "codebox {} {} content={}..{} lang={} mermaid={}",
            cb.start, cb.end, cb.content_start, cb.content_end, lang, cb.is_mermaid
        )
        .map_err(write_err)?;
    }
    Ok(())
}

fn format_style(style: StyleKind) -> String {
    match style {
        StyleKind::Heading(level) => format!("heading({level})"),
        StyleKind::Strong => "strong".to_string(),
        StyleKind::Emphasis => "emphasis".to_string(),
        StyleKind::Strikethrough => "strikethrough".to_string(),
        StyleKind::InlineCode => "inline_code".to_string(),
        StyleKind::CodeBlock => "code_block".to_string(),
        StyleKind::CodeToken(cs) => format_code_style(cs),
        StyleKind::MermaidBlock => "mermaid_block".to_string(),
        StyleKind::LinkText => "link_text".to_string(),
        StyleKind::LinkUrl => "link_url".to_string(),
        StyleKind::ListMarker => "list_marker".to_string(),
        StyleKind::TaskMarker { checked } => {
            if checked {
                "task_marker(checked)".to_string()
            } else {
                "task_marker(unchecked)".to_string()
            }
        }
        StyleKind::Blockquote => "blockquote".to_string(),
        StyleKind::Table => "table".to_string(),
        StyleKind::TablePipe => "table_pipe".to_string(),
        StyleKind::FrontMatter => "front_matter".to_string(),
        StyleKind::HorizontalRule => "horizontal_rule".to_string(),
        StyleKind::SyntaxMarker => "syntax_marker".to_string(),
    }
}

fn format_code_style(style: CodeStyle) -> String {
    let mut s = format!("code_token({}", style.foreground.to_hex());
    if style.bold {
        s.push_str(",bold");
    }
    if style.italic {
        s.push_str(",italic");
    }
    if style.underline {
        s.push_str(",underline");
    }
    s.push(')');
    s
}

fn cmd_stats(args: &[String]) -> Result<(), CliError> {
    let (path, range) = match args {
        [file] => (Path::new(file), None),
        [file, start_str, end_str] => {
            let start = parse_usize(start_str, "起始 UTF-16 位置")?;
            let end = parse_usize(end_str, "結束 UTF-16 位置")?;
            (Path::new(file), Some((start, end)))
        }
        _ => {
            let msg = "用法：notepad stats <file.md> [start end]";
            return Err(CliError::Usage(msg.to_string()));
        }
    };

    let content = read_text_file(path)?;
    let stats = match range {
        Some((start, end)) => notepad_stats::count_range_utf16(&content, start, end),
        None => notepad_stats::count(&content),
    };

    let stdout = io::stdout();
    let mut out = stdout.lock();
    writeln!(
        out,
        "total={} cjk={} words={} chars={}",
        stats.total, stats.cjk_chars, stats.words, stats.chars
    )
    .map_err(write_err)
}

fn cmd_format(args: &[String]) -> Result<(), CliError> {
    if args.len() < 4 || args.len() > 5 {
        let msg = "用法：notepad format <file.md> <start> <end> <command> [arg]";
        return Err(CliError::Usage(msg.to_string()));
    }

    let path = Path::new(&args[0]);
    let start = parse_u32(&args[1], "起始 UTF-16 位置")?;
    let end = parse_u32(&args[2], "結束 UTF-16 位置")?;
    let cmd_name = args[3].as_str();
    let cmd_arg = args.get(4).map(String::as_str);

    let command = parse_format_command(cmd_name, cmd_arg)?;
    let content = read_text_file(path)?;
    let edit = notepad_format::apply(&content, start..end, command);
    let result = apply_edit(&content, &edit);

    let stdout = io::stdout();
    let mut out = stdout.lock();
    out.write_all(result.as_bytes()).map_err(write_err)
}

fn parse_format_command(name: &str, arg: Option<&str>) -> Result<FormatCommand, CliError> {
    let no_arg = |cmd: FormatCommand| -> Result<FormatCommand, CliError> {
        if let Some(extra) = arg {
            let msg = format!("格式指令 '{name}' 不接受額外參數：{extra}");
            return Err(CliError::Usage(msg));
        }
        Ok(cmd)
    };

    match name {
        "bold" => no_arg(FormatCommand::Bold),
        "italic" => no_arg(FormatCommand::Italic),
        "strike" => no_arg(FormatCommand::Strikethrough),
        "code" => no_arg(FormatCommand::InlineCode),
        "h0" => no_arg(FormatCommand::Heading(0)),
        "h1" => no_arg(FormatCommand::Heading(1)),
        "h2" => no_arg(FormatCommand::Heading(2)),
        "h3" => no_arg(FormatCommand::Heading(3)),
        "bullet" => no_arg(FormatCommand::BulletList),
        "number" => no_arg(FormatCommand::NumberedList),
        "task" => no_arg(FormatCommand::TaskList),
        "quote" => no_arg(FormatCommand::Quote),
        "link" => no_arg(FormatCommand::Link),
        "mermaid" => no_arg(FormatCommand::Mermaid),
        "table" => {
            let Some(spec) = arg else {
                let msg = "table 指令需要指定大小，例如：table 2x3";
                return Err(CliError::Usage(msg.to_string()));
            };
            let (rows, cols) = parse_table_size(spec)?;
            Ok(FormatCommand::Table { rows, cols })
        }
        "codeblock" => Ok(FormatCommand::CodeBlock {
            lang: arg.unwrap_or("").to_string(),
        }),
        _ => {
            let msg = format!(
                "未知格式指令 '{name}'（支援：bold, italic, strike, code, h0..h3, bullet, number, task, quote, link, table RxC, codeblock [LANG], mermaid）"
            );
            Err(CliError::Usage(msg))
        }
    }
}

fn parse_table_size(spec: &str) -> Result<(usize, usize), CliError> {
    let Some((r_str, c_str)) = spec.split_once(['x', 'X']) else {
        let msg = format!("無效的表格大小 '{spec}'（格式應為 RxC，例如 2x3）");
        return Err(CliError::Usage(msg));
    };
    let rows = parse_usize(r_str, "表格列數")?;
    let cols = parse_usize(c_str, "表格欄數")?;
    if rows == 0 || cols == 0 {
        let msg = format!("表格列數與欄數必須大於 0：'{spec}'");
        return Err(CliError::Usage(msg));
    }
    Ok((rows, cols))
}

fn apply_edit(text: &str, edit: &Edit) -> String {
    let start_byte = notepad_format::utf16_to_utf8(text, edit.range.start);
    let end_byte = notepad_format::utf16_to_utf8(text, edit.range.end);
    let removed = end_byte.saturating_sub(start_byte);
    let mut out = String::with_capacity(text.len().saturating_sub(removed) + edit.new_text.len());
    out.push_str(&text[..start_byte]);
    out.push_str(&edit.new_text);
    out.push_str(&text[end_byte..]);
    out
}

fn cmd_themes(args: &[String]) -> Result<(), CliError> {
    let mut resources: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--resources" {
            let Some(val) = args.get(i + 1) else {
                return Err(CliError::Usage(
                    "--resources 需要指定資料夾路徑".to_string(),
                ));
            };
            resources = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--resources=") {
            if val.is_empty() {
                return Err(CliError::Usage(
                    "--resources 需要指定資料夾路徑".to_string(),
                ));
            }
            resources = Some(PathBuf::from(val));
            i += 1;
        } else {
            let msg = format!("用法：notepad themes [--resources <dir>]（多餘參數：{arg}）");
            return Err(CliError::Usage(msg));
        }
    }

    let custom_registry = load_theme_registry(resources.as_deref())?;
    let families = match custom_registry.as_ref() {
        Some(reg) => reg.list_families(),
        None => notepad_theme::builtin_registry().list_families(),
    };

    let stdout = io::stdout();
    let mut out = stdout.lock();
    for name in families {
        writeln!(out, "{name}").map_err(write_err)?;
    }
    Ok(())
}

fn parse_usize(val: &str, label: &str) -> Result<usize, CliError> {
    val.parse()
        .map_err(|_| CliError::Usage(format!("無效的{label}：'{val}'")))
}

fn parse_u32(val: &str, label: &str) -> Result<u32, CliError> {
    val.parse()
        .map_err(|_| CliError::Usage(format!("無效的{label}：'{val}'")))
}

fn write_err(err: io::Error) -> CliError {
    CliError::Runtime(format!("寫入標準輸出失敗：{err}"))
}

fn read_text_file(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path)
        .map_err(|e| CliError::Runtime(format!("無法讀取檔案 {}：{e}", path.display())))
}

fn is_valid_resources_dir(dir: &Path) -> bool {
    dir.join("preview.html").is_file()
}

fn find_resources_dir_from(start: &Path) -> Option<PathBuf> {
    for ancestor in start.ancestors() {
        let candidate = ancestor.join("resources");
        if is_valid_resources_dir(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn find_resources_dir() -> Option<PathBuf> {
    let from_cwd = env::current_dir()
        .ok()
        .and_then(|d| find_resources_dir_from(&d));
    if from_cwd.is_some() {
        return from_cwd;
    }
    let exe = env::current_exe().ok()?;
    find_resources_dir_from(exe.parent()?)
}

fn load_theme_registry(resources_dir: Option<&Path>) -> Result<Option<ThemeRegistry>, CliError> {
    let Some(dir) = resources_dir else {
        return Ok(None);
    };
    let themes_dir = dir.join("themes");
    if !themes_dir.is_dir() {
        return Ok(None);
    }
    let registry = notepad_theme::load_from_dir(&themes_dir).map_err(|e| {
        CliError::Runtime(format!("無法載入主題資料夾 {}：{e}", themes_dir.display()))
    })?;
    if registry.list().is_empty() {
        Ok(None)
    } else {
        Ok(Some(registry))
    }
}

fn resolve_theme(
    name: &str,
    appearance: Appearance,
    custom_registry: Option<&ThemeRegistry>,
) -> Result<Theme, CliError> {
    if let Some(theme) = custom_registry.and_then(|reg| reg.get(name, appearance)) {
        return Ok(theme.clone());
    }
    if let Some(theme) = notepad_theme::get(name, appearance) {
        return Ok(theme.clone());
    }
    let msg = format!("找不到主題 '{name}'（請使用 `notepad themes` 查看可用主題）");
    Err(CliError::Runtime(msg))
}

fn assemble_standalone_html(
    template: &str,
    style_css: &str,
    mermaid_js: &str,
    theme: &Theme,
    body_html: &str,
) -> Result<String, CliError> {
    // 先替換模板標籤與佔位符，最後才置入使用者 Markdown 內容，避免內文干擾模板替換。
    let html = set_html_data_theme(template, theme.appearance.as_str())?;
    let html = remove_csp_meta(&html);
    let html = inline_stylesheet(&html, style_css)?;
    let theme_css = theme.to_css_variables();
    let html = replace_once(&html, "/*THEME_VARS*/", &theme_css)?;
    let html = inline_mermaid_script(&html, mermaid_js)?;
    replace_once(&html, "<!--BODY-->", body_html)
}

fn set_html_data_theme(html: &str, appearance: &str) -> Result<String, CliError> {
    let Some(tag_start) = find_ascii_case_insensitive(html, "<html") else {
        return Err(CliError::Runtime(
            "preview.html 缺少 <html> 標籤".to_string(),
        ));
    };
    let Some(rel_end) = html[tag_start..].find('>') else {
        let msg = "preview.html 的 <html> 標籤未正確關閉";
        return Err(CliError::Runtime(msg.to_string()));
    };
    let tag_end = tag_start + rel_end + 1;
    let open_tag = &html[tag_start..tag_end];

    let attr_pos = find_ascii_case_insensitive(open_tag, "data-theme=\"");
    let updated_tag = if let Some(attr_pos) = attr_pos {
        let val_start = attr_pos + "data-theme=\"".len();
        let Some(rel_quote) = open_tag[val_start..].find('"') else {
            let msg = "preview.html 的 data-theme 屬性格式不正確";
            return Err(CliError::Runtime(msg.to_string()));
        };
        let val_end = val_start + rel_quote;
        format!(
            "{}{}{}",
            &open_tag[..val_start],
            appearance,
            &open_tag[val_end..]
        )
    } else {
        let prefix = &open_tag[..open_tag.len() - 1];
        format!("{prefix} data-theme=\"{appearance}\">")
    };

    let mut out = String::with_capacity(html.len() + updated_tag.len());
    out.push_str(&html[..tag_start]);
    out.push_str(&updated_tag);
    out.push_str(&html[tag_end..]);
    Ok(out)
}

fn remove_csp_meta(html: &str) -> String {
    let mut search_from = 0usize;
    while let Some(rel_start) = find_ascii_case_insensitive(&html[search_from..], "<meta") {
        let tag_start = search_from + rel_start;
        let Some(rel_end) = html[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + rel_end + 1;
        let tag = &html[tag_start..tag_end];
        if find_ascii_case_insensitive(tag, "content-security-policy").is_some() {
            let cap = html.len() - (tag_end - tag_start) + STANDALONE_CSP_COMMENT.len();
            let mut out = String::with_capacity(cap);
            out.push_str(&html[..tag_start]);
            out.push_str(STANDALONE_CSP_COMMENT);
            out.push_str(&html[tag_end..]);
            return out;
        }
        search_from = tag_end;
    }
    html.to_string()
}

fn inline_stylesheet(html: &str, css: &str) -> Result<String, CliError> {
    let mut search_from = 0usize;
    while let Some(rel_start) = find_ascii_case_insensitive(&html[search_from..], "<link") {
        let tag_start = search_from + rel_start;
        let Some(rel_end) = html[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + rel_end + 1;
        let tag = &html[tag_start..tag_end];
        if find_ascii_case_insensitive(tag, "style.css").is_some() {
            let safe_css = escape_closing_tag(css, "style");
            let replacement = format!("<style id=\"preview-style\">\n{safe_css}\n</style>");
            let mut out = String::with_capacity(html.len() + replacement.len());
            out.push_str(&html[..tag_start]);
            out.push_str(&replacement);
            out.push_str(&html[tag_end..]);
            return Ok(out);
        }
        search_from = tag_end;
    }
    let msg = "preview.html 缺少 style.css 樣式表連結標籤";
    Err(CliError::Runtime(msg.to_string()))
}

fn inline_mermaid_script(html: &str, js: &str) -> Result<String, CliError> {
    let mut search_from = 0usize;
    while let Some(rel_start) = find_ascii_case_insensitive(&html[search_from..], "<script") {
        let tag_start = search_from + rel_start;
        let Some(rel_open_end) = html[tag_start..].find('>') else {
            break;
        };
        let open_end = tag_start + rel_open_end + 1;
        let open_tag = &html[tag_start..open_end];
        if find_ascii_case_insensitive(open_tag, "mermaid.min.js").is_some() {
            let close_pos = find_ascii_case_insensitive(&html[open_end..], "</script>");
            let Some(rel_close) = close_pos else {
                let msg = "preview.html 的 mermaid.min.js 腳本標籤未正確關閉";
                return Err(CliError::Runtime(msg.to_string()));
            };
            let tag_end = open_end + rel_close + "</script>".len();
            let safe_js = escape_closing_tag(js, "script");
            let replacement = format!("<script>\n{safe_js}\n</script>");
            let mut out = String::with_capacity(html.len() + replacement.len());
            out.push_str(&html[..tag_start]);
            out.push_str(&replacement);
            out.push_str(&html[tag_end..]);
            return Ok(out);
        }
        search_from = open_end;
    }
    let msg = "preview.html 缺少 mermaid.min.js 腳本標籤";
    Err(CliError::Runtime(msg.to_string()))
}

fn replace_once(html: &str, placeholder: &str, replacement: &str) -> Result<String, CliError> {
    let Some(pos) = html.find(placeholder) else {
        let msg = format!("preview.html 缺少佔位符 {placeholder}");
        return Err(CliError::Runtime(msg));
    };
    let mut out = String::with_capacity(html.len() - placeholder.len() + replacement.len());
    out.push_str(&html[..pos]);
    out.push_str(replacement);
    out.push_str(&html[pos + placeholder.len()..]);
    Ok(out)
}

fn escape_closing_tag(input: &str, tag_name: &str) -> String {
    let needle = format!("</{tag_name}");
    let needle_bytes = needle.as_bytes();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut last = 0usize;
    let mut i = 0usize;

    while i + needle_bytes.len() <= bytes.len() {
        if bytes[i..i + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes) {
            out.push_str(&input[last..i]);
            out.push_str("<\\/");
            out.push_str(&input[i + 2..i + needle_bytes.len()]);
            i += needle_bytes.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&input[last..]);
    out
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(0);
    }
    if n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use notepad_highlight::CodeColor;

    fn sample_template() -> &'static str {
        "\
<!DOCTYPE html>
<html lang=\"zh-Hant\" data-theme=\"light\">
<head>
  <meta charset=\"utf-8\" />
  <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none';\" />
  <link rel=\"stylesheet\" href=\"style.css\" />
  <style id=\"theme-vars\">/*THEME_VARS*/</style>
</head>
<body>
  <main id=\"content\"><!--BODY--></main>
  <script src=\"mermaid.min.js\"></script>
  <script>window.__inline = true;</script>
</body>
</html>"
    }

    #[test]
    fn run_returns_none_for_empty_or_unknown_command() {
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["sync".to_string()]), None);
    }

    #[test]
    fn assemble_standalone_html_inlines_assets_and_preserves_inline_script() {
        let theme = notepad_theme::get("solarized", Appearance::Dark).unwrap();
        let css = "body { color: var(--fg); } /* </style> */";
        let js = "window.mermaid = { tag: '</SCRIPT>' };";
        let body = "<p>/*THEME_VARS*/ &amp; content</p>";

        let html = assemble_standalone_html(sample_template(), css, js, theme, body).unwrap();

        assert!(html.contains("<html lang=\"zh-Hant\" data-theme=\"dark\">"));
        assert!(!html.contains("Content-Security-Policy"));
        assert!(html.contains(STANDALONE_CSP_COMMENT));
        assert!(!html.contains("href=\"style.css\""));
        assert!(!html.contains("src=\"mermaid.min.js\""));
        assert!(html.contains("<style id=\"preview-style\">"));
        assert!(html.contains("<\\/style>"));
        assert!(html.contains("<\\/SCRIPT>"));
        assert!(html.contains("window.__inline = true;"));
        assert!(html.contains("--bg: #002b36;"));
        assert!(!html.contains("<!--BODY-->"));
        // 內文中的字面 `/*THEME_VARS*/` 不應被二次替換
        assert!(html.contains("<p>/*THEME_VARS*/ &amp; content</p>"));
    }

    #[test]
    fn parse_format_command_supports_all_commands_and_rejects_invalid() {
        let parse = |name, arg| parse_format_command(name, arg).unwrap();
        assert_eq!(parse("bold", None), FormatCommand::Bold);
        assert_eq!(parse("italic", None), FormatCommand::Italic);
        assert_eq!(parse("strike", None), FormatCommand::Strikethrough);
        assert_eq!(parse("code", None), FormatCommand::InlineCode);
        assert_eq!(parse("h0", None), FormatCommand::Heading(0));
        assert_eq!(parse("h1", None), FormatCommand::Heading(1));
        assert_eq!(parse("h2", None), FormatCommand::Heading(2));
        assert_eq!(parse("h3", None), FormatCommand::Heading(3));
        assert_eq!(parse("bullet", None), FormatCommand::BulletList);
        assert_eq!(parse("number", None), FormatCommand::NumberedList);
        assert_eq!(parse("task", None), FormatCommand::TaskList);
        assert_eq!(parse("quote", None), FormatCommand::Quote);
        assert_eq!(parse("link", None), FormatCommand::Link);
        assert_eq!(parse("mermaid", None), FormatCommand::Mermaid);
        assert_eq!(
            parse("table", Some("2x3")),
            FormatCommand::Table { rows: 2, cols: 3 }
        );
        assert_eq!(
            parse("table", Some("4X2")),
            FormatCommand::Table { rows: 4, cols: 2 }
        );
        assert_eq!(
            parse("codeblock", Some("rust")),
            FormatCommand::CodeBlock {
                lang: "rust".to_string(),
            }
        );
        assert_eq!(
            parse("codeblock", None),
            FormatCommand::CodeBlock {
                lang: String::new(),
            }
        );

        assert!(parse_format_command("bold", Some("extra")).is_err());
        assert!(parse_format_command("table", None).is_err());
        assert!(parse_format_command("table", Some("0x2")).is_err());
        assert!(parse_format_command("table", Some("bad")).is_err());
        assert!(parse_format_command("unknown", None).is_err());
    }

    #[test]
    fn apply_edit_handles_utf16_cjk_and_emoji_round_trip() {
        let text = "你好 🦀 world\n";
        let start = "你好 🦀 ".encode_utf16().count() as u32;
        let end = "你好 🦀 world".encode_utf16().count() as u32;
        let edit1 = notepad_format::apply(text, start..end, FormatCommand::Bold);
        let bolded = apply_edit(text, &edit1);
        assert_eq!(bolded, "你好 🦀 **world**\n");

        let edit2 = notepad_format::apply(&bolded, edit1.new_selection, FormatCommand::Bold);
        let restored = apply_edit(&bolded, &edit2);
        assert_eq!(restored, text);
    }

    #[test]
    fn format_style_outputs_compact_tokens() {
        assert_eq!(format_style(StyleKind::Heading(2)), "heading(2)");
        let task = StyleKind::TaskMarker { checked: true };
        assert_eq!(format_style(task), "task_marker(checked)");

        let code_style = CodeStyle {
            foreground: CodeColor {
                r: 0x11,
                g: 0x22,
                b: 0x33,
                a: 0xff,
            },
            bold: true,
            italic: false,
            underline: true,
        };
        let got = format_style(StyleKind::CodeToken(code_style));
        assert_eq!(got, "code_token(#112233,bold,underline)");
    }
}
