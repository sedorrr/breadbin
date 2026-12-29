//! Fernsteuerung (`control`) gegen echtes VICE bzw. einen echten Ultimate (nur von Hand):
//!
//! ```text
//! BREADBIN_VICE=/pfad/zu/x64sc cargo test -p breadbin-core --test steuerung vice -- --ignored --nocapture
//! BREADBIN_TEST_HOST=<adresse> cargo test -p breadbin-core --test steuerung ultimate -- --ignored --nocapture
//! ```
//!
//! Der Ultimate-Test setzt den C64 zurück (leeres Programm), tippt und drückt Tasten, hält ihn kurz an
//! und hinterlässt ihn bei READY. Er schreibt keine Dateien.

use breadbin_core::control::{self, Target};
use breadbin_core::launch::{Device, Rest};
use breadbin_core::plugin::sdk::InputEvent;
use breadbin_core::vicemon;
use std::process::Command;
use std::time::{Duration, Instant};

fn rgb_at(png: &[u8], x: u32, y: u32) -> [u8; 3] {
    let img = image::load_from_memory(png).unwrap().to_rgb8();
    img.get_pixel(x, y).0
}

#[test]
#[ignore]
fn vice() {
    let exe = std::env::var("BREADBIN_VICE").expect("BREADBIN_VICE = Pfad zu x64sc");
    let port = vicemon::free_port().unwrap();
    let mut child = Command::new(exe)
        .args(vicemon::monitor_args(port))
        .args(["-sounddev", "dummy"])
        .spawn()
        .unwrap();
    vicemon::register(port, "c64");
    let r = std::panic::catch_unwind(|| {
        let t = Target::Vice;
        let before = control::screen(&t, "", false).unwrap();
        let img = image::load_from_memory(&before).unwrap();
        println!("Bild {}×{}", img.width(), img.height());
        control::text(&t, "", "poke53280,2\n").unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let after = control::screen(&t, "", false).unwrap();
        if let Ok(dir) = std::env::var("BREADBIN_SHOT_DIR") {
            std::fs::write(format!("{dir}/vice-nachher.png"), &after).unwrap();
        }
        println!(
            "Rahmen vorher {:?}, nachher {:?}",
            rgb_at(&before, 2, 2),
            rgb_at(&after, 2, 2)
        );
        assert_ne!(
            rgb_at(&before, 2, 2),
            rgb_at(&after, 2, 2),
            "Rahmen hat sich nicht geändert"
        );
        // Taste über den Tastaturpuffer, Joystick abgelehnt.
        control::input(
            &t,
            "",
            &[InputEvent::Keyboard {
                transition: "tap".into(),
                inputs: vec!["left_shift".into(), "clr_home".into()],
            }],
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        control::reset(&t, "").unwrap();
        std::thread::sleep(Duration::from_secs(3));
        let reset = control::screen(&t, "", false).unwrap();
        assert_eq!(
            rgb_at(&reset, 2, 2),
            rgb_at(&before, 2, 2),
            "nach Reset wieder alter Rahmen"
        );
    });
    let _ = child.kill();
    let _ = child.wait();
    r.unwrap();
}

fn ultimate() -> (Device, String) {
    let host = std::env::var("BREADBIN_TEST_HOST").expect("BREADBIN_TEST_HOST");
    let pw = std::env::var("BREADBIN_TEST_PASSWORD").unwrap_or_default();
    let info = Rest::new(&host, &pw).info().unwrap();
    (
        Device {
            id: 1,
            name: "Test".into(),
            host,
            product: info.product,
            upload_dir: "USB0/Claude/Breadbin_Test".into(),
            wifi_mac: String::new(),
            kind: "ultimate".into(),
            unique_id: String::new(),
            mac: String::new(),
        },
        pw,
    )
}

fn border(rest: &Rest) -> u8 {
    rest.readmem(0xD020, 1).unwrap()[0] & 15
}

fn tap(t: &Target, pw: &str, keys: &[&str]) {
    let keys: Vec<String> = keys.iter().map(|s| s.to_string()).collect();
    control::input(
        t,
        pw,
        &[InputEvent::Keyboard {
            transition: "press".into(),
            inputs: keys.clone(),
        }],
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(80));
    control::input(
        t,
        pw,
        &[InputEvent::Keyboard {
            transition: "release".into(),
            inputs: keys,
        }],
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(60));
}

#[test]
#[ignore]
fn ultimate_steuern() {
    let (dev, pw) = ultimate();
    let rest = Rest::new(&dev.host, &pw);
    let t = Target::Device(Box::new(dev.clone()));
    let caps = control::caps(&t);
    println!("{}: {caps:?}", dev.product);

    control::stop(&t, &pw).unwrap();
    std::thread::sleep(Duration::from_secs(3));

    // Bild: erstes Bild (Strom starten) und weitere schnell hintereinander.
    let start = Instant::now();
    let png = control::screen(&t, &pw, false).unwrap();
    println!("erstes Bild nach {:?}, {} Byte", start.elapsed(), png.len());
    let start = Instant::now();
    for _ in 0..5 {
        control::screen(&t, &pw, false).unwrap();
    }
    println!("5 weitere Bilder in {:?}", start.elapsed());

    // Text über den Tastaturpuffer
    control::text(&t, &pw, "poke53280,2\n").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(border(&rest), 2, "Text kam nicht an");

    // Tasten über die Matrix
    for k in [
        "p", "o", "k", "e", "5", "3", "2", "8", "0", "comma", "5", "return",
    ] {
        tap(&t, &pw, &[k]);
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(border(&rest), 5, "Tasten kamen nicht an");

    // Pause: Jiffy-Uhr steht, danach läuft sie weiter.
    control::pause(&t, &pw, true).unwrap();
    let a = rest.readmem(0x00A2, 1).unwrap()[0];
    std::thread::sleep(Duration::from_millis(300));
    let b = rest.readmem(0x00A2, 1).unwrap()[0];
    control::pause(&t, &pw, false).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let c = rest.readmem(0x00A2, 1).unwrap()[0];
    println!("Jiffy angehalten {a} → {b}, weiter → {c}");
    assert_eq!(a, b, "Pause hielt nicht an");
    assert_ne!(b, c, "läuft nach Pause nicht weiter");

    // Reset setzt den Rahmen zurück.
    control::reset(&t, &pw).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(border(&rest), 14, "Reset");

    control::screen_done(&t);
    control::stop(&t, &pw).unwrap();
}
