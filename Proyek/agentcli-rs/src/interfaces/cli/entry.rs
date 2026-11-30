//! Interface CLI — router utama `agentcli` (headless / TUI / REPL).

use crate::infrastructure::config::providers::known_provider_names;
use crate::interfaces::cli::args::CliArgs;
use crate::interfaces::cli::container::{create_llm_client, load_user_preferences};
use crate::interfaces::headless::run_headless;
use crate::interfaces::repl::run_repl;
use crate::interfaces::tui::app::run_tui;
use clap::Parser;
use std::env;
use std::io::{self, IsTerminal};
use std::process;

pub async fn run() {
    let args = CliArgs::parse();
    let prefs = load_user_preferences();
    let sandbox = args.effective_sandbox() || prefs.sandbox.unwrap_or(false);

    let client = match create_llm_client(&args, &prefs) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("\x1b[31m{err}\x1b[0m");
            eprintln!("providers: {}", known_provider_names());
            eprintln!("usage: agentcli [--provider p] [--model m] [-p \"prompt\" | TUI/REPL] [--yes] [--no-stream] [--repl] [--resume [id]] [--sandbox]");
            process::exit(1);
        }
    };

    let cwd = env::current_dir().unwrap_or_else(|_| ".".into());

    let result = if let Some(ref prompt) = args.prompt {
        run_headless(client, cwd, prompt, args.yes, args.no_stream, sandbox).await
    } else if io::stdin().is_terminal() && io::stdout().is_terminal() && !args.repl {
        run_tui(
            client,
            cwd,
            None,
            !args.no_stream,
            args.resume.as_deref(),
            sandbox,
        )
        .await
    } else {
        run_repl(client, cwd, args.no_stream, args.resume.as_deref(), sandbox).await
    };

    if let Err(err) = result {
        eprintln!("\x1b[31m{err}\x1b[0m");
        process::exit(1);
    }
}
