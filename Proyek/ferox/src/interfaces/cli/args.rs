//! Interface CLI — parser argumen baris perintah `ferox` berbasis `clap`.

use clap::Parser;
use std::env;

#[derive(Parser, Debug, Clone)]
#[command(
    name = "ferox",
    version,
    about = "Ferox (Fe₂O₃) — Universal Agentic CLI in Rust for any OpenAI-compatible provider"
)]
pub struct CliArgs {
    /// Provider preset (openai, anthropic, gemini, openrouter, groq, deepseek, ollama, lmstudio, custom)
    #[arg(long, env = "FEROX_PROVIDER")]
    pub provider: Option<String>,

    /// Override model ID
    #[arg(long)]
    pub model: Option<String>,

    /// Explicit API key override
    #[arg(long = "api-key")]
    pub api_key: Option<String>,

    /// Override OpenAI-compatible base URL
    #[arg(long = "base-url")]
    pub base_url: Option<String>,

    /// One-shot headless prompt
    #[arg(short = 'p', long = "prompt")]
    pub prompt: Option<String>,

    /// Auto-approve risky commands in headless mode
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,

    /// Disable SSE streaming
    #[arg(long = "no-stream")]
    pub no_stream: bool,

    /// Force plain text REPL even on a TTY
    #[arg(long = "repl")]
    pub repl: bool,

    /// Resume latest session (`--resume`) or a specific number/ID (`--resume 2`)
    #[arg(short = 'r', long = "resume", num_args = 0..=1, default_missing_value = "1")]
    pub resume: Option<String>,

    /// Enable OS-level sandbox for run_bash
    #[arg(long = "sandbox")]
    pub sandbox: bool,

    /// Run interactive setup wizard (provider, base URL, API key, model)
    #[arg(long = "setup")]
    pub setup: bool,

    /// Check and self-update ferox to the latest GitHub release
    #[arg(long = "update")]
    pub update: bool,

    /// Reset all saved config, sessions, checkpoints, and prompt history, then run setup
    #[arg(long = "reset")]
    pub reset: bool,
}

impl CliArgs {
    pub fn effective_sandbox(&self) -> bool {
        self.sandbox || env::var("FEROX_SANDBOX").as_deref() == Ok("1")
    }
}
