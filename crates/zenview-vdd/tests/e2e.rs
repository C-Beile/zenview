//! Praxistest auf einem echten Windows (nur manuell/Probe-Workflow, braucht Administrator und das Treiberpaket):
//! einrichten → zwei virtuelle Monitore anlegen → Modus setzen → entfernen → Treiber entfernen.
#![cfg(windows)]

use zenview_vdd::{Mode, Status};

#[test]
#[ignore]
fn install_create_remove() {
    println!("Treiberpaket: {:?}", zenview_vdd::bundle_dir());
    println!("Status vorher: {:?}", zenview_vdd::status());
    let r = zenview_vdd::install_work();
    println!("Einrichtung: {r:?}");
    r.expect("Einrichtung");
    std::thread::sleep(std::time::Duration::from_secs(5));
    println!("Status nachher: {:?}", zenview_vdd::status());
    println!("installiert: {}", zenview_vdd::installed());

    let modes = [Mode { width: 1920, height: 1080, hz: 60 }, Mode { width: 1280, height: 720, hz: 60 }];
    let r = zenview_vdd::apply(2, &modes);
    println!("apply(2): {r:?}");
    let ok = zenview_vdd::wait_for_count(2, std::time::Duration::from_secs(20));
    println!("zwei virtuelle Monitore sichtbar: {ok}; Namen: {:?}", zenview_vdd::virtual_displays());
    for n in zenview_vdd::virtual_displays() {
        println!("Modus setzen {n}: {:?}", zenview_vdd::set_mode(&n, modes[1]));
    }
    let _ = zenview_vdd::apply(0, &modes);
    let gone = zenview_vdd::wait_for_count(0, std::time::Duration::from_secs(20));
    println!("wieder keine: {gone}");
    println!("Status: {:?}", zenview_vdd::status());
    println!("Entfernen: {:?}", zenview_vdd::uninstall_work());
    println!("installiert danach: {}", zenview_vdd::installed());
    assert!(ok, "virtuelle Monitore sind nicht erschienen");
    assert!(matches!(zenview_vdd::status(), Status::NotInstalled { .. }) || !zenview_vdd::installed());
}
