//! Binaire unique pagette : dispatch CLI / mcp / serve (spec §9).
use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = match argv.first().map(|s| s.as_str()) {
        Some("mcp") => pagette_mcp::run(&argv[1..]),
        Some("serve") => pagette_api::run(&argv[1..]),
        _ => pagette_cli::run(&argv),
    };
    ExitCode::from(code as u8)
}
