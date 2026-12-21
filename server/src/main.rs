#[tokio::main]
async fn main() {
    let import = || vec![("import", fiatlife::import::command())];
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) != Some("import") {
        std::process::exit(homebrew_server::cli::main(fiatlife::app, import()).await);
    }
    // `--dry-run` takes no value; the crate's parser wants one for a flag it doesn't know.
    let argv = argv.into_iter().map(|a| if a == "--dry-run" { "--dry-run=true".into() } else { a });
    if let Err(e) = homebrew_server::cli::run(fiatlife::app, import(), argv).await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
