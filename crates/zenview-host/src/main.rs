//! Zenview-Host (Windows): streamt einen Monitor an gekoppelte Clients.

#[cfg(not(windows))]
fn main() {
    eprintln!("zenview-host läuft nur unter Windows (DXGI, NVENC, SendInput).");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use zenview_host::{gfx, server};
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
               --pair <Freund>     Einladung für einen Freund erzeugen (zeigt PIN, 2 Minuten gültig)\n\
               --port <n>          Port für TCP+UDP (Standard {})\n\
               --list-monitors     Monitore anzeigen und beenden\n\
               --list-devices      gekoppelte Geräte anzeigen und beenden\n\
               --unpair <name>     Gerät entfernen und beenden\n\
               --fec <prozent>     Fehlerkorrektur in % (überschreibt Einstellung)\n\
               --settings          Einstellungen anzeigen\n\
               --set <schlüssel> <wert>  Einstellung ändern (z. B. --set max_bitrate_mbps 50)\n\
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

    use zenview_proto::settings::{print_entries, HostSettings};
    let mut settings = HostSettings::load()?;
    if flag("--set") {
        let i = args.iter().position(|a| a == "--set").unwrap();
        let (Some(k), Some(v)) = (args.get(i + 1), args.get(i + 2)) else { anyhow::bail!("--set <schlüssel> <wert>") };
        settings.set(k, v)?;
        settings.save()?;
        println!("Gespeichert: {k} = {v}  (wirksam beim nächsten Start des Hosts)");
        return Ok(());
    }
    if flag("--settings") {
        println!("Host-Einstellungen ({}):", zenview_proto::store::config_dir().join("host-settings.json").display());
        print_entries(&settings.entries());
        return Ok(());
    }
    use zenview_proto::access::{AccessController, ApprovalMode};
    let access = AccessController::new(zenview_proto::store::Store::load_or_create("host")?, ApprovalMode::Auto);
    if flag("--list-devices") {
        let snap = access.snapshot();
        println!("Dieser Host: {}", snap.host_name);
        for f in &snap.friends {
            println!("  Freund {}{}", f.name, if f.blocked { "  [gesperrt]" } else { "" });
            for d in &f.devices {
                println!("    Gerät {}  ({}…){}", d.name, &d.id[..12.min(d.id.len())], if d.blocked { "  [gesperrt]" } else { "" });
            }
        }
        return Ok(());
    }
    if let Some(name) = value("--unpair") {
        let id = access.snapshot().friends.iter().flat_map(|f| f.devices.iter()).find(|d| d.name == name).map(|d| d.id.clone());
        let ok = match id { Some(id) => access.remove_device(&id)?, None => false };
        println!("{}", if ok { "Gerät entfernt." } else { "Gerät nicht gefunden." });
        return Ok(());
    }

    let port: u16 = value("--port").and_then(|v| v.parse().ok()).unwrap_or(settings.port);
    let parity: u8 = value("--fec").and_then(|v| v.parse().ok()).unwrap_or(settings.fec_percent);
    let server = server::Server::new(access.clone(), server::Config { port, parity_pct: parity, settings })?;
    if let Some(friend) = value("--pair") {
        let inv = access.create_invite(&friend, std::time::Duration::from_secs(120))?;
        println!("\n  Einladung für „{friend}“: PIN {}   (2 Minuten gültig, 3 Versuche)\n  Auf dem Client:  zenview-client pair <diese-IP>:{port} {}\n", inv.pin, inv.pin);
    }
    server.serve()
}

