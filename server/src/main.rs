#[tokio::main]
async fn main() {
    std::process::exit(homebrew_server::cli::main(fiatlife::app, vec![]).await);
}
