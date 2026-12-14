//! zenview-client.exe – Kommandozeilen-Client.

#[cfg(not(windows))]
fn main() {
    eprintln!("zenview-client läuft nur unter Windows (Media Foundation, D3D11).");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).format_timestamp_millis().init();
    zenview_client::run_cli()
}
