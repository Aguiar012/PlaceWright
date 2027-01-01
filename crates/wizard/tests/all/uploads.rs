//! Uploading from the wizard: to the testers, to the players, and what each answer of
//! Google's leads to. Every id and key here is made up.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use placewright_packager::project::FILE_NAME;
use placewright_payments::google_play::stand_in::{self, Google};
use placewright_payments::google_play::upload::{Kind, Left, To};
use placewright_payments::{Asks, Method, Piece, Reply, Request, Took};
use placewright_wizard::{App, Stage, Stands, Step, Tick, Wizard};

use crate::android_step::{frames_until_idle, game, give_policy, has, save, wait};
use crate::common::{self, APPS};
use crate::screens::{button, harness, labelled, picture, State, TestDialogs};

const GOOGLE: &str = "google-play";
pub const ALONE: &str = APPS[0];
pub const CLIENT: &str = APPS[1];

/// A saved game that sells nothing, with the key and what builds it.
pub fn ready(name: &str, client: bool) -> (Wizard, Google) {
    let folder = common::folder(name);
    let (mut wizard, google) = game(&folder);
    let runtimes = common::runtimes(&folder, false);
    common::with_android(&runtimes);
    common::signing_key(&folder.join("android-key"));
    wizard.set_runtimes(&runtimes);
    wizard.set_providers(&common::both()[..1]);
    wizard.set_sells_alone(false);
    wizard.set_android(true, client);
    wizard.set_server_platforms(false, false);
    wizard.set_app_ids(ALONE, if client { CLIENT } else { "" });
    wizard.set_publishes_on_play(true);
    save(&mut wizard, &folder);
    let key = common::admin_key_file(&folder);
    wizard.give_store_key(GOOGLE, Some(&key)).unwrap();
    for app in [ALONE, CLIENT] {
        google.change_shelf(app, |_| ());
    }
    (wizard, google)
}

pub fn build(wizard: &mut Wizard) {
    wizard.start_build().unwrap();
    common::wait_for_build(wizard);
    assert!(wizard.build_report().unwrap().is_ok());
}

fn upload(wizard: &mut Wizard) {
    wizard.upload(false).unwrap();
    wait(wizard);
}

fn kind(wizard: &Wizard, app: App) -> Kind {
    let came = wizard.uploaded(app).unwrap();
    came.as_ref().unwrap_err().kind
}

#[test]
fn a_build_goes_to_its_own_app_and_then_to_the_players() {
    let (mut wizard, google) = ready("upload-both", true);
    assert!(wizard.cannot_upload().unwrap().contains("Build the game"));
    // Google has numbers that this project knows nothing of, and the build takes the next.
    google.change_shelf(CLIENT, |shelf| shelf.have("internal", 41, "before"));
    build(&mut wizard);
    assert_eq!(wizard.project().android.build, 42);
    assert!(!wizard.changed(), "the number is saved");
    let log = wizard.build_log().join("\n");
    assert!(log.contains("this one is number 42"), "{log}");

    wizard.set_release_notes("  Faster cars.  ".to_owned());
    upload(&mut wizard);
    for (app, id) in [(App::Alone, ALONE), (App::Client, CLIENT)] {
        let released = wizard.uploaded(app).unwrap().as_ref().unwrap();
        assert_eq!((released.app.as_str(), released.number), (id, 42));
        assert_eq!(released.left, Left::Nothing);
        assert!(wizard.is_ticked(&Tick::Released(app)));
        let shelf = google.shelf(id);
        let release = &shelf.tracks["internal"][0];
        assert_eq!(release["versionCodes"][0], "42");
        assert_eq!(release["releaseNotes"][0]["text"], "Faster cars.");
        assert!(shelf.tracks["production"].is_empty(), "never by itself");
    }
    assert!(!google.has_open_edit());
    assert_eq!(wizard.project().android.build, 43, "for the next build");
    assert!(!wizard.changed());

    // The players are for another stage, which is there once the game is public.
    assert!(!wizard.android_stages().contains(&Stage::PublicUpdate));
    wizard.set_ticked(&Tick::Public(App::Alone), true);
    assert!(wizard.android_stages().contains(&Stage::PublicUpdate));
    assert!(wizard.update_public(App::Alone, To::Public, false).is_err());
    google.change_shelf(ALONE, |shelf| {
        shelf.have("production", 7, "1.0 (build 7)");
        shelf.is_public = true;
    });
    wizard.ask_who_has().unwrap();
    wait(&mut wizard);
    let who = |wizard: &Wizard, app| wizard.who_has(app).unwrap().clone().unwrap();
    assert!(!who(&wizard, App::Client).is_public);
    assert_eq!(who(&wizard, App::Alone).update().unwrap().number, 42);
    assert_eq!(
        wizard.stands(Stage::PublicUpdate),
        Stands::Later("An update is ready")
    );
    let bytes = google.bytes_taken();
    wizard
        .update_public(App::Alone, To::Some(10), false)
        .unwrap();
    wait(&mut wizard);
    let out = who(&wizard, App::Alone).public.unwrap();
    assert_eq!((out.number, out.part), (42, Some(10)));
    wizard.update_public(App::Alone, To::Public, false).unwrap();
    wait(&mut wizard);
    let out = who(&wizard, App::Alone).public.unwrap();
    assert_eq!((out.number, out.part), (42, None));
    assert_eq!(google.bytes_taken(), bytes, "nothing is sent twice");
    // One that is not public takes no update, whatever is asked.
    wizard
        .update_public(App::Client, To::Public, false)
        .unwrap();
    wait(&mut wizard);
    assert!(wizard.updated(App::Client).unwrap().is_err());
    assert!(google.shelf(CLIENT).tracks["production"].is_empty());
}

#[test]
fn each_answer_of_googles_leads_on() {
    let (mut wizard, google) = ready("upload-answers", false);
    build(&mut wizard);

    // The first release of all is let out by hand, and is not ticked before.
    google.change_shelf(ALONE, |shelf| shelf.is_draft = true);
    upload(&mut wizard);
    let left = |wizard: &Wizard| {
        let came = wizard.uploaded(App::Alone).unwrap();
        came.as_ref().unwrap().left
    };
    assert_eq!(left(&wizard), Left::RollOut);
    assert!(!wizard.is_ticked(&Tick::Released(App::Alone)));
    google.change_shelf(ALONE, |shelf| shelf.is_draft = false);

    // What is being looked at is not begun anew unless the developer says so.
    google.change_shelf(ALONE, |shelf| shelf.is_in_review = true);
    build(&mut wizard);
    upload(&mut wizard);
    assert_eq!(kind(&wizard, App::Alone), Kind::InReview);
    assert_eq!(google.shelf(ALONE).numbers(), [1]);
    wizard.upload(true).unwrap();
    wait(&mut wizard);
    assert_eq!(left(&wizard), Left::Nothing);
    assert_eq!(google.shelf(ALONE).reviews_begun_anew, 1);

    // A number that was used after the build was made: the next one is higher.
    build(&mut wizard);
    let number = wizard.uploaded(App::Alone);
    assert!(number.is_none(), "it was of the build before");
    google.change_shelf(ALONE, |shelf| {
        shelf.is_in_review = false;
        shelf.have("internal", 3, "another 3");
    });
    upload(&mut wizard);
    assert_eq!(kind(&wizard, App::Alone), Kind::Number);
    let Stands::Wrong(fault) = wizard.stands(Stage::PlayTest) else {
        panic!("{:?}", wizard.stands(Stage::PlayTest));
    };
    assert!(fault.why.contains("Build the game again"), "{}", fault.why);
    build(&mut wizard);
    upload(&mut wizard);
    assert_eq!(left(&wizard), Left::Nothing);

    // An account that may not.
    google.allows(stand_in::ADMIN, true, false);
    upload(&mut wizard);
    let why = wizard.uploaded(App::Alone).unwrap().clone().unwrap_err();
    assert!(why.fault.why.contains("Admin"), "{}", why.fault.why);
    google.allows(stand_in::ADMIN, true, true);

    // A file of another app is not sent.
    let taken = google.bytes_taken();
    wizard.set_app_ids("com.studio.another", "");
    upload(&mut wizard);
    let why = wizard.uploaded(App::Alone).unwrap().clone().unwrap_err();
    assert_eq!(why.fault.short, "Of another app");
    assert_eq!(google.bytes_taken(), taken);

    // An app that Google does not know from here yet: the steps by hand.
    wizard.save().unwrap();
    build(&mut wizard);
    upload(&mut wizard);
    assert_eq!(kind(&wizard, App::Alone), Kind::FirstByHand);
    assert!(!matches!(wizard.stands(Stage::PlayTest), Stands::Wrong(_)));
    assert_eq!(google.bytes_taken(), taken);
}

#[test]
fn a_build_waits_for_no_answer_and_no_upload_has_the_key_in_what_it_says() {
    let (mut wizard, google) = ready("upload-quiet", false);
    google.break_down(true);
    build(&mut wizard);
    assert_eq!(wizard.project().android.build, 1);
    let log = wizard.build_log().join("\n");
    assert!(log.contains("did not say which build numbers"), "{log}");
    upload(&mut wizard);
    let broken = format!("{:?}", wizard.uploaded(App::Alone));
    assert!(broken.contains("Err"), "{broken}");
    google.break_down(false);
    upload(&mut wizard);
    let sent = format!("{:?}", wizard.uploaded(App::Alone));
    assert!(sent.contains("Ok"), "{sent}");

    let folder = wizard.saved_path().unwrap().parent().unwrap().to_owned();
    let secret = common::ACCOUNT.pem();
    let secret = secret.lines().nth(5).unwrap().to_owned();
    let mut said = vec![log, broken, sent, format!("{:?}", wizard.notice)];
    said.push(std::fs::read_to_string(folder.join(FILE_NAME)).unwrap());
    let notes = common::files(&folder.join("cache/android-notes"));
    said.extend(
        notes
            .values()
            .map(|text| String::from_utf8(text.clone()).unwrap()),
    );
    for text in said {
        for hidden in [secret.as_str(), stand_in::ADMIN, "Bearer", "upload_id"] {
            assert!(!text.contains(hidden), "{hidden}: {text}");
        }
    }
}

/// Google over a line that a test holds up at the file's pieces.
struct Held {
    google: Google,
    is_held: Arc<AtomicBool>,
}

impl Asks for Held {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        self.google.ask(request)
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        while piece.method == Method::Put && self.is_held.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.google.send(piece)
    }
}

fn hold(wizard: &mut Wizard, google: &Google, folder: &Path) -> Arc<AtomicBool> {
    let is_held = Arc::new(AtomicBool::new(true));
    let (mut services, _) = common::with_google(&common::Fake::new(&[]), &folder.join("cache"));
    services.asks = Arc::new(Held {
        google: google.clone(),
        is_held: is_held.clone(),
    });
    wizard.set_services(services);
    is_held
}

pub fn open(harness: &mut Harness<'_, State>, title: &str, holds: &str) {
    if !has(harness, holds) {
        harness.get_all_by_label(title).next().unwrap().click();
        harness.run();
    }
}

/// Waits for the upload to be at its file, and draws a frame of it.
fn until_held(harness: &mut Harness<'_, State>) {
    let started = Instant::now();
    while !has(harness, " MB...") {
        assert!(started.elapsed().as_secs() < 60, "it did not begin");
        std::thread::sleep(Duration::from_millis(2));
        harness.step();
    }
}

/// The screens, from the page of the build to the players, at both sizes of the window.
#[test]
fn a_developer_uploads_by_one_button() {
    let (mut wizard, google) = ready("upload-screens", false);
    let folder = wizard.saved_path().unwrap().parent().unwrap().to_owned();
    wizard.set_ticked(&Tick::Made(App::Alone), true);
    wizard.set_ticked(&Tick::Backup, true);
    wizard.check_stage(Stage::StoreKey(GOOGLE)).unwrap();
    wait(&mut wizard);
    wizard.set_build_number(5);
    wizard.save().unwrap();
    let public = || google.shelf(ALONE).tracks["production"][0]["name"].clone();
    wizard.go(Step::Build);
    build(&mut wizard);
    wizard.set_ticked(&Tick::Backup, true);
    let held = hold(&mut wizard, &google, &folder);

    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.run();
    picture(&mut harness, "8-build-upload");
    button(&harness, "Upload to your testers").click();
    harness.step();
    assert_eq!(harness.state().0.step(), Step::Android);
    until_held(&mut harness);
    for _ in 0..60 {
        harness.step();
    }
    picture(&mut harness, "7-upload-going");
    assert!(
        harness.state_mut().0.start_build().is_err(),
        "one at a time"
    );
    button(&harness, "Stop").click();
    for _ in 0..3 {
        harness.step();
    }
    assert!(has(&harness, "Stopping"));
    held.store(false, Ordering::SeqCst);
    frames_until_idle(&mut harness);
    assert!(has(&harness, "nothing in Google Play has changed"));
    assert!(!google.has_open_edit() && google.shelf(ALONE).numbers().is_empty());

    // Each of what may come of it.
    let title = "4. Try it from Google Play";
    let send = |harness: &mut Harness<'_, State>| {
        open(harness, title, "Upload to your testers");
        button(harness, "Upload to your testers").click();
        harness.step();
        frames_until_idle(harness);
        open(harness, title, "Upload to your testers");
    };
    harness.set_size([1000.0, 1300.0].into());
    google.change_shelf(ALONE, |shelf| shelf.is_draft = true);
    send(&mut harness);
    assert!(has(&harness, "waits for you to let it out"));
    picture(&mut harness, "7-upload-draft");
    google.change_shelf(ALONE, |shelf| {
        shelf.is_draft = false;
        shelf.is_in_review = true;
    });
    send(&mut harness);
    assert!(has(&harness, "still being looked at"));
    picture(&mut harness, "7-upload-in-review");
    button(&harness, "Send it now").click();
    harness.step();
    frames_until_idle(&mut harness);
    open(&mut harness, title, "Upload to your testers");
    assert!(has(&harness, "Your testers can have it within minutes"));
    picture(&mut harness, "7-upload-done");
    harness.set_size([720.0, 1300.0].into());
    harness.run();
    picture(&mut harness, "7-upload-done-small");
    harness.set_size([1000.0, 1300.0].into());

    // The players: seen first, and confirmed by the version and who gets it.
    give_policy(&mut harness.state_mut().0);
    for tick in [
        Tick::Testers(App::Alone),
        Tick::Installed(App::Alone),
        Tick::Listing(App::Alone),
        Tick::Questions(App::Alone),
        Tick::ClosedTest(App::Alone),
        Tick::Public(App::Alone),
    ] {
        harness.state_mut().0.set_ticked(&tick, true);
    }
    google.change_shelf(ALONE, |shelf| {
        shelf.have("production", 4, "0.9 (build 4)");
        shelf.is_in_review = false;
        shelf.is_public = true;
    });
    harness.run();
    let title = "8. Update the public game";
    open(&mut harness, title, "See who has which version");
    button(&harness, "See who has which version").click();
    harness.step();
    frames_until_idle(&mut harness);
    open(&mut harness, title, "See who has which version");
    assert!(has(&harness, "Your testers have 1.0 (build 5)"));
    button(&harness, "Update the public game").click();
    harness.step();
    frames_until_idle(&mut harness);
    assert_eq!(public(), "0.9 (build 4)");
    let confirm = |who: &str| format!("Yes: {who} of Space Race");
    labelled_part(&harness, &confirm("every player")).click();
    harness.run();
    // Another choice is confirmed anew.
    labelled(&harness, Role::RadioButton, "1 in 10 players at first").click();
    harness.run();
    picture(&mut harness, "7-upload-public");
    button(&harness, "Update the public game").click();
    harness.step();
    frames_until_idle(&mut harness);
    assert_eq!(public(), "0.9 (build 4)");
    labelled_part(&harness, &confirm("1 in 10 players")).click();
    harness.run();
    button(&harness, "Update the public game").click();
    harness.step();
    frames_until_idle(&mut harness);
    let release = google.shelf(ALONE).tracks["production"][0].clone();
    assert_eq!(release["userFraction"], 0.1);
    open(&mut harness, title, "See who has which version");
    assert!(has(&harness, "10 in 100"));
    picture(&mut harness, "7-upload-public-part");
    harness.set_size([720.0, 1300.0].into());
    harness.run();
    picture(&mut harness, "7-upload-public-small");
}

fn labelled_part<'a>(harness: &'a Harness<'_, State>, words: &'a str) -> egui_kittest::Node<'a> {
    let mut all = harness.query_all_by_label_contains(words);
    all.next().unwrap_or_else(|| panic!("no {words}"))
}

/// Without a key all of it can be done by hand, and nothing nags.
#[test]
fn without_a_key_it_is_done_by_hand() {
    let (mut wizard, _) = ready("upload-no-key", false);
    wizard.give_store_key(GOOGLE, None).unwrap();
    let key = Stage::StoreKey(GOOGLE);
    assert_eq!(wizard.stands(key), Stands::ToDo);
    wizard.set_ticked(&Tick::ByHand, true);
    assert!(matches!(wizard.stands(key), Stands::Done(_)));
    build(&mut wizard);
    assert!(wizard.cannot_upload().is_some() && wizard.upload(false).is_err());
    wizard.set_ticked(&Tick::Made(App::Alone), true);
    wizard.set_ticked(&Tick::Backup, true);
    wizard.go(Step::Android);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([1000.0, 1300.0].into());
    harness.run();
    assert!(has(&harness, "Save and publish") && has(&harness, "Start rollout"));
    assert!(!has(&harness, "Upload to your testers"));
    picture(&mut harness, "7-upload-by-hand");
}
