//! zenview-client.exe – Kommandozeilen-Client.

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("zenview-client läuft nur unter Windows und macOS.");
    std::process::exit(1);
}

#[cfg(any(windows, target_os = "macos"))]
fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).format_timestamp_millis().init();
    zenview_client::run_cli()
}
