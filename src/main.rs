//! The command-line program and server.

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    digent::cli().await
}
