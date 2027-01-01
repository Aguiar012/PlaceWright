//! What a game shows and answers in Google Play: its privacy policy, its page with the
//! pictures, and the answers to Google's questions. Every id and name here is made up.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use placewright_pack::image::encode_png;
use placewright_packager::project::{self, StorePage, FILE_NAME};
use placewright_packager::store_page::pictures::Kind as Picture;
use placewright_packager::store_page::policy;
use placewright_payments::google_play::stand_in::Google;
use placewright_payments::google_play::upload::page::How;
use placewright_payments::google_play::upload::Kind;
use placewright_payments::{Asks, Piece, Reply, Request, Took};
use placewright_wizard::{App, Stage, Stands, Step, Tick, Wizard};

use crate::android_step::{frames_until_idle, has, save, wait};
use crate::common;
use crate::screens::{button, harness, labelled, picture, State, TestDialogs};
use crate::uploads::{build, open, ready, ALONE, CLIENT};

const ADDRESS: &str = "https://policy.example.com/";

/// Google, and a web host beside it that has one page.
struct Web {
    google: Google,
    page: Arc<Mutex<Option<String>>>,
}

impl Asks for Web {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        if request.address != ADDRESS {
            return self.google.ask(request);
        }
        let page = self.page.lock().unwrap().clone();
        Ok(Reply {
            status: if page.is_some() { 200 } else { 404 },
            body: page.unwrap_or_default(),
        })
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        self.google.send(piece)
    }
}

fn with_host(wizard: &mut Wizard, google: &Google) -> Arc<Mutex<Option<String>>> {
    let page = Arc::new(Mutex::new(None));
    let folder = folder_of(wizard);
    let (mut services, _) = common::with_google(&common::Fake::new(&[]), &folder.join("cache"));
    services.asks = Arc::new(Web {
        google: google.clone(),
        page: page.clone(),
    });
    wizard.set_services(services);
    page
}

fn folder_of(wizard: &Wizard) -> PathBuf {
    wizard.saved_path().unwrap().parent().unwrap().to_owned()
}

/// A picture of a made-up game: a sky over a ground, with a few blocks.
fn view(folder: &Path, name: &str, [width, height]: [u32; 2], tint: u8) -> PathBuf {
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (across, down) = (x * 12 / width, y * 12 / height);
            let is_block =
                down > 4 && down < 9 && (across + u32::from(tint) / 40).is_multiple_of(4);
            rgba.extend(match (is_block, down < 7) {
                (true, _) => [200, tint, 60, 255],
                (false, true) => [90, 160, 255 - (y * 90 / height) as u8, 255],
                (false, false) => [70, 140 + (x * 40 / width) as u8, 80, 255],
            });
        }
    }
    let path = folder.join(name);
    std::fs::write(&path, encode_png(width, height, &rgba).unwrap()).unwrap();
    path
}

fn texts() -> StorePage {
    StorePage {
        short: Some("Race your friends through the stars".to_owned()),
        description: Some("Pick a ship, and be the first through every gate.".to_owned()),
        developer: Some("A Studio".to_owned()),
        contact: Some("help@example.com".to_owned()),
        ..StorePage::default()
    }
}

fn ready_page(wizard: &mut Wizard) {
    wizard.set_store_page(texts());
    wizard.make_picture(Picture::Icon).unwrap();
    wizard.make_picture(Picture::Banner).unwrap();
    let folder = folder_of(wizard);
    for (at, tint) in [90, 130].into_iter().enumerate() {
        let shot = view(&folder, &format!("shot {at}.png"), [1280, 720], tint);
        wizard.add_screenshot(&shot).unwrap();
    }
}

#[test]
fn the_policy_follows_the_game_until_the_developer_changes_it() {
    let (mut wizard, google) = ready("page-policy", false);
    let host = with_host(&mut wizard, &google);
    let stands = |wizard: &Wizard| wizard.stands(Stage::Policy);
    assert_eq!(stands(&wizard), Stands::Later("After the build"));
    build(&mut wizard);
    assert_eq!(stands(&wizard), Stands::ToDo);
    wizard.set_store_page(texts());
    assert_eq!(stands(&wizard), Stands::Part(1, 4));
    let path = wizard.write_policy().unwrap();
    assert_eq!(Some(&path), wizard.policy_file().as_ref());
    wizard.set_ticked(&Tick::PolicyRead, true);
    assert_eq!(stands(&wizard), Stands::Part(3, 4));

    // Its address, and what is at it.
    assert!(wizard.check_policy_address().is_err());
    let mut page = wizard.project().store_page.clone();
    page.privacy_policy = Some(ADDRESS.to_owned());
    wizard.set_store_page(page);
    assert_eq!(stands(&wizard), Stands::Done(String::new()));
    let text = std::fs::read_to_string(&path).unwrap();
    for (there, wanted) in [
        (None, Err("no page")),
        (
            Some("<html>Another page</html>".to_owned()),
            Err("not the policy"),
        ),
        (Some(text.replace('\n', "\r\n")), Ok(())),
        // One whose host put something of its own in it, as Netlify does.
        (
            Some(
                text.replace("<head>", "<head>\n<!-- Hosted for <b>free</b> -->")
                    .replace("</body>", "<SCRIPT>if (1 < 2) go();</SCRIPT></body>"),
            ),
            Ok(()),
        ),
        // An older one.
        (
            Some(text.replace("Last changed on", "Last changed before")),
            Err("not the policy"),
        ),
    ] {
        *host.lock().unwrap() = there;
        wizard.check_policy_address().unwrap();
        wait(&mut wizard);
        match (wizard.policy_found().unwrap(), wanted) {
            (Ok(()), Ok(())) => {}
            (Err(why), Err(wanted)) => assert!(why.contains(wanted), "{why}"),
            (found, wanted) => panic!("{found:?}, and not {wanted:?}"),
        }
    }

    // A game that does something else has another policy, which is to be read anew.
    wizard.set_android(true, true);
    assert_eq!(stands(&wizard), Stands::Behind);
    wizard.write_policy().unwrap();
    assert_eq!(wizard.store_page().policy, policy::Stands::Current);
    assert!(!wizard.is_ticked(&Tick::PolicyRead));
    // What the developer wrote stays, whatever the game does.
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replace("How you have", "The way you have") + "\n<!-- mine -->",
    )
    .unwrap();
    wizard.set_android(true, false);
    assert_eq!(wizard.store_page().policy, policy::Stands::Own);

    // The answers give Google the same address.
    let [_, (_, safety), ..] = wizard.google_answers(App::Client);
    assert!(safety.iter().any(|one| one.answer.contains(ADDRESS)));
}

#[test]
fn the_page_goes_to_each_app_and_takes_the_place_of_nothing_unasked() {
    let (mut wizard, google) = ready("page-send", true);
    let stands = |wizard: &Wizard| wizard.stands(Stage::StorePage);
    assert_eq!(stands(&wizard), Stands::Later("After the build"));
    assert!(wizard.send_page().is_err(), "nothing is there to send");
    ready_page(&mut wizard);
    let looked = wizard.store_page();
    assert!(looked.wrongs.is_empty(), "{:?}", looked.wrongs);
    assert_eq!(stands(&wizard), Stands::Part(3, 5));

    // One app has a contact address from Play Console.
    let theirs = |id: &str| google.shelf(id).contact.get("contactEmail").cloned();
    google.change_shelf(CLIENT, |shelf| {
        let mail = "me@example.com".to_owned();
        shelf.contact.insert("contactEmail".to_owned(), mail);
    });
    wizard.send_page().unwrap();
    wait(&mut wizard);
    let sent = wizard.page_sent(App::Alone).unwrap().as_ref().unwrap();
    assert!(!sent.changed.is_empty());
    assert_eq!(
        google.shelf(ALONE).images["en-GB/phoneScreenshots"].len(),
        2
    );
    let kind = |wizard: &Wizard| {
        let came = wizard.page_sent(App::Client).unwrap();
        came.as_ref().unwrap_err().kind
    };
    assert_eq!(kind(&wizard), Kind::Differs);
    assert_eq!(theirs(CLIENT).unwrap(), "me@example.com");
    assert_eq!(stands(&wizard), Stands::Part(4, 5));

    // What was allowed stays so when Google asks another thing.
    google.change_shelf(CLIENT, |shelf| shelf.is_in_review = true);
    let replaces = How {
        replaces: true,
        ..How::default()
    };
    wizard.send_page_anyway(App::Client, replaces).unwrap();
    wait(&mut wizard);
    assert_eq!(kind(&wizard), Kind::InReview);
    let anew = How {
        anew: true,
        ..How::default()
    };
    wizard.send_page_anyway(App::Client, anew).unwrap();
    wait(&mut wizard);
    assert!(wizard.page_sent(App::Client).unwrap().is_ok());
    assert_eq!(theirs(CLIENT).unwrap(), "help@example.com");
    assert!(!google.has_open_edit());
    assert_eq!(stands(&wizard), Stands::Done(String::new()));

    // A change is to be sent, and only it is.
    google.change_shelf(CLIENT, |shelf| shelf.is_in_review = false);
    wizard.remove_screenshot(0).unwrap();
    assert!(wizard.cannot_send_page().is_some(), "one is too few");
    let folder = folder_of(&wizard);
    let shot = view(&folder, "another.png", [1280, 720], 200);
    wizard.add_screenshot(&shot).unwrap();
    assert_eq!(stands(&wizard), Stands::Behind);
    wizard.send_page().unwrap();
    wait(&mut wizard);
    let sent = wizard.page_sent(App::Client).unwrap().as_ref().unwrap();
    assert_eq!(sent.changed.len(), 1);

    // The texts are of the project, and go with it.
    save(&mut wizard, &folder);
    let text = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap();
    let project = project::parse(&folder.join(FILE_NAME), &text).unwrap();
    assert_eq!(&project.store_page, &wizard.project().store_page);
}

/// Two apps of one game have two names, each where it is copied from, in what is sent and in
/// the file, which has neither that is made up.
#[test]
fn each_of_two_apps_has_its_own_name() {
    let (mut wizard, google) = ready("page-names", true);
    ready_page(&mut wizard);
    let names = |wizard: &Wizard| [App::Alone, App::Client].map(|app| wizard.app_name(app));
    let [alone, client] = names(&wizard);
    assert_eq!(client, format!("{alone} Online"));
    assert_eq!(wizard.project().store_page, texts(), "nothing was typed");
    let long = "Baseplate - PlaceWright Demo";
    wizard.set_app_name(App::Alone, long.to_owned());
    assert_eq!(names(&wizard), [long, "Baseplate - PlaceWright Online"]);
    wizard.set_app_name(App::Client, format!("{} ", long.to_uppercase()));
    assert!(wizard.cannot_send_page().is_some(), "they are the same");
    wizard.set_app_name(App::Client, "Plates Together".to_owned());
    wizard.send_page().unwrap();
    wait(&mut wizard);
    for (app, id, name) in [
        (App::Alone, ALONE, long),
        (App::Client, CLIENT, "Plates Together"),
    ] {
        assert!(wizard.page_sent(app).unwrap().is_ok());
        let listing = format!("{:?}", google.shelf(id));
        assert!(listing.contains(name), "{listing}");
    }
    wizard.set_app_name(App::Client, String::new());
    assert_eq!(names(&wizard)[1], "Baseplate - PlaceWright Online");

    wizard.go(Step::Android);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([1000.0, 1700.0].into());
    harness.run();
    // Each app is in a box of its own, which says which it is and has steps of its own.
    let apps = "2. The app at Google Play";
    open(&mut harness, apps, "Open the sign-up");
    for title in ["App 1 of 2: Single-player game", "App 2 of 2: Client"] {
        assert!(has(&harness, title), "{title}");
    }
    picture(&mut harness, "7-two-apps");
    harness.get_all_by_label(apps).next().unwrap().click();
    harness.run();
    let page = "6. Your page in Google Play";
    open(&mut harness, page, "Send the page to Google Play");
    // The client's is as long as Google takes, and the other has room.
    type_in(&mut harness, "Client name", Role::TextInput, "!");
    type_in(&mut harness, "Single-player name", Role::TextInput, "!");
    picture(&mut harness, "7-page-two-apps");
    let [alone, client] = names(&harness.state().0);
    assert!(
        alone.contains('!') && alone.len() == long.len() + 1,
        "{alone}"
    );
    assert_eq!(client, "Baseplate - PlaceWright Online");
}

fn pictures_of(folder: &Path) -> [PathBuf; 3] {
    [
        view(folder, "banner from me.png", [1600, 900], 180),
        view(folder, "shot one.png", [1280, 720], 90),
        view(folder, "shot two.png", [1280, 720], 140),
    ]
}

fn type_in(harness: &mut Harness<'_, State>, name: &str, role: Role, text: &str) {
    let field = labelled(harness, role, name);
    field.focus();
    field.type_text(text);
    harness.run();
}

/// The screens of both stages, empty and done, in both sizes, and what Google's questions are
/// answered with.
#[test]
fn a_developer_makes_the_page_from_nothing() {
    let (mut wizard, google) = ready("page-screens", false);
    let folder = folder_of(&wizard);
    let host = with_host(&mut wizard, &google);
    build(&mut wizard);
    wizard.check_stage(Stage::StoreKey("google-play")).unwrap();
    wait(&mut wizard);
    for tick in [
        Tick::Made(App::Alone),
        Tick::Backup,
        Tick::Released(App::Alone),
        Tick::Testers(App::Alone),
        Tick::Installed(App::Alone),
    ] {
        wizard.set_ticked(&tick, true);
    }
    wizard.save().unwrap();
    wizard.go(Step::Android);
    let [banner, one, two] = pictures_of(&folder);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([1000.0, 1300.0].into());
    harness.run();
    let (policy, page) = ("5. Privacy policy", "6. Your page in Google Play");
    open(&mut harness, policy, "Write my privacy policy");
    picture(&mut harness, "7-policy-empty");

    type_in(&mut harness, "Your name", Role::TextInput, "A Studio");
    type_in(
        &mut harness,
        "Email for players",
        Role::TextInput,
        "help@example.com",
    );
    button(&harness, "Write my privacy policy").click();
    harness.run();
    let opened = harness.state().1.pages.last().unwrap().clone();
    assert!(
        opened.starts_with("file:///") && opened.ends_with("privacy-policy/index.html"),
        "{opened}"
    );
    assert!(has(&harness, "fits what your game does"));
    let read = "I have read it, and what it says is so";
    labelled(&harness, Role::CheckBox, read).click();
    harness.run();
    type_in(
        &mut harness,
        "Address of the policy",
        Role::TextInput,
        ADDRESS,
    );
    let written = harness.state().0.policy_file().unwrap();
    *host.lock().unwrap() = Some(std::fs::read_to_string(written).unwrap());
    open(&mut harness, policy, "See whether it opens");
    button(&harness, "See whether it opens").click();
    harness.step();
    frames_until_idle(&mut harness);
    open(&mut harness, policy, "See whether it opens");
    picture(&mut harness, "7-policy-done");
    assert!(has(&harness, "It opens."));
    harness.get_all_by_label(policy).next().unwrap().click();
    harness.run();

    // The page: no player that runs is there, so the screenshots are the developer's.
    open(&mut harness, page, "Make the pictures for me");
    harness.set_size([1000.0, 1700.0].into());
    harness.run();
    picture(&mut harness, "7-page-empty");
    type_in(
        &mut harness,
        "In one sentence",
        Role::TextInput,
        &"Race ".repeat(20),
    );
    assert!(has(&harness, "99 of 80"));
    button(&harness, "Make the pictures for me").click();
    harness.step();
    frames_until_idle(&mut harness);
    open(&mut harness, page, "Add a screenshot...");
    assert!(has(&harness, "Not made: "));
    for shot in [one, two] {
        harness.state_mut().1.picture = Some(shot);
        button(&harness, "Add a screenshot...").click();
        harness.run();
    }
    harness.state_mut().1.picture = Some(banner);
    let replace = "Replace the banner";
    labelled(&harness, Role::Button, replace).click();
    harness.run();
    assert!(harness.state().0.store_page().banner.is_some());
    picture(&mut harness, "7-page-half");
    harness.state_mut().0.set_store_page(StorePage {
        privacy_policy: Some(ADDRESS.to_owned()),
        ..texts()
    });
    google.change_shelf(ALONE, |shelf| {
        let mail = "me@example.com".to_owned();
        shelf.contact.insert("contactEmail".to_owned(), mail);
    });
    harness.run();
    let send = "Send the page to Google Play";
    button(&harness, send).click();
    harness.step();
    frames_until_idle(&mut harness);
    open(&mut harness, page, send);
    assert!(has(&harness, "put there by somebody"));
    picture(&mut harness, "7-page-differs");
    button(&harness, "Replace what is there").click();
    harness.step();
    frames_until_idle(&mut harness);
    open(&mut harness, page, send);
    assert!(has(&harness, "Google Play has your page."));
    picture(&mut harness, "7-page-done");
    harness.set_size([720.0, 1800.0].into());
    harness.run();
    picture(&mut harness, "7-page-done-small");
    harness.get_all_by_label(page).next().unwrap().click();
    harness.run();

    // The questions that are left, with their answers.
    harness.set_size([1000.0, 1300.0].into());
    harness.run();
    open(&mut harness, "7. Go public", "Open App content");
    for group in ["Data safety", "Target audience"] {
        harness.get_by_label(group).click();
        harness.run();
    }
    assert!(has(&harness, ADDRESS));
    picture(&mut harness, "7-public-answers");
}

/// What the developer is told of deleting accounts: the page on their server, what the scripts
/// saved that goes with an account, and what cannot be told.
#[test]
fn the_developer_reads_how_accounts_are_deleted() {
    let (mut wizard, _) = ready("page-deletion", true);
    let folder = folder_of(&wizard);
    let saves = "local data = game:GetService('DataStoreService')\n\
                 data:GetDataStore('Coins'):SetAsync('player-' .. player.UserId, 1)\n\
                 data:GetDataStore('Names'):SetAsync(player.Name, 1)";
    let place = common::place_with_script(&folder, "Saves.rbxlx", saves);
    wizard.add_place(&place).unwrap();
    let mut logins = wizard.project().logins.clone();
    logins.email = true;
    wizard.set_logins(logins);
    save(&mut wizard, &folder);
    build(&mut wizard);
    wizard.go(Step::Android);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([900.0, 2000.0].into());
    harness.run();
    let policy = (1..9)
        .map(|n| format!("{n}. Privacy policy"))
        .find(|title| has(&harness, title));
    open(&mut harness, &policy.unwrap(), "Write my privacy policy");
    assert!(has(&harness, "Players can delete their account themselves"));
    assert!(has(&harness, "/delete-account"));
    assert!(has(&harness, "only known as the game runs"));
    assert!(has(&harness, ":3: SetAsync"));
    let fold = "What your scripts saved that is erased with it";
    harness.get_by_label(fold).click();
    harness.run();
    picture(&mut harness, "7-policy-deletion");
    assert!(has(&harness, "player-{UserId}"));
}
