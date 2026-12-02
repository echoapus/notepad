//! 測試用命令列工具。
//! - A（資料與同步）：子指令實作在 `data.rs`
//! - B（編輯與渲染）：子指令實作在 `render.rs`

mod data;
mod render;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match data::run(&args).or_else(|| render::run(&args)) {
        Some(code) => code,
        None => {
            eprintln!("usage: notepad <command> [args]");
            eprintln!("{}", data::USAGE);
            eprintln!("{}", render::USAGE);
            2
        }
    };
    std::process::exit(code);
}
