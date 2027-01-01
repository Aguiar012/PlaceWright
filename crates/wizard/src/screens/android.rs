//! The Android step: what Android and Google need of the developer, a stage at a time. Each
//! says what to look for on Google's page and not only where it is, as menus move.

use eframe::egui::{self, Ui};
use placewright_packager::project::Fingerprints;
use placewright_payments::google_play::upload::{
    Kind, Left, Out, Refused, Released, Standing, To, MOST_NOTES,
};

use super::setup::{page, Steps, FIELD, NAMES};
use super::Dialogs;
use crate::state::{capitalise, AndroidClient, App, Stage, Step, Tick, Wizard, FIRST_PART};
use crate::style;

const ID_WIDTH: f32 = 260.0;

const KEY_HELP: &str = "Android takes an update only from the key that signed what is installed. \
    The build makes the key once and uses it ever after. Keep it private: whoever has it can sign \
    an update as you. Google Play asks for its fingerprints, and so does Google Login.";

/// What letting the key go means, said beside the tick that it waits for.
const LET_GO: &str =
    "Players who have the game can then never be given an update: they would have \
    to remove it, with their saves, and install it anew. Do this only if nobody has the game yet, \
    or the key is lost for good.";

const SIGN_UP: &str = "https://play.google.com/console/signup";
const CONSOLE: &str = "https://play.google.com/console/developers";
const TESTING: &str = "https://play.google.com/console/developers/app/tracks/internal-testing";
const APP_SIGNING: &str = "https://play.google.com/console/developers/app/protect-with-play";
pub(super) const LISTING: &str =
    "https://play.google.com/console/developers/app/main-store-listing";
const CONTENT: &str = "https://play.google.com/console/app/app-content/summary";
const CLOSED_TEST: &str = "https://play.google.com/console/developers/app/closed-testing";
const DASHBOARD: &str = "https://play.google.com/console/developers/app/app-dashboard";
const PRODUCTION: &str = "https://play.google.com/console/developers/app/tracks/production";
pub(super) const PUBLISHING: &str = "https://play.google.com/console/developers/app/publishing";
/// What the URL of an app's dashboard looks like. Its numbers are made up.
const DASHBOARD_EXAMPLE: &str =
    "https://play.google.com/console/u/0/developers/1234567890123456789/app/4971234567890123456/app-dashboard";
const NEW_PROJECT: &str = "https://console.cloud.google.com/projectcreate";
const BRANDING: &str = "https://console.cloud.google.com/auth/branding";
const AUDIENCE: &str = "https://console.cloud.google.com/auth/audience";
const CLIENTS: &str = "https://console.cloud.google.com/auth/clients";

pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Android");
    style::space_group(ui);
    style::card(ui, |ui| published(ui, wizard));
    style::space_group(ui);
    style::card(ui, |ui| {
        let place = wizard.notes_place();
        ui.horizontal(|ui| {
            style::card_title(ui, "Step by step");
            let help = format!(
                "Do the stages from top to bottom. The one to do now is open, and one that is \
                 done folds shut. Nothing tells us what you did on Google's pages, so you tick it \
                 here. Ticks, addresses and SHA-1s are kept {place}, and never in the project \
                 file."
            );
            style::help_mark(ui, &help);
        });
        style::text(ui, &wizard.android_left());
        ui.separator();
        let stages = wizard.android_stages();
        super::setup::show(ui, wizard, dialogs, stages);
    });
}

/// Whether the game is to be in Google Play, which brings most of the stages, and what that
/// takes of the developer.
fn published(ui: &mut Ui, wizard: &mut Wizard) {
    style::card_title(ui, "How will players get your game?");
    let sells = wizard.sells_through_play();
    let was = wizard.publishes_on_play();
    let mut on_play = was;
    ui.add_enabled_ui(!sells, |ui| {
        ui.radio_value(&mut on_play, true, "Publish on Google Play");
        ui.radio_value(&mut on_play, false, "Just an APK to share");
    });
    if on_play != was {
        wizard.set_publishes_on_play(on_play);
    }
    if sells {
        style::muted(
            ui,
            "Your game sells through Google Play, so it has to be there.",
        );
    }
    style::muted(
        ui,
        match on_play {
            true => {
                "Google asks for $25, once. Have at hand: a Google account, an Android phone, and \
                 an identity card, which Google checks. Setting it up takes some hours of yours. \
                 Google's own checks take days, so begin early."
            }
            false => {
                "An APK is a file that players install themselves. It costs nothing, and the \
                 build makes it. You can choose Google Play later."
            }
        },
    );
}

/// Says that something is in this step, with a button that leads to it.
pub(super) fn to_android(ui: &mut Ui, wizard: &mut Wizard, why: &str) {
    style::muted(ui, why);
    let able = wizard.can_reach(Step::Android);
    if style::secondary_button(ui, "Go to Android", able).clicked() {
        wizard.go(Step::Android);
    }
}

/// What a stage of this step alone holds.
pub(super) fn stage(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, stage: Stage) {
    match stage {
        Stage::App => app(ui, wizard, dialogs),
        Stage::PlayApp => play_app(ui, wizard, dialogs),
        Stage::PlayTest => play_test(ui, wizard, dialogs),
        Stage::GoogleClients => google_clients(ui, wizard, dialogs),
        Stage::AndroidClients => android_clients(ui, wizard, dialogs),
        Stage::Payout => payout(ui, wizard, dialogs),
        Stage::Policy => super::store_page::policy(ui, wizard, dialogs),
        Stage::StorePage => super::store_page::listing(ui, wizard, dialogs),
        Stage::GoPublic => go_public(ui, wizard, dialogs),
        Stage::PublicUpdate => public_update(ui, wizard, dialogs),
        _ => {}
    }
}

pub(super) fn tick(ui: &mut Ui, wizard: &mut Wizard, tick: &Tick, what: &str) {
    let was = wizard.is_ticked(tick);
    let mut on = was;
    ui.checkbox(&mut on, what);
    if on != was {
        wizard.set_ticked(tick, on);
    }
}

/// Draws something for each app made, in a box of its own with its name where there are two.
pub(super) fn for_each_app(
    ui: &mut Ui,
    wizard: &mut Wizard,
    mut add: impl FnMut(&mut Ui, &mut Wizard, App),
) {
    let apps = wizard.apps();
    for (at, (app, _)) in apps.iter().enumerate() {
        ui.push_id(app, |ui| {
            if apps.len() == 1 {
                return add(ui, wizard, *app);
            }
            let title = format!("App {} of {}: {}", at + 1, apps.len(), app.title());
            let name = wizard.app_name(*app);
            style::part(ui, &title, name.trim(), |ui| add(ui, wizard, *app));
        });
    }
}

/// The apps' ids, the key and the build number.
fn app(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let (alone, client) = wizard.android();
    let android = wizard.project().android.clone();
    let mut ids = [android.standalone_id, android.client_id].map(Option::unwrap_or_default);
    for ((made, name, example), id) in [
        (alone, "Single-player app id", "com.studio.mygame"),
        (client, "Client app id", "com.studio.mygame.online"),
    ]
    .into_iter()
    .zip(&mut ids)
    {
        if !made {
            continue;
        }
        let help = "What phones and Google Play know the app by. Players see it only in the \
                    address of its page. No other app may have it, so it often begins with the \
                    name of a site of yours, turned around. The single-player game and the client \
                    are two apps, each with its own.";
        style::setting(ui, name, NAMES, help, |ui, label| {
            let field = egui::TextEdit::singleline(id)
                .hint_text(example)
                .desired_width(ID_WIDTH);
            ui.add(field).labelled_by(label.id).on_hover_text(help);
        });
    }
    wizard.set_app_ids(&ids[0], &ids[1]);
    style::warning_text(
        ui,
        "Change it now if you want another: once the game is published it can never change.",
    );
    if matches!(wizard.signing_key(), Ok(None)) {
        tick(ui, wizard, &Tick::Ids, "This is what I want");
    }
    key(ui, wizard, dialogs);
    style::fold(ui, "Build number", |ui| {
        let mut build = wizard.project().android.build;
        let help = "Google Play takes each number once, and a phone installs no lower one over a \
                    higher. It goes up by itself: with the key that uploads your game, a build \
                    asks Google Play which number is free. Players see the version, in the Game \
                    step.";
        style::setting(ui, "Next build", NAMES, help, |ui, label| {
            let number = egui::DragValue::new(&mut build).speed(0.1);
            ui.add(number).labelled_by(label.id).on_hover_text(help);
        });
        wizard.set_build_number(build);
    });
}

/// The apps in Play Console, and where they are there.
fn play_app(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let mut steps = Steps::default();
    steps.say(
        ui,
        "Make a developer account, if you have none. At the end Google asks for $25 and for your \
         identity card. Until it has checked that, some of what follows may be locked.",
    );
    page(ui, dialogs, "Open the sign-up", SIGN_UP);
    let is_both = wizard.apps().len() > 1;
    if is_both {
        steps.say(
            ui,
            "Create two apps, one for each version of your game. Do all of the first box, and then \
             all of the second:",
        );
    }
    for_each_app(ui, wizard, |ui, wizard, app| {
        // Each box has steps of its own.
        let mut steps = match is_both {
            true => Steps::default(),
            false => steps.clone(),
        };
        steps.say(
            ui,
            "Click `Create app`, above the list of your apps. This site is called Play Console.",
        );
        page(ui, dialogs, "Open Play Console", CONSOLE);
        steps.say(
            ui,
            "Copy these two into the boxes of the same names, and choose `Game` and `Free`:",
        );
        super::store_page::title(ui, wizard, app, "App name", true);
        match wizard.app_id(app) {
            Some(id) => style::copy_line(ui, "Package name", NAMES, &id),
            None => drop(style::warning_text(
                ui,
                "Give the app's id in stage 1 first.",
            )),
        }
        style::muted(
            ui,
            "If Google says that the package name is taken, change the app id in stage 1 and \
             copy it again.",
        );
        steps.say(
            ui,
            "Under `Declarations` tick every box, and click `Create app`.",
        );
        steps.say(
            ui,
            "Google now shows the dashboard of your new app. Click the address bar of your \
             browser, copy the URL of that page, and paste it here. The buttons in the stages \
             below then open the right pages of this app:",
        );
        console_page(ui, wizard, app);
        if wizard.console_page(app).is_none() {
            tick(
                ui,
                wizard,
                &Tick::Made(app),
                "I created the app, and do not want to give its URL",
            );
        }
    });
}

/// The field for the address of an app's page.
fn console_page(ui: &mut Ui, wizard: &mut Wizard, app: App) {
    let help = "Any page of this app in Play Console does: its URL has /developers/ and /app/ in \
                it, each with a long number after it. Without it the buttons below open a list of \
                your apps to choose from. It is kept on this computer, and not in the project \
                file.";
    let memory = ui.scope_id().with("address");
    let mut why = None;
    style::setting(ui, "URL of its dashboard", NAMES, help, |ui, label| {
        if let Some(page) = wizard.console_page(app).map(str::to_owned) {
            style::done_text(ui, "Given");
            let forget = style::ghost_button(ui, "Forget it");
            if forget.on_hover_text(page).clicked() {
                // There is nothing in an empty one to refuse.
                let _ = wizard.set_console_page(app, "");
            }
            return;
        }
        let typed = ui.data(|data| data.get_temp::<String>(memory));
        let mut typed = typed.unwrap_or_default();
        let field = egui::TextEdit::singleline(&mut typed)
            .hint_text(DASHBOARD_EXAMPLE)
            .desired_width(f32::INFINITY);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
        if !typed.trim().is_empty() {
            match wizard.set_console_page(app, &typed) {
                Ok(()) => typed.clear(),
                Err(wrong) => why = Some(wrong),
            }
        }
        ui.data_mut(|data| data.insert_temp(memory, typed));
    });
    if let Some(why) = why {
        style::warning_text(ui, why);
    }
}

/// A release to testers: with the key one button, and without it by hand.
fn play_test(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::text(
        ui,
        "Before everybody can have the game, you and people you name install it from Google Play. \
         Google calls this internal testing.",
    );
    let sends = wizard.can_upload();
    if sends {
        whats_new(ui, wizard);
        let cannot = wizard.cannot_upload();
        ui.horizontal(|ui| {
            let able = cannot.is_none() && wizard.setting_up().is_none();
            let help = "Sends the last build to Google Play and releases it to the testers you \
                        named there. Nobody else gets it.";
            let is_sent = wizard.apps().iter().all(|(app, _)| {
                let came = wizard.uploaded(*app);
                came.is_some_and(Result::is_ok)
            });
            let text = "Upload to your testers";
            let button = match is_sent {
                true => style::secondary_button(ui, text, able),
                false => style::primary_button(ui, text, able),
            };
            if style::hover(button, help).clicked() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.upload(false);
            }
            if let Some(why) = &cannot {
                style::muted(ui, why);
            }
        });
        if wizard.apps().len() > 1 {
            ui.separator();
        }
    } else {
        style::muted(
            ui,
            "With the key of the stage above, PlaceWright does the upload for you. Without it:",
        );
    }
    for_each_app(ui, wizard, |ui, wizard, app| {
        let mut steps = Steps::default();
        let came = wizard.uploaded(app).cloned();
        let by_hand = matches!(&came, Some(Err(refused)) if refused.kind == Kind::FirstByHand);
        if let Some(came) = &came {
            came_of(ui, wizard, dialogs, app, came);
        }
        if !sends || by_hand {
            upload_by_hand(ui, wizard, dialogs, &mut steps, app);
        } else {
            style::fold(ui, "Upload it by hand", |ui| {
                upload_by_hand(ui, wizard, dialogs, &mut Steps::default(), app);
            });
        }
        steps.say(
            ui,
            "Open the tab `Testers` and click `Create email list`. Add the address of the Google \
             account on your phone, and those of your testers, and save.",
        );
        let address = wizard.own_page(TESTING, Some(app));
        page(ui, dialogs, "Open the testers", &address);
        steps.say(
            ui,
            "Tick the new list, and save again. Until a list is ticked nobody gets the game.",
        );
        let testers = "My list of testers is ticked";
        tick(ui, wizard, &Tick::Testers(app), testers);
        steps.say(
            ui,
            "Click `Copy link` at the bottom of that page. Visit the link on your phone, click \
             `Accept invite`, and then `Download test app`.",
        );
        page(ui, dialogs, "Open the testers", &address);
        let installed = Tick::Installed(app);
        if !wizard.is_ticked(&installed) {
            style::error_text(
                ui,
                "The `Download test app` link may say Not found for several hours after your first \
                 release. This is normal: wait, and keep trying.",
            );
        }
        tick(ui, wizard, &installed, "I installed it from Google Play");
        steps.say(
            ui,
            "Send the same link to your testers. Google does not email them.",
        );
    });
}

/// How the last build is put in Google Play without the key.
fn upload_by_hand(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    steps: &mut Steps,
    app: App,
) {
    let (file, built) = (wizard.bundle(app), wizard.is_built(app));
    steps.say(
        ui,
        match built {
            true => "This is the file for Google Play, which the build made:",
            false => "Build the game in the last step. It makes this file for Google Play:",
        },
    );
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        if style::secondary_button(ui, "Open its folder", built).clicked() {
            dialogs.open_folder(file.parent().unwrap_or(&file));
        }
        style::path_line(ui, &file);
    });
    steps.say(
        ui,
        "Click `Create new release`. A page with a place for files opens.",
    );
    let address = wizard.own_page(TESTING, Some(app));
    page(ui, dialogs, "Open Internal testing", &address);
    steps.say(
        ui,
        "Drop the file there, and wait until it is in the list. Warnings about a deobfuscation \
         file and debug symbols do no harm.",
    );
    steps.say(ui, LAST_BUTTON);
    tick(
        ui,
        wizard,
        &Tick::Released(app),
        "The release is rolled out",
    );
}

/// What lets a release out, which Google's pages do not call the same everywhere.
const LAST_BUTTON: &str = "Click `Next`, and on the page after it the last button, at the bottom \
                           right. Google calls it `Start rollout`, or `Save and publish`. Confirm \
                           it if Google asks.";

/// What is new in the release, which its players read.
fn whats_new(ui: &mut Ui, wizard: &mut Wizard) {
    let help = format!(
        "What players read about this release in Google Play, in the language of the game's page. \
         {MOST_NOTES} characters at most. Leave it empty if there is nothing to say."
    );
    let mut notes = wizard.release_notes().to_owned();
    style::setting(ui, "What is new", NAMES, &help, |ui, label| {
        let field = egui::TextEdit::multiline(&mut notes)
            .hint_text("Optional")
            .desired_rows(2)
            .desired_width(FIELD);
        let field = ui.add(field).labelled_by(label.id);
        if style::hover(field, &help).changed() {
            wizard.set_release_notes(notes);
        }
    });
}

/// What came of sending an app, where there is more to it than what is wrong: the stage's own
/// line says that.
fn came_of(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    app: App,
    came: &Result<Released, Refused>,
) {
    let released = match came {
        Ok(released) => released,
        Err(refused) => {
            match refused.kind {
                Kind::Number => to_build(ui, wizard),
                Kind::Stopped => drop(style::muted(ui, &refused.fault.why)),
                Kind::FirstByHand => drop(style::warning_text(ui, &refused.fault.why)),
                Kind::InReview => {
                    style::warning_text(ui, &refused.fault.why);
                    let able = wizard.cannot_upload().is_none() && wizard.setting_up().is_none();
                    if style::secondary_button(ui, "Send it now", able).clicked() {
                        // A refusal is shown by the notice it sets.
                        let _ = wizard.upload(true);
                    }
                }
                // A release has no page to differ.
                Kind::Differs | Kind::Other => {}
            }
            return;
        }
    };
    let name = &released.name;
    match released.left {
        Left::Nothing => drop(style::done_text(
            ui,
            &format!(
                "Google Play has {name}. Your testers can have it within minutes, and after the \
                 very first release within some hours."
            ),
        )),
        Left::RollOut => {
            style::warning_text(
                ui,
                &format!(
                    "Google Play has {name}, and waits for you to let it out: until the app's first \
                     release it takes that from nobody else. On this page open the draft {name}. \
                     {LAST_BUTTON}"
                ),
            );
            let address = wizard.own_page(TESTING, Some(app));
            page(ui, dialogs, "Open Internal testing", &address);
            tick(
                ui,
                wizard,
                &Tick::Released(app),
                "The release is rolled out",
            );
        }
        Left::SendForReview => send_for_review(ui, wizard, dialogs, app, name),
    }
    symbols(ui, released);
}

fn send_for_review(ui: &mut Ui, wizard: &Wizard, dialogs: &mut dyn Dialogs, app: App, name: &str) {
    style::warning_text(
        ui,
        &format!(
            "Google Play has {name}, and wants you to send it for review yourself. On this page \
             choose the button that sends the changes for review."
        ),
    );
    let address = wizard.own_page(PUBLISHING, Some(app));
    page(ui, dialogs, "Open Publishing overview", &address);
}

fn symbols(ui: &mut Ui, released: &Released) {
    if let Some(why) = &released.no_symbols {
        style::muted(
            ui,
            &format!(
                "The release is there, but Google did not take the symbols that a crash is read \
                 with: {why}"
            ),
        );
    }
}

/// Leads to the build, which takes a number that is free.
fn to_build(ui: &mut Ui, wizard: &mut Wizard) {
    style::muted(
        ui,
        "The next build takes a number that is free, by itself. Build the game, and upload that.",
    );
    let able = wizard.can_reach(Step::Build);
    if style::secondary_button(ui, "Go to Build", able).clicked() {
        wizard.go(Step::Build);
    }
}

/// Updates for every player, of a game that is public already: what the testers have.
fn public_update(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::text(
        ui,
        "When your testers are content with a version, give it to your players here. They get \
         what your testers have, and nothing is uploaded again.",
    );
    let idle = wizard.setting_up().is_none();
    let asked = wizard
        .apps()
        .iter()
        .any(|(app, _)| wizard.who_has(*app).is_some());
    let text = "See who has which version";
    let button = match asked {
        true => style::secondary_button(ui, text, idle),
        false => style::primary_button(ui, text, idle),
    };
    if button.clicked() {
        // A refusal is shown by the notice it sets.
        let _ = wizard.ask_who_has();
    }
    if !asked
        && wizard
            .apps()
            .iter()
            .all(|(app, _)| wizard.updated(*app).is_none())
    {
        return;
    }
    for_each_app(ui, wizard, |ui, wizard, app| {
        if let Some(Ok(standing)) = wizard.who_has(app).cloned() {
            app_update(ui, wizard, app, &standing);
        }
        match wizard.updated(app).cloned() {
            Some(Ok(released)) => {
                let name = &released.name;
                match released.left {
                    Left::SendForReview => send_for_review(ui, wizard, dialogs, app, name),
                    _ => drop(style::done_text(
                        ui,
                        &format!(
                            "Google has {name} for your players. It looks at it first, which takes \
                             some hours and at times some days, and then phones update by \
                             themselves."
                        ),
                    )),
                }
            }
            Some(Err(refused)) if refused.kind == Kind::InReview => {
                style::warning_text(ui, &refused.fault.why);
            }
            Some(Err(refused)) if refused.kind == Kind::Stopped => {
                style::muted(ui, &refused.fault.why);
            }
            _ => {}
        }
    });
}

/// Who has which version of one app, and giving the players the newer one.
fn app_update(ui: &mut Ui, wizard: &mut Wizard, app: App, standing: &Standing) {
    let have = |out: &Option<Out>| match out {
        Some(Out {
            name,
            part: Some(part),
            ..
        }) => format!("{name}, for {part} in 100 of them"),
        Some(out) => out.name.clone(),
        None => "nothing".to_owned(),
    };
    style::text(
        ui,
        &format!("Your testers have {}.", have(&standing.testers)),
    );
    if !standing.is_public {
        style::warning_text(
            ui,
            "Google has not let this game out to everybody yet. The first time is in Play Console, \
             as the stage above says. After that its updates are sent from here.",
        );
        return;
    }
    style::text(
        ui,
        &format!("Your players have {}.", have(&standing.public)),
    );
    let begun = standing.public.as_ref().filter(|out| out.part.is_some());
    let (out, begun) = match (standing.update(), begun) {
        (Some(out), _) => (out.clone(), false),
        (None, Some(out))
            if standing.testers.as_ref().map(|has| has.number) == Some(out.number) =>
        {
            (out.clone(), true)
        }
        _ => {
            style::muted(
                ui,
                "There is nothing newer to give them. Build the game and upload it to your testers \
                 first.",
            );
            return;
        }
    };
    let memory = ui.scope_id().with(("who gets it", out.number, begun));
    let chosen = ui.data(|data| data.get_temp::<(bool, bool)>(memory));
    let (mut everyone, mut may) = chosen.unwrap_or((true, false));
    if !begun {
        whats_new(ui, wizard);
        let was = everyone;
        let help = "With a part first, a fault in the game meets few players. Come back after a \
                    day or two and give it to everyone.";
        style::setting(ui, "Who gets it", NAMES, help, |ui, _| {
            ui.radio_value(&mut everyone, true, "Every player");
            ui.radio_value(&mut everyone, false, "1 in 10 players at first");
        });
        // What was confirmed is of the other choice.
        may &= was == everyone;
    }
    let (game, name) = (wizard.project().name.clone(), &out.name);
    let what = match everyone {
        true => format!("Yes: every player of {game} gets {name}"),
        false => format!("Yes: 1 in 10 players of {game} get {name}, and everyone later"),
    };
    ui.checkbox(&mut may, what);
    style::muted(
        ui,
        "An update cannot be taken back. A newer one can be sent after it.",
    );
    let able = may && wizard.setting_up().is_none();
    let to = match everyone {
        true => To::Public,
        false => To::Some(FIRST_PART),
    };
    let in_review = matches!(
        wizard.updated(app),
        Some(Err(refused)) if refused.kind == Kind::InReview
    );
    let text = match in_review {
        true => "Send it now",
        false => "Update the public game",
    };
    if style::primary_button(ui, text, able).clicked() {
        // A refusal is shown by the notice it sets.
        let _ = wizard.update_public(app, to, in_review);
        may = false;
    }
    ui.data_mut(|data| data.insert_temp(memory, (everyone, may)));
}

/// What Google asks for before everybody may have the game.
fn go_public(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    for_each_app(ui, wizard, |ui, wizard, app| {
        let mut steps = Steps::default();
        let mut open = |ui: &mut Ui, wizard: &Wizard, name: &str, address: &str| {
            page(ui, dialogs, name, &wizard.own_page(address, Some(app)));
        };
        steps.say(
            ui,
            "Answer what Google asks on `App content`. The answers that follow from what your game \
             does are below: open a group here, and answer the same there.",
        );
        open(ui, wizard, "Open App content", CONTENT);
        answers(ui, wizard, app);
        tick(
            ui,
            wizard,
            &Tick::Questions(app),
            "Every question is answered",
        );
        steps.say(
            ui,
            "Only for a personal developer account made after 13 November 2023: Google first wants \
             12 testers to have the game for 14 days in a row. Set that up on `Closed testing`. \
             After the 14 days click `Apply for production` on the `Dashboard`, and wait for \
             Google's answer. With any other account, just tick the box.",
        );
        open(ui, wizard, "Open Closed testing", CLOSED_TEST);
        open(ui, wizard, "Open the Dashboard", DASHBOARD);
        tick(
            ui,
            wizard,
            &Tick::ClosedTest(app),
            "Done, or my account does not need it",
        );
        steps.say(
            ui,
            "Choose where players can get the game. On `Production` open the tab \
             `Countries / regions`, click `Add countries / regions`, tick the ones you want, and \
             save.",
        );
        open(ui, wizard, "Open Production", PRODUCTION);
        steps.say(
            ui,
            "Give everybody the build your testers have. On `Internal testing` click \
             `Promote release` next to it, and choose `Production`. There is nothing to upload \
             again.",
        );
        open(ui, wizard, "Open Internal testing", TESTING);
        steps.say(ui, LAST_BUTTON);
        steps.say(
            ui,
            "If `Publishing overview` lists changes that are not sent yet, click the button there \
             that sends them for review.",
        );
        open(ui, wizard, "Open Publishing overview", PUBLISHING);
        tick(
            ui,
            wizard,
            &Tick::Public(app),
            "I sent the game to Google for everybody",
        );
        style::muted(
            ui,
            "Google checks the game first, which can take some days. Then everybody can install \
             it. Later updates are sent from PlaceWright, with the key that uploads your game.",
        );
    });
}

/// What to answer to Google's questions about an app, a group at a time.
fn answers(ui: &mut Ui, wizard: &mut Wizard, app: App) {
    match wizard.project().store_page.privacy_policy.clone() {
        Some(address) => style::copy_line(ui, "Privacy policy", NAMES, address.trim()),
        None => drop(style::warning_text(
            ui,
            "Google asks for the address of your privacy policy first. The stage above makes it.",
        )),
    }
    for (group, answers) in wizard.google_answers(app) {
        style::fold(ui, group, |ui| {
            for one in answers {
                ui.horizontal_wrapped(|ui| {
                    let end = if one.question.ends_with('?') { "" } else { ":" };
                    ui.label(format!("{}{end}", one.question));
                    ui.strong(one.answer);
                });
                if !one.why.is_empty() {
                    style::muted(ui, one.why);
                }
            }
        });
    }
    style::muted(
        ui,
        "They are for what PlaceWright puts in a game. You know your game better: if it shows \
         advertising, blood or gambling, or your scripts send something of players elsewhere, \
         answer that as it is.",
    );
}

/// What Google Login needs of every game: its name, who may log in, and two clients.
fn google_clients(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let mut steps = Steps::default();
    steps.say(
        ui,
        "Make a project, with any name. Google Cloud is where Google keeps what programs need of \
         it. If you have a project for this game already, choose that at the top of the page.",
    );
    page(ui, dialogs, "Open Google Cloud", NEW_PROJECT);
    let mut open = |ui: &mut Ui, wizard: &Wizard, name: &str, address: &str| {
        page(ui, dialogs, name, &wizard.own_page(address, None));
    };
    steps.say(
        ui,
        "Click `Get started` if it is there. Give the game's name and your email, and choose \
         `External`, which means everybody. Players see this name as they log in.",
    );
    open(ui, wizard, "Open Branding", BRANDING);
    steps.say(
        ui,
        "Click `Publish app`. The page then says `In production`. While it says `Testing`, only \
         people you name there can log in.",
    );
    open(ui, wizard, "Open Audience", AUDIENCE);
    tick(ui, wizard, &Tick::Branding, "It says In production");
    steps.say(
        ui,
        "Click `Create client`, the type `Desktop app`, and `Create`. Copy the client id and the \
         client secret it shows into these boxes now: the secret is not shown again.",
    );
    open(ui, wizard, "Open Clients", CLIENTS);
    google_field(ui, wizard, NAMES, GoogleField::Client);
    google_field(ui, wizard, NAMES, GoogleField::Secret);
    let browser = wizard.project().outputs.browser;
    let online = wizard.project().outputs.server && wizard.project().coordinator.is_some();
    steps.say(
        ui,
        match browser {
            true => {
                "Click `Create client` again, with the type `Web application`. Copy each of these \
                 into a box under `Authorised redirect URIs`:"
            }
            false if online => {
                "Click `Create client` again, with the type `Web application`. Google wants this \
                 one for Android. Copy this into the box under `Authorised redirect URIs`:"
            }
            false => {
                "Click `Create client` again, with the type `Web application`, and leave its \
                 boxes for addresses empty. Google wants this one for Android."
            }
        },
    );
    let server = wizard.project().coordinator.clone().unwrap_or_default();
    let server = server.trim_end_matches('/');
    if browser {
        style::copy_line(ui, "Address", NAMES, &format!("{server}/"));
    }
    if online {
        let page = format!("{server}/delete-account");
        style::copy_line(ui, "Delete account", NAMES, &page);
        style::muted(
            ui,
            "The address that ends in delete-account is the page where a player deletes their \
             account. Without it here, nobody can log in there with Google.",
        );
    }
    steps.say(
        ui,
        "Click `Create`, and copy its client id into this box. Its secret is not needed.",
    );
    google_field(ui, wizard, NAMES, GoogleField::Web);
    if let Some(why) = wizard.google_ids_mixed_up() {
        style::warning_text(ui, why);
    }
}

/// The ids that Google Login is told.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GoogleField {
    Client,
    Secret,
    Web,
}

/// The fields of Google Login's ids in the Game step, for a game that is not made for Android.
pub(super) fn google_fields(ui: &mut Ui, wizard: &mut Wizard, names: f32) {
    google_field(ui, wizard, names, GoogleField::Client);
    google_field(ui, wizard, names, GoogleField::Secret);
    if wizard.project().outputs.browser {
        google_field(ui, wizard, names, GoogleField::Web);
    }
    if let Some(why) = wizard.google_ids_mixed_up() {
        style::warning_text(ui, why);
    }
}

fn google_field(ui: &mut Ui, wizard: &mut Wizard, names: f32, which: GoogleField) {
    let mut logins = wizard.project().logins.clone();
    let (value, name, help) = match which {
        GoogleField::Client => (
            &mut logins.google_client,
            "Google client id",
            "In Google Cloud, under Google Auth Platform, make a client of the type Desktop app \
             and copy its client id here. It ends in .apps.googleusercontent.com.",
        ),
        GoogleField::Secret => (
            &mut logins.google_secret,
            "Google client secret",
            "The client secret Google shows with that id. Google asks a desktop app for it and \
             does not count on it being secret. The hosted game keeps it on the server; the \
             single-player game has it in its files.",
        ),
        GoogleField::Web => (
            &mut logins.google_web_client,
            "Google web client id",
            "For the game in a browser and on Android: a second client, of the type Web \
             application. Give it the address of the game's page, and the same with \
             delete-account after it, as authorised redirect URIs. Without it neither has a \
             Google button.",
        ),
    };
    style::setting(ui, name, names, help, |ui, label| {
        let mut text = value.clone().unwrap_or_default();
        let field = egui::TextEdit::singleline(&mut text)
            .password(which == GoogleField::Secret)
            .desired_width(f32::INFINITY);
        let edit = ui.add(field).labelled_by(label.id).on_hover_text(help);
        if edit.changed() {
            let text = text.trim();
            *value = (!text.is_empty()).then(|| text.to_owned());
        }
    });
    wizard.set_logins(logins);
}

/// How wide the names of what is copied into one of Google's forms are.
const FORM_NAMES: f32 = 110.0;

/// A client of the type Android for each app and each key that signs it.
fn android_clients(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let clients = wizard.android_clients();
    if clients.is_empty() {
        style::text(
            ui,
            "Google lets players log in only in apps that it knows. Build the game once, in the \
             last step, and come back: what to tell Google is then here to copy.",
        );
        return;
    }
    let mut steps = Steps::default();
    steps.say(
        ui,
        "Click `Create client` and the type `Android`, once for each client below. Copy its two \
         lines into the boxes of the same names, and click `Create`. There is nothing to copy \
         back.",
    );
    page(ui, dialogs, "Open Clients", &wizard.own_page(CLIENTS, None));
    for (at, one) in clients.iter().enumerate() {
        client(ui, wizard, at + 1, one);
    }
    style::muted(
        ui,
        "It can take some hours until Google goes by a new client.",
    );
    if !wizard.publishes_on_play() {
        return;
    }
    ui.separator();
    for_each_app(ui, wizard, |ui, wizard, app| {
        let mut steps = steps.clone();
        steps.say(
            ui,
            "Once the game is at Google Play, look for `App signing key` on this page, and under \
             it `Classical key`. Google Play signs the game anew with this key, so it needs a \
             client too. `Upload key` is your own, and is not it.",
        );
        let address = wizard.own_page(APP_SIGNING, Some(app));
        page(ui, dialogs, "Open Play app signing", &address);
        steps.say(
            ui,
            "Copy its SHA-1, the shorter of the two lines, into this box and click `Add`. Another \
             client to make is then in the list above.",
        );
        play_print(ui, wizard, app);
        style::muted(
            ui,
            "Is there a `Post-quantum cryptography key`, or a second classical one? Google says to \
             register each: add its SHA-1 too.",
        );
    });
}

/// One client to make, with what Google's form asks for.
fn client(ui: &mut Ui, wizard: &mut Wizard, number: usize, one: &AndroidClient) {
    ui.push_id((one.app, &one.sha1), |ui| {
        ui.separator();
        let key = match one.of_play {
            true => "as Google Play signs it",
            false => "as you sign it",
        };
        ui.horizontal(|ui| {
            ui.strong(format!("Client {number}: {}, {key}", one.app.title()));
            if one.of_play && style::ghost_button(ui, "Take it out").clicked() {
                wizard.remove_play_print(one.app, &one.sha1);
            }
        });
        style::copy_line(ui, "Package name", FORM_NAMES, &one.id);
        style::copy_line(ui, "SHA-1", FORM_NAMES, &one.sha1);
        let made = Tick::Client(one.app, one.sha1.clone());
        tick(ui, wizard, &made, &format!("Client {number} is made"));
    });
}

/// The field for a SHA-1 of a key of Google Play's.
fn play_print(ui: &mut Ui, wizard: &mut Wizard, app: App) {
    let help = "20 pairs of letters and digits. The longer line is the SHA-256, which Google \
                Login does not take.";
    let memory = ui.scope_id().with("print");
    style::setting(ui, "Google Play's SHA-1", NAMES, help, |ui, label| {
        let typed = ui.data(|data| data.get_temp::<String>(memory));
        let mut typed = typed.unwrap_or_default();
        let field = egui::TextEdit::singleline(&mut typed)
            .hint_text("AB:CD:...")
            .desired_width(FIELD);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
        let add = style::secondary_button(ui, "Add", !typed.trim().is_empty());
        // A refusal is shown by the notice it sets.
        if add.clicked() && wizard.add_play_print(app, &typed).is_ok() {
            typed.clear();
        }
        ui.data_mut(|data| data.insert_temp(memory, typed));
    });
}

/// How Google pays the developer, and who may buy for nothing.
fn payout(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let mut steps = Steps::default();
    steps.say(
        ui,
        "At the left click `Manage account`, and not `Settings`. Then open `Play apps settings`, \
         and `Monetization settings`. If the menu is only a row of pictures, make it wider first.",
    );
    let console = wizard.own_page(CONSOLE, None);
    page(ui, dialogs, "Open Play Console", &console);
    steps.say(
        ui,
        "Look for `Payments profile`, and make one or link yours. It is how Google pays you what \
         players spend.",
    );
    style::warning_text(
        ui,
        "Once linked it can never be changed. And if your account is a person's, Google shows \
         players your full address.",
    );
    let profile = "The payments profile is there";
    tick(ui, wizard, &Tick::Payments, profile);
    steps.say(
        ui,
        "On the same page look for `License testing`. Add the address of the Google account on \
         your phone, and those of your testers, and save. They can then buy without paying.",
    );
    let testers = "My testers are under License testing";
    tick(ui, wizard, &Tick::LicenceTesters, testers);
}

/// Where the key is and what it is known by, or what is wrong with it.
fn key(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let folder = wizard.signing_key_folder();
    style::setting(ui, "Signing key", NAMES, KEY_HELP, |ui, _| {
        let Some(folder) = &folder else {
            style::muted(ui, "Made by the first build, beside the project file.");
            return;
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let choose = style::secondary_button(ui, "Key is elsewhere...", true);
            let help = "Says where the key is now, if you moved its folder. Nothing is copied, \
                        and a key that is another is refused.";
            if choose.on_hover_text(help).clicked() {
                if let Some(folder) = dialogs.pick_key_folder() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.set_signing_key_folder(&folder);
                }
            }
            let is_there = folder.is_dir();
            if style::secondary_button(ui, "Open key folder", is_there).clicked() {
                dialogs.open_folder(folder);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                style::path_line(ui, folder);
            });
        });
    });
    if folder.is_none() {
        return;
    }
    match wizard.signing_key().clone() {
        Ok(None) => {
            style::muted(
                ui,
                "Not made yet: the first build for Android makes it there. Back the folder up \
                 then.",
            );
            return;
        }
        Ok(Some(prints)) => {
            style::warning_text(
                ui,
                "Back this folder up. If the key is lost or changed, players who have the game \
                 can never be given an update.",
            );
            let kept = "I keep a copy of this folder in another place";
            tick(ui, wizard, &Tick::Backup, kept);
            style::fold(ui, "Fingerprints, for Google", |ui| {
                fingerprints(ui, &prints)
            });
        }
        Err(why) => {
            style::error_text(ui, &capitalise(&why));
        }
    }
    style::fold(ui, "Sign with another key", |ui| {
        another(ui, wizard, dialogs);
    });
}

fn fingerprints(ui: &mut Ui, prints: &Fingerprints) {
    for (name, print) in [("SHA-1", &prints.sha1), ("SHA-256", &prints.sha256)] {
        ui.horizontal(|ui| {
            ui.label(name);
            if style::ghost_button(ui, &format!("Copy {name}")).clicked() {
                ui.copy_text(print.clone());
            }
        });
        style::text(ui, &format!("`{print}`"));
    }
}

/// Giving the key up for another, once the developer has said that they know what it costs.
fn another(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::warning_text(ui, LET_GO);
    let memory = ui.scope_id().with("key may go");
    let mut may = ui.data(|data| data.get_temp(memory).unwrap_or(false));
    ui.checkbox(
        &mut may,
        "I know that players who have the game get no more updates",
    );
    let mut is_done = false;
    ui.horizontal(|ui| {
        if style::secondary_button(ui, "Make a new key", may).clicked() {
            wizard.start_new_signing_key();
            is_done = true;
        }
        if style::secondary_button(ui, "Choose another key...", may).clicked() {
            if let Some(folder) = dialogs.pick_key_folder() {
                is_done = wizard.use_another_signing_key(&folder).is_ok();
            }
        }
    });
    ui.data_mut(|data| data.insert_temp(memory, may && !is_done));
}
