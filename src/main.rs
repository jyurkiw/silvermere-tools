//! `smt`: parses the command line and prints what the command made.

use clap::Parser;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let cli = silvermere_tools::cli::Cli::parse();
    match silvermere_tools::run(cli).await {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("smt: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
