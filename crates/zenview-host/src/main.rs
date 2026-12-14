//! Zenview-Host (Windows): streamt einen Monitor an gekoppelte Clients.

#[cfg(not(windows))]
fn main() {
    eprintln!("zenview-host läuft nur unter Windows (DXGI, NVENC, SendInput).");
    std::process::exit(1);
}

#[cfg(windows)]
mod banner;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod nvenc;
#[cfg(windows)]
mod nvenc_sys;
#[cfg(windows)]
mod server;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).format_timestamp_millis().init();
    unsafe {
        // Physische Pixel für Capture-Koordinaten und Eingabe-Mapping.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();

    if flag("--help") || flag("-h") {
        println!(
            "Zenview Host\n\n\
             Aufruf: zenview-host [Optionen]\n\
               --pair              Koppelfenster öffnen (zeigt PIN, 2 Minuten gültig)\n\
               --port <n>          Port für TCP+UDP (Standard {})\n\
               --list-monitors     Monitore anzeigen und beenden\n\
               --list-devices      gekoppelte Geräte anzeigen und beenden\n\
               --unpair <name>     Gerät entfernen und beenden\n\
               --fec <prozent>     Paritätsanteil für Fehlerkorrektur (Standard 10)\n\
             Umgebung: ZENVIEW_DIR (Konfigurationsordner), RUST_LOG=debug",
            zenview_proto::DEFAULT_PORT
        );
        return Ok(());
    }

    if flag("--list-monitors") {
        for m in gfx::enumerate_monitors()? {
            println!("[{}] {}  {}x{} @ {} Hz  (Desktop-Position {},{})", m.index, m.name, m.width(), m.height(), m.refresh_hz, m.rect.left, m.rect.top);
        }
        return Ok(());
    }

    let mut store = zenview_proto::store::Store::load_or_create("host")?;
    if flag("--list-devices") {
        println!("Dieser Host: {}", store.name());
        for p in store.peers() {
            println!("  gekoppelt: {}  ({}…)", p.name, &p.public[..12]);
        }
        return Ok(());
    }
    if let Some(name) = value("--unpair") {
        println!("{}", if store.remove_peer(&name)? { "Gerät entfernt." } else { "Gerät nicht gefunden." });
        return Ok(());
    }

    let port: u16 = value("--port").and_then(|v| v.parse().ok()).unwrap_or(zenview_proto::DEFAULT_PORT);
    let parity: u8 = value("--fec").and_then(|v| v.parse().ok()).unwrap_or(10);
    let server = server::Server::new(store, server::Config { port, parity_pct: parity })?;
    if flag("--pair") {
        let pin = server.open_pairing();
        println!("\n  Koppel-PIN: {pin}   (2 Minuten gültig, 3 Versuche)\n  Auf dem Client:  zenview-client pair <diese-IP>:{port} {pin}\n");
    }
    server.serve()
}
