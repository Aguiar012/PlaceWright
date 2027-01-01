//! A packaged game with every way to log in, played hidden with recorded input: an account
//! made on the login screen, the login kept for the next run, Logoff in the core menu back
//! to the screen, and a guest who is the same guest again. No browser is opened and nobody
//! is asked. Skipped where no window or graphics adapter can be had.

use std::path::{Path, PathBuf};
use std::process::Command;

use placewright_pack::image::Effort;
use placewright_roles::BUILD_ID;
use placewright_testkit::{places, process};

const SCRIPT: &str = r#"
local player = game:GetService("Players").LocalPlayer
print("said", player.Name, player.UserId)
"#;

/// Opens the core menu and presses Logoff, on the right of the last row.
const LOG_OFF: &str = "0.5 key down Escape\n0.5 key up Escape\n0.7 move 830 444\n\
                       0.9 button down Left\n1.0 button up Left\n";

/// The game's pack, which holds what the game plays alone has.
fn pack(dir: &Path) -> PathBuf {
    let project = dir.join("placewright.toml");
    let place = places::path(places::BASEPLATE);
    let place = place.to_string_lossy().replace('\\', "/");
    let text = format!(
        "[game]\nname = \"Login\"\n\n[login]\nguest = true\nsteam = true\ngoogle = true\n\
         email = true\ngoogle-client = \"id.example\"\n\n[[places]]\nid = 4\nfile = \"{place}\"\n"
    );
    std::fs::write(&project, text).unwrap();
    let project = placewright_packager::read(&project).unwrap();
    let built =
        placewright_packager::build_with(&project, BUILD_ID, Effort::Quick, &mut |_| {}).unwrap();
    let pack = dir.join("Login.pwpack");
    std::fs::write(&pack, built.game.bundle()).unwrap();
    pack
}

/// Plays with this input, for this many frames at most, and gives what the script said.
fn play(dir: &Path, pack: &Path, frames: u32, input: &str) -> Option<Vec<String>> {
    let (script, recorded) = (dir.join("script.luau"), dir.join("input.txt"));
    std::fs::write(&script, SCRIPT).unwrap();
    std::fs::write(&recorded, input).unwrap();
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-player"));
    player
        .args(["--hidden", "--size", "1280x720", "--quality", "1", "--save"])
        .arg(dir.join("save"))
        .arg("--pack")
        .arg(pack)
        .arg("--script")
        .arg(&script)
        .arg("--input")
        .arg(&recorded)
        .args(["--frames", &frames.to_string()]);
    let output = process::drawn(&mut player, std::env::var_os)?;
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    assert!(!errors.contains("correct horse"), "{errors}");
    let text = String::from_utf8_lossy(&output.stdout);
    let said = text.lines().filter_map(|line| line.strip_prefix("said "));
    Some(said.map(str::to_owned).collect())
}

#[test]
fn a_player_registers_stays_logged_in_logs_off_and_comes_back() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "login", "played");
    let pack = pack(&dir);
    let picture = |name: &str| dir.join(format!("{name}.png"));
    let shot = |name: &str| picture(name).to_str().unwrap().replace('\\', "/");
    let kept = dir.join("save").join("login.key");

    // From the email's box, which has the keyboard, the fourth is Register. Pressed, it asks
    // for a name too.
    let input = format!(
        "login 0.3 screenshot {}\nlogin 0.4 text ada@example.com\n\
         login 0.5 key down Tab\nlogin 0.6 key down Tab\nlogin 0.7 key down Tab\n\
         login 0.8 key down Return\nlogin 1.0 key down Tab\nlogin 1.1 text Ada\n\
         login 1.2 key down Tab\nlogin 1.3 text correct horse\nlogin 1.4 screenshot {}\n\
         login 1.5 key down Return\n0.5 close\n",
        shot("login"),
        shot("register"),
    );
    let Some(said) = play(&dir, &pack, 2000, &input) else {
        return;
    };
    let [ada] = said.as_slice() else {
        panic!("{said:?}");
    };
    assert!(ada.starts_with("Ada "), "{ada}");
    assert!(kept.is_file());

    // The next run asks for nothing. Logged off, a wrong password is told of, and the right
    // one is the same user. The run ends by its own line: a count of frames would also
    // count those spent waiting for the password to be checked.
    let input = format!(
        "{LOG_OFF}login 0.3 text ada@example.com\nlogin 0.4 key down Tab\n\
         login 0.5 text wrong horse\nlogin 0.6 key down Return\nlogin 0.8 screenshot {}\n\
         login 1.0 close\n",
        shot("wrong"),
    );
    let said = play(&dir, &pack, 2000, &input).unwrap();
    assert_eq!(said, [ada.as_str()]);
    assert!(!kept.exists(), "the login is still kept");
    let again = "login 0.3 text ADA@example.com\nlogin 0.4 key down Tab\n\
                 login 0.5 text correct horse\nlogin 0.6 key down Return\n0.5 close\n";
    assert_eq!(play(&dir, &pack, 2000, again).unwrap(), [ada.as_str()]);

    // Guest is the last of the screen's; a guest who logs off is the same one again.
    let tabs: String = (0..6)
        .map(|n| format!("login 0.{} key down Tab\n", n + 3))
        .collect();
    let guest = format!("{LOG_OFF}{tabs}login 0.95 key down Return\n");
    let said = play(&dir, &pack, 400, &guest).unwrap();
    let [first, guest] = said.as_slice() else {
        panic!("{said:?}");
    };
    assert_eq!(first, ada);
    assert!(guest.starts_with("Guest"), "{guest}");
    let next = play(
        &dir,
        &pack,
        400,
        &format!("{LOG_OFF}{tabs}login 0.95 key down Return\n"),
    );
    assert_eq!(next.unwrap(), [guest.as_str(), guest.as_str()]);

    // A guest deletes the account with one button, and is somebody new; for an account it
    // takes the password. Both buttons are beside where Logoff is.
    let delete = LOG_OFF.replace("830 444", "654 444");
    let input = format!(
        "{delete}login 0.3 screenshot {}\nlogin 0.5 key down Tab\nlogin 0.6 key down Return\n\
         login 1.0 screenshot {}\nlogin 1.1 close\n",
        shot("delete-guest"),
        shot("deleted-guest"),
    );
    assert_eq!(play(&dir, &pack, 2000, &input).unwrap(), [guest.as_str()]);
    let to_guest = format!("{tabs}login 0.95 key down Return\n0.5 close\n");
    let said = play(&dir, &pack, 2000, &to_guest).unwrap();
    assert!(
        said.len() == 1 && said[0].starts_with("Guest") && said[0] != *guest,
        "{said:?}"
    );

    play(&dir, &pack, 2000, &format!("{LOG_OFF}login 0.3 close\n")).unwrap();
    assert_eq!(play(&dir, &pack, 2000, again).unwrap(), [ada.as_str()]);
    assert!(kept.is_file());
    let input = format!(
        "{delete}login 0.3 text ada@example.com\nlogin 0.4 key down Tab\n\
         login 0.5 text correct horse\nlogin 0.55 screenshot {}\n\
         login 0.6 key down Return\nlogin 1.0 screenshot {}\nlogin 1.1 close\n",
        shot("delete"),
        shot("deleted"),
    );
    assert_eq!(play(&dir, &pack, 2000, &input).unwrap(), [ada.as_str()]);
    assert!(!kept.exists(), "the login is still kept");
    let gone = format!("{again}login 1.0 close\n");
    assert!(play(&dir, &pack, 2000, &gone).unwrap().is_empty());

    // The screen covers the window, and says more once a login has failed.
    let login = process::picture(&picture("login"));
    assert_eq!(process::pixel(&login, 20, 20), [0x14, 0x17, 0x1c]);
    let wrong = process::picture(&picture("wrong"));
    assert_ne!(login.rgba, wrong.rgba);
}
