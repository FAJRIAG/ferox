//! Entry point tipis `ferox` (Rust).

#[tokio::main]
async fn main() {
    ferox::interfaces::cli::entry::run().await;
}
