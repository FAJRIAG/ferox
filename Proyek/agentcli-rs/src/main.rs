//! Entry point tipis `agentcli` (Rust).

#[tokio::main]
async fn main() {
    agentcli::interfaces::cli::entry::run().await;
}
