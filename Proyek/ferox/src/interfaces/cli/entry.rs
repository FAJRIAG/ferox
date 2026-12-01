//! Interface CLI — router utama `ferox` (setup / reset / headless / TUI / REPL).

use crate::infrastructure::config::providers::known_provider_names;
use crate::interfaces::cli::args::CliArgs;
use crate::interfaces::cli::container::{
    create_llm_client, create_updater, load_user_preferences, reset_all_config,
    save_user_preferences,
};
use crate::interfaces::cli::setup::run_setup_wizard;
use crate::interfaces::headless::run_headless;
use crate::interfaces::repl::run_repl;
use crate::interfaces::tui::app::run_tui;
use clap::Parser;
use std::env;
use std::io::{self, IsTerminal};
use std::process;

pub async fn run() {
    let mut args = CliArgs::parse();
    if args.provider.as_deref().is_some_and(|s| s.trim().is_empty()) {
        args.provider = None;
    }
    let is_tty = io::stdin().is_terminal() && io::stdout().is_terminal();

    if args.update {
        println!("\x1b[36m◆ Memeriksa versi terbaru ferox di GitHub Releases…\x1b[0m");
        match create_updater().self_update().await {
            Ok(outcome) => {
                if outcome.updated {
                    println!("\x1b[32m{}\x1b[0m", outcome.message);
                } else {
                    println!("{}", outcome.message);
                }
                return;
            }
            Err(err) => {
                eprintln!("\x1b[31mgagal memperbarui ferox: {err}\x1b[0m");
                process::exit(1);
            }
        }
    }

    if args.reset {
        if let Err(err) = reset_all_config() {
            eprintln!("\x1b[31mgagal mereset konfigurasi: {err}\x1b[0m");
            process::exit(1);
        }
        println!("\x1b[32m✓ Reset total selesai\x1b[0m — konfigurasi, sesi, checkpoint, dan riwayat dihapus.");
        if !is_tty || args.prompt.is_some() {
            return;
        }
    }

    let mut prefs = load_user_preferences();

    // Jalankan interactive Setup Wizard bila:
    //  - pengguna meminta `--setup` atau `--reset` (di TTY), ATAU
    //  - berjalan interaktif di TTY tanpa `config.json` & tanpa flag `--provider`/`--base-url` eksplisit
    let needs_first_run_setup = is_tty
        && args.prompt.is_none()
        && !prefs.is_configured()
        && args.provider.is_none()
        && args.base_url.is_none();

    if args.setup || (args.reset && is_tty) || needs_first_run_setup {
        match run_setup_wizard().await {
            Ok(new_prefs) => {
                save_user_preferences(&new_prefs);
                prefs = new_prefs;
            }
            Err(err) => {
                eprintln!("\x1b[33m{err}\x1b[0m");
                process::exit(1);
            }
        }
    }

    let sandbox = args.effective_sandbox() || prefs.sandbox.unwrap_or(false);

    let client = match create_llm_client(&args, &prefs) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("\x1b[31m{err}\x1b[0m");
            eprintln!("providers: {}, custom", known_provider_names());
            eprintln!("tips: jalankan `ferox --setup` untuk konfigurasi interaktif");
            eprintln!("usage: ferox [--provider p] [--model m] [-p \"prompt\" | TUI/REPL] [--yes] [--no-stream] [--repl] [--resume [id]] [--sandbox] [--setup] [--update] [--reset]");
            process::exit(1);
        }
    };

    let cwd = env::current_dir().unwrap_or_else(|_| ".".into());

    let result = if let Some(ref prompt) = args.prompt {
        run_headless(client, cwd, prompt, args.yes, args.no_stream, sandbox).await
    } else if is_tty && !args.repl {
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
