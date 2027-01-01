//! Makes both Android outputs of a pack, for `scripts/android-check.py`:
//! `android_outputs <template> <pack> <app id> <icon.png> <key folder> <apk> <aab>`.
//! Either output may be `-`, for none.

use std::path::Path;
use std::time::Instant;

use placewright_apk::{write_aab, write_apk, App, Game, SigningKey};

fn main() -> Result<(), String> {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let [template, pack, id, icon, key, apk, aab] = &given[..] else {
        return Err("see the start of android_outputs.rs for what it takes".to_owned());
    };
    let started = Instant::now();
    let (key, made) = SigningKey::load_or_make(Path::new(key), "Proof Game")?;
    let took = started.elapsed().as_secs_f32();
    println!("key: made {made}, {took:.1} s");
    println!("SHA-256: {}", key.fingerprints().sha256);
    println!("SHA-1: {}", key.fingerprints().sha1);
    let icon = std::fs::read(icon).map_err(|error| error.to_string())?;
    let game = Game {
        app: App {
            id,
            label: "Proof Gamé",
            version_code: 42,
            version_name: "1.2.3",
            icon: Some(&icon),
        },
        pack: Path::new(pack),
        files: &[("join.toml", b"join = true\n")],
    };
    for (out, write) in [(apk, write_apk as Write), (aab, write_aab)] {
        if out != "-" {
            let started = Instant::now();
            write(Path::new(template), &game, &key, Path::new(out))?;
            println!("{out}: {:.1} s", started.elapsed().as_secs_f32());
        }
    }
    Ok(())
}

type Write = fn(&Path, &Game, &SigningKey, &Path) -> Result<(), String>;
