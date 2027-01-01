//! The two stages that make a game's page in Google Play: its privacy policy, and its texts
//! and pictures. Each is written or drawn for the developer, who reads and changes it.

use std::path::Path;
use std::time::SystemTime;

use eframe::egui::{self, Ui};
use placewright_packager::store_page::pictures::{Kind as Picture, GOOD, MOST};
use placewright_packager::store_page::policy;
use placewright_payments::google_play::upload::page::{
    How, Sent, MOST_FULL, MOST_SHORT, MOST_TITLE,
};
use placewright_payments::google_play::upload::{Kind, Left, Refused};

use super::android::{for_each_app, tick, LISTING, PUBLISHING};
use super::setup::{page, Steps, FIELD, NAMES};
use super::{save_project, Dialogs};
use crate::state::{App, Looked, Stage, Tick, Wizard};
use crate::style;

/// A web host that takes a folder dropped on its page, and gives it an address.
const WEB_HOST: &str = "https://app.netlify.com/drop";

/// How large the pictures are shown, and how many pixels are kept of one for that.
const ICON: [f32; 2] = [104.0, 104.0];
const BANNER: [f32; 2] = [213.0, 104.0];
const SHOT: [f32; 2] = [184.0, 104.0];
const KEPT: usize = 400;

/// How many lines are listed that save under a key that cannot be told.
const MOST_UNTOLD: usize = 8;

/// The policy: written from what the game does, read by the developer, and put where everybody
/// can read it.
pub(super) fn policy(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let looked = wizard.store_page();
    style::text(
        ui,
        "Google wants a page on the web that says what your game does with what it knows of its \
         players. PlaceWright writes it for you, from what your game really does.",
    );
    let mut steps = Steps::default();
    steps.say(ui, "Say who you are. Your players read both of these.");
    let help = "You or your studio, as players are to know you. It stands in the privacy policy.";
    text_field(ui, wizard, "Your name", help, "My Studio", |page| {
        &mut page.developer
    });
    let help = "Where players write to you. It stands in the privacy policy and on the page in \
                Google Play, so take one that everybody may see.";
    text_field(
        ui,
        wizard,
        "Email for players",
        help,
        "me@example.com",
        |page| &mut page.contact,
    );
    if looked.uses.asks {
        sends(ui, wizard, &looked);
    }
    steps.say(ui, "Have it written, and read it.");
    written(ui, wizard, dialogs, &looked);
    style::warning_text(
        ui,
        "It is a template to begin from, and not legal advice. You answer for what it says: if \
         something in it is not so, change it with any text editor.",
    );
    if looked.policy != policy::Stands::None {
        let read = "I have read it, and what it says is so";
        tick(ui, wizard, &Tick::PolicyRead, read);
    }
    steps.say(
        ui,
        "Put it where everybody can read it, and give its address here.",
    );
    hosted(ui, wizard, dialogs, looked.policy != policy::Stands::None);
    address(ui, wizard);
    match wizard.project().options.hide_core_menu {
        false => drop(style::muted(
            ui,
            "Google wants it in the game too. Your game's menu has a row that opens it, from the \
             next build after its address is given.",
        )),
        true => drop(style::warning_text(
            ui,
            "Google wants it in the game too, and your game has no menu to open it from: show the \
             address somewhere in your own.",
        )),
    }
    deletion(ui, wizard, &looked);
}

/// How players have their accounts deleted, which Google wants in the game and on a page, and
/// what of it only the developer can see to.
fn deletion(ui: &mut Ui, wizard: &mut Wizard, looked: &Looked) {
    if !looked.uses.can_delete() {
        return;
    }
    ui.separator();
    let page = looked.uses.deletion_page();
    let page = page.filter(|_| looked.uses.has_accounts());
    let ways = match (looked.uses.menu, page.is_some()) {
        (true, true) => "in the game's menu, and on a page of your server",
        (true, false) => "in the game's menu",
        (false, _) => "on a page of your server",
    };
    if looked.uses.menu || page.is_some() {
        style::text(
            ui,
            &format!(
                "Players can delete their account themselves, as the policy says: {ways}. There is \
                 nothing for you to do for it."
            ),
        );
    }
    if let Some(page) = &page {
        style::copy_line(ui, "Delete account", NAMES, page);
    }
    if !looked.uses.menu {
        style::warning_text(
            ui,
            "Google wants a way in the game to delete the account, and your game has no menu to \
             choose it from. Show the engine's menu, or say in your own where players delete it.",
        );
    }
    if looked.uses.online {
        style::muted(
            ui,
            "If a player writes to you because they cannot log in, open the admin panel of your \
             server, find them under `Players` and click `Delete account`.",
        );
    }
    if looked.uses.logins.google && wizard.project().logins.google_web_client.is_some() {
        style::muted(
            ui,
            "For Google Login on that page, its address also has to be among the \
             `Authorised redirect URIs` of your client of the type `Web application`, in Google \
             Cloud.",
        );
    }
    let (keys, untold) = (&looked.uses.player_keys, &looked.uses.untold_keys);
    if !keys.is_empty() {
        style::fold(ui, "What your scripts saved that is erased with it", |ui| {
            for keys in keys {
                style::muted(ui, &placewright_packager::player_keys::in_words(keys));
            }
        });
    }
    if !untold.is_empty() {
        style::warning_text(
            ui,
            "These lines of your scripts save something under a name that is only known as the \
             game runs. If it is about one player, it is not erased with their account until you \
             say so in the project file: see Saved data about players in the documentation.",
        );
        for at in untold.iter().take(MOST_UNTOLD) {
            style::muted(ui, at);
        }
        if let more @ 1.. = untold.len().saturating_sub(MOST_UNTOLD) {
            style::muted(
                ui,
                &format!("and {more} more, which the command `check` lists"),
            );
        }
    }
}

/// What the game's own scripts send elsewhere, which nobody but the developer knows.
fn sends(ui: &mut Ui, wizard: &mut Wizard, looked: &Looked) {
    let hosts: Vec<_> = looked
        .uses
        .hosts
        .iter()
        .map(|host| format!("`{host}`"))
        .collect();
    let to = match hosts.is_empty() {
        true => "other services".to_owned(),
        false => hosts.join(", "),
    };
    style::text(
        ui,
        &format!(
            "Your scripts send requests to {to}. Say in a sentence or two what goes there about a \
             player, and what for."
        ),
    );
    let help =
        "For example: The name and the score of a player go to example.com, which shows the \
                best players. If nothing about players goes there, say that.";
    let mut page = wizard.project().store_page.clone();
    let mut text = page.sends.unwrap_or_default();
    style::setting(ui, "What is sent", NAMES, help, |ui, label| {
        let field = egui::TextEdit::multiline(&mut text)
            .desired_rows(2)
            .desired_width(FIELD);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
    });
    page.sends = Some(text);
    wizard.set_store_page(page);
}

/// The button that writes the policy, and the one that opens it.
fn written(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, looked: &Looked) {
    let page = &wizard.project().store_page;
    let knows = page.developer.is_some() && page.contact.is_some();
    let stands = looked.policy;
    match stands {
        policy::Stands::None => {}
        policy::Stands::Current => drop(style::done_text(
            ui,
            "It is written, and fits what your game does.",
        )),
        policy::Stands::Old => drop(style::warning_text(
            ui,
            "Your game or what you gave has changed since it was written. Write it anew, and put \
             the new one at its address.",
        )),
        policy::Stands::Own => drop(style::muted(
            ui,
            "You changed it yourself, so PlaceWright leaves it as it is. If your game does \
             something else with what it knows of players by now, change it too.",
        )),
    }
    let mut writes = false;
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        match stands {
            policy::Stands::None => {
                writes = style::primary_button(ui, "Write my privacy policy", knows).clicked();
            }
            policy::Stands::Old => {
                writes = style::primary_button(ui, "Write it anew", knows).clicked();
            }
            policy::Stands::Own | policy::Stands::Current => {}
        }
        if let Some(file) = wizard.policy_file() {
            if style::secondary_button(ui, "Read it", true).clicked() {
                dialogs.open_page(&file_address(&file));
            }
            if style::secondary_button(ui, "Open its folder", true).clicked() {
                dialogs.open_folder(file.parent().unwrap_or(&file));
            }
        }
        if !knows && stands == policy::Stands::None {
            style::muted(ui, "Give your name and your email first.");
        }
    });
    if stands == policy::Stands::Own {
        style::fold(ui, "Write it anew instead", |ui| {
            style::warning_text(ui, "What you changed in it is lost.");
            writes |= style::secondary_button(ui, "Write over mine", knows).clicked();
        });
    }
    if writes && is_saved(wizard, dialogs) {
        // A refusal is shown by the notice it sets.
        if let Ok(path) = wizard.write_policy() {
            dialogs.open_page(&file_address(&path));
        }
    }
}

/// Whether the project has a file to keep others beside, asking where if it has none.
fn is_saved(wizard: &mut Wizard, dialogs: &mut dyn Dialogs) -> bool {
    if wizard.saved_path().is_none() {
        save_project(wizard, dialogs);
    }
    wizard.saved_path().is_some()
}

/// A file's address as a browser takes it.
fn file_address(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let text = path.to_string_lossy().replace('\\', "/");
    let mut address = String::from(match text.starts_with('/') {
        true => "file://",
        false => "file:///",
    });
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'.' | b'-' | b'_' | b'~' => {
                address.push(char::from(byte));
            }
            other => address += &format!("%{other:02X}"),
        }
    }
    address
}

/// How the policy gets an address on the web.
fn hosted(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, is_written: bool) {
    if let Some(address) = wizard.policy_on_server() {
        style::text(
            ui,
            "Your own server shows it, once you build the game and start the server with the new \
             files. This works if players' browsers trust your server's certificate:",
        );
        style::copy_line(ui, "On your server", NAMES, &address);
        let given = wizard.project().store_page.privacy_policy.as_ref() == Some(&address);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            if style::secondary_button(ui, "Use this address", !given).clicked() {
                let mut page = wizard.project().store_page.clone();
                page.privacy_policy = Some(address);
                wizard.set_store_page(page);
            }
        });
        style::fold(ui, "Put it on a free web host instead", |ui| {
            web_host(ui, wizard, dialogs, is_written);
        });
        return;
    }
    style::muted(
        ui,
        "If you have a website, put the file there. If not, a web host does it for nothing:",
    );
    web_host(ui, wizard, dialogs, is_written);
}

fn web_host(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, is_written: bool) {
    let folder = wizard.store_folder().unwrap_or_default();
    style::text(
        ui,
        "Open Netlify Drop, which is one such host, and drag the folder called `privacy-policy` \
         onto its page. Make the free account it asks for, so that your page stays. Then copy the \
         address that it gives the page.",
    );
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let open = style::secondary_button(ui, "Open Netlify Drop", true);
        if open.on_hover_text(WEB_HOST).clicked() {
            dialogs.open_page(WEB_HOST);
        }
        if style::secondary_button(ui, "Show the folder to drag", is_written).clicked() {
            dialogs.open_folder(&folder);
        }
    });
}

/// The address of the policy, and whether it opens.
fn address(ui: &mut Ui, wizard: &mut Wizard) {
    let help = "Google opens this page, and so do players. It begins with https://.";
    let hint = "https://example.com/privacy-policy";
    text_field(ui, wizard, "Address of the policy", help, hint, |page| {
        &mut page.privacy_policy
    });
    let given = wizard.project().store_page.privacy_policy.is_some();
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let able = given && wizard.setting_up().is_none();
        if style::secondary_button(ui, "See whether it opens", able).clicked() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.check_policy_address();
        }
    });
    match wizard.policy_found() {
        Some(Ok(())) => drop(style::done_text(
            ui,
            "It opens. Google asks for this address in the stage Go public.",
        )),
        Some(Err(why)) => drop(style::warning_text(ui, why)),
        None => {}
    }
}

/// One line of text that is kept in the project file.
fn text_field(
    ui: &mut Ui,
    wizard: &mut Wizard,
    name: &str,
    help: &str,
    hint: &str,
    of: impl Fn(&mut placewright_packager::project::StorePage) -> &mut Option<String>,
) {
    let mut page = wizard.project().store_page.clone();
    let mut text = of(&mut page).clone().unwrap_or_default();
    style::setting(ui, name, NAMES, help, |ui, label| {
        let field = egui::TextEdit::singleline(&mut text)
            .hint_text(hint)
            .desired_width(FIELD);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
    });
    *of(&mut page) = Some(text);
    wizard.set_store_page(page);
}

/// How long a text is, of the most that Google takes.
fn count(ui: &mut Ui, text: &str, most: usize) {
    let count = text.trim().chars().count();
    let words = format!("{count} of {most}");
    match count > most {
        true => style::error_text(ui, &words),
        false => style::muted(ui, &words),
    };
}

/// The page that players see before they install the game.
pub(super) fn listing(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::text(
        ui,
        "This is what players see in Google Play before they install your game. Make it here, and \
         it is sent there for you.",
    );
    let looked = wizard.store_page();
    let mut steps = Steps::default();
    steps.say(ui, "Say what your game is.");
    texts(ui, wizard);
    steps.say(
        ui,
        "Have the pictures made, and replace any of them with your own.",
    );
    pictures(ui, wizard, dialogs, &looked);
    steps.say(ui, "Send it to Google Play.");
    if !looked.wrongs.is_empty() {
        style::muted(ui, &format!("Still missing: {}", looked.wrongs.join(" ")));
    }
    if !wizard.can_upload() {
        style::muted(
            ui,
            "With the key that uploads your game, PlaceWright sends the page for you. Without it:",
        );
        for_each_app(ui, wizard, |ui, wizard, app| {
            by_hand(ui, wizard, dialogs, app);
        });
        return;
    }
    let cannot = wizard.cannot_send_page();
    ui.horizontal(|ui| {
        let able = cannot.is_none() && wizard.setting_up().is_none();
        let apps = wizard.apps();
        let is_sent = apps
            .iter()
            .all(|(app, _)| wizard.page_sent(*app).is_some_and(Result::is_ok));
        let text = "Send the page to Google Play";
        let button = match is_sent {
            true => style::secondary_button(ui, text, able),
            false => style::primary_button(ui, text, able),
        };
        let help = "Sends these texts and pictures, and nothing else. What is in Google Play \
                    already from somewhere else is not replaced unless you say so.";
        if style::hover(button, help).clicked() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.send_page();
        }
        if let Some(why) = &cannot {
            style::muted(ui, why);
        }
    });
    for_each_app(ui, wizard, |ui, wizard, app| {
        if let Some(came) = wizard.page_sent(app).cloned() {
            came_of(ui, wizard, dialogs, app, &came);
        }
        style::fold(ui, "Fill it in by hand", |ui| {
            by_hand(ui, wizard, dialogs, app);
        });
    });
}

/// An app's name in Google Play, which cannot be made longer than that takes, and where it
/// `is_copied` a button for that.
pub(super) fn title(ui: &mut Ui, wizard: &mut Wizard, app: App, name: &str, is_copied: bool) {
    let mut title = wizard.app_name(app);
    let help = "The app's name in Google Play and under its icon, which may differ from the \
                game's. Each app needs its own. Google takes 30 characters.";
    style::setting(ui, name, NAMES, help, |ui, label| {
        if is_copied {
            style::copy_button(ui, name, title.trim());
        }
        let field = egui::TextEdit::singleline(&mut title)
            .char_limit(MOST_TITLE)
            .desired_width(FIELD);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
        count(ui, &title, MOST_TITLE);
    });
    wizard.set_app_name(app, title);
}

fn texts(ui: &mut Ui, wizard: &mut Wizard) {
    let apps = wizard.apps();
    for (app, _) in &apps {
        let name = match (apps.len(), app) {
            (1, _) => "Name",
            (_, App::Alone) => "Single-player name",
            (_, App::Client) => "Client name",
        };
        title(ui, wizard, *app, name, false);
    }
    let mut page = wizard.project().store_page.clone();
    let mut short = page.short.unwrap_or_default();
    let help = "One sentence that makes a player want to look further: what do they do in the \
                game? It is the first thing they read.";
    style::setting(ui, "In one sentence", NAMES, help, |ui, label| {
        let field = egui::TextEdit::singleline(&mut short)
            .hint_text("Race your friends through the city")
            .desired_width(FIELD);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
        count(ui, &short, MOST_SHORT);
    });
    page.short = Some(short);
    let mut full = page.description.unwrap_or_default();
    let help =
        "What is there to do, to find and to win? Short paragraphs read best. Say only what \
                is so: Google refuses claims such as \"the best game\", and the names of other \
                games.";
    style::setting(ui, "Description", NAMES, help, |ui, label| {
        let field = egui::TextEdit::multiline(&mut full)
            .hint_text("What players do in your game, and what makes it fun")
            .desired_rows(5)
            .desired_width(FIELD);
        ui.add(field).labelled_by(label.id).on_hover_text(help);
        count(ui, &full, MOST_FULL);
    });
    page.description = Some(full);
    wizard.set_store_page(page);
    let help =
        "Where players write to you. It is the same as in the privacy policy, and everybody \
                sees it.";
    text_field(
        ui,
        wizard,
        "Email for players",
        help,
        "me@example.com",
        |page| &mut page.contact,
    );
    let help = "Your game's site, if it has one.";
    text_field(ui, wizard, "Website", help, "Optional", |page| {
        &mut page.website
    });
}

fn pictures(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, looked: &Looked) {
    let idle = wizard.setting_up().is_none();
    let all = looked.icon.is_some() && looked.banner.is_some() && !looked.screenshots.is_empty();
    if !all {
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let make = style::primary_button(ui, "Make the pictures for me", idle);
            let help = "Plays your game for a quarter of a minute, where you do not see it, and \
                        takes screenshots. The icon is your game's own, and the banner is its name \
                        over a view of it. What is there already stays.";
            if style::hover(make, help).clicked() && is_saved(wizard, dialogs) {
                // A refusal is shown by the notice it sets.
                let _ = wizard.make_pictures();
            }
        });
        style::muted(
            ui,
            "It plays your game for a quarter of a minute and takes screenshots. That needs about a \
             minute, and nothing opens meanwhile.",
        );
    }
    for why in wizard.pictures_not_made() {
        style::warning_text(ui, &format!("Not made: {why}"));
    }
    ui.horizontal_top(|ui| {
        for (kind, name, path, size) in [
            (Picture::Icon, "Icon", &looked.icon, ICON),
            (Picture::Banner, "Banner", &looked.banner, BANNER),
        ] {
            ui.vertical(|ui| {
                ui.set_width(size[0].max(150.0));
                ui.strong(name);
                thumbnail(ui, name, path.as_deref(), size);
                ui.horizontal(|ui| {
                    one(ui, wizard, dialogs, kind, path.is_some(), idle);
                });
            });
            ui.add_space(24.0);
        }
    });
    style::space_group(ui);
    ui.strong(format!(
        "Screenshots: {} of {MOST}",
        looked.screenshots.len()
    ));
    let mut removed = None;
    ui.horizontal_wrapped(|ui| {
        for (at, path) in looked.screenshots.iter().enumerate() {
            ui.vertical(|ui| {
                ui.set_width(SHOT[0]);
                let name = format!("Screenshot {}", at + 1);
                thumbnail(ui, &name, Some(path), SHOT);
                let remove = style::ghost_button(ui, "Remove");
                remove.widget_info(|| {
                    let says = format!("Remove screenshot {}", at + 1);
                    egui::WidgetInfo::labeled(egui::Role::Button, idle, says)
                });
                if remove.clicked() && idle {
                    removed = Some(at);
                }
            });
        }
    });
    if let Some(at) = removed {
        // A refusal is shown by the notice it sets.
        let _ = wizard.remove_screenshot(at);
    }
    ui.horizontal(|ui| {
        let able = idle && looked.screenshots.len() < MOST;
        if style::secondary_button(ui, "Add a screenshot...", able).clicked()
            && is_saved(wizard, dialogs)
        {
            if let Some(file) = dialogs.pick_picture("screenshot") {
                let _ = wizard.add_screenshot(&file);
            }
        }
        if let Some(folder) = wizard.store_folder().filter(|folder| folder.is_dir()) {
            if style::secondary_button(ui, "Open their folder", true).clicked() {
                dialogs.open_folder(&folder);
            }
        }
    });
    style::muted(
        ui,
        &format!(
            "Show what is best in your game first. Google recommends a game more readily with \
             {GOOD} screenshots or more. To have new ones taken, remove them all."
        ),
    );
}

/// The buttons under the icon or the banner.
fn one(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    kind: Picture,
    is_there: bool,
    idle: bool,
) {
    let words = kind.words();
    let named = |button: egui::Response, says: String| {
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, idle, &says));
        button
    };
    let choose = named(
        style::secondary_button(ui, if is_there { "Replace..." } else { "Choose..." }, idle),
        format!("Replace the {words}"),
    );
    let help = "A PNG or JPEG of yours. It is cut and brought to the size that Google wants.";
    if style::hover(choose, help).clicked() && is_saved(wizard, dialogs) {
        if let Some(file) = dialogs.pick_picture(words) {
            // A refusal is shown by the notice it sets.
            let _ = wizard.give_picture(kind, &file);
        }
    }
    let again = named(
        style::secondary_button(ui, if is_there { "Make anew" } else { "Make it" }, idle),
        format!("Make the {words} anew"),
    );
    let help = match kind {
        Picture::Icon => "From your game's icon in the Game step, or the letters of its name.",
        Picture::Banner => "The game's name as it is now, over a view of the game.",
    };
    if style::hover(again, help).clicked() && is_saved(wizard, dialogs) {
        let _ = wizard.make_picture(kind);
    }
}

/// A picture of the page, small; or the place where it will be.
fn thumbnail(ui: &mut Ui, name: &str, path: Option<&Path>, size: [f32; 2]) {
    let size = egui::Vec2::from(size);
    let Some(texture) = path.and_then(|path| texture(ui, path)) else {
        style::no_picture(ui, size, "None yet");
        return;
    };
    let picture = egui::Image::new((texture.id(), texture.resolution_vec2()))
        .fit_to_exact_size(size)
        .maintain_aspect_ratio(true)
        .alt_text(name);
    ui.add(picture);
}

/// The texture of a picture's file, read again once the file is another.
fn texture(ui: &Ui, path: &Path) -> Option<egui::TextureHandle> {
    type Kept = (Option<SystemTime>, Option<egui::TextureHandle>);
    let changed = std::fs::metadata(path).and_then(|about| about.modified());
    let changed = changed.ok();
    let memory = egui::Id::unique(("picture of the page", path));
    let kept = ui.data(|data| data.get_temp::<Kept>(memory));
    if let Some((_, texture)) = kept.filter(|(of, _)| *of == changed) {
        return texture;
    }
    let image = std::fs::read(path).ok();
    let image = image.and_then(|bytes| placewright_pack::image::decode(&bytes).ok());
    let texture = image.map(|image| {
        let name = path.to_string_lossy();
        ui.ctx()
            .load_texture(name, smaller(&image), egui::TextureOptions::LINEAR)
    });
    ui.data_mut(|data| data.insert_temp(memory, (changed, texture.clone())));
    texture
}

/// A picture with no more pixels than are shown of it.
fn smaller(image: &placewright_pack::image::Rgba) -> egui::ColorImage {
    let (width, height) = (image.width as usize, image.height as usize);
    let by = (width.max(height) / KEPT).max(1);
    let size = [width / by, height / by];
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let mut sum = [0usize; 4];
            for (dx, dy) in (0..by * by).map(|at| (at % by, at / by)) {
                let at = ((y * by + dy) * width + x * by + dx) * 4;
                for (sum, channel) in sum.iter_mut().zip(&image.rgba[at..at + 4]) {
                    *sum += usize::from(*channel);
                }
            }
            let [r, g, b, a] = sum.map(|sum| (sum / (by * by)) as u8);
            pixels.push(egui::Color32::from_rgba_unmultiplied(r, g, b, a));
        }
    }
    egui::ColorImage::new(size, pixels)
}

/// What came of sending the page to an app.
fn came_of(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    app: App,
    came: &Result<Sent, Refused>,
) {
    let refused = match came {
        Ok(sent) => {
            style::done_text(
                ui,
                match sent.changed.is_empty() {
                    true => "Google Play has all of it already.",
                    false => {
                        "Google Play has your page. Players see it once the game is public, or \
                         after Google has looked at the change."
                    }
                },
            );
            if sent.left == Left::SendForReview {
                style::warning_text(
                    ui,
                    "Google wants you to send the change for review yourself. On this page choose \
                     the button that does.",
                );
                let address = wizard.own_page(PUBLISHING, Some(app));
                page(ui, dialogs, "Open Publishing overview", &address);
            }
            return;
        }
        Err(refused) => refused,
    };
    let able = wizard.cannot_send_page().is_none() && wizard.setting_up().is_none();
    let mut how = None;
    match refused.kind {
        Kind::Differs => {
            style::warning_text(ui, &refused.fault.why);
            ui.horizontal(|ui| {
                if style::secondary_button(ui, "Replace what is there", able).clicked() {
                    how = Some(How {
                        replaces: true,
                        ..How::default()
                    });
                }
                let address = wizard.own_page(LISTING, Some(app));
                if style::secondary_button(ui, "See what is there", true).clicked() {
                    dialogs.open_page(&address);
                }
            });
        }
        Kind::InReview => {
            style::warning_text(ui, &refused.fault.why);
            if style::secondary_button(ui, "Send it now", able).clicked() {
                how = Some(How {
                    anew: true,
                    ..How::default()
                });
            }
        }
        Kind::Stopped => drop(style::muted(ui, &refused.fault.why)),
        Kind::FirstByHand => drop(style::warning_text(ui, &refused.fault.why)),
        // The stage's own line says what is wrong.
        Kind::Number | Kind::Other => {}
    }
    if let Some(how) = how {
        // A refusal is shown by the notice it sets.
        let _ = wizard.send_page_anyway(app, how);
    }
}

/// How the page is filled in at Google's without the key: each text to copy, and the pictures.
fn by_hand(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, app: App) {
    let mut steps = Steps::default();
    steps.say(
        ui,
        "Open your app's store listing. If Google shows a list, click `Main store listing` in it.",
    );
    let address = wizard.own_page(LISTING, Some(app));
    page(ui, dialogs, "Open the store listing", &address);
    steps.say(ui, "Copy each text into the box of the same name.");
    let name = wizard.app_name(app);
    let texts = &wizard.project().store_page;
    for (name, text) in [
        ("App name", Some(name.as_str())),
        ("Short description", texts.short.as_deref()),
        ("Full description", texts.description.as_deref()),
    ] {
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let copy = style::secondary_button(ui, &format!("Copy: {name}"), text.is_some());
            if copy.clicked() {
                ui.copy_text(text.unwrap_or_default().to_owned());
            }
        });
    }
    steps.say(
        ui,
        "Drop the pictures from their folder onto it: `icon.png` at `App icon`, `banner.png` at \
         `Feature graphic`, and the screenshots at `Phone screenshots`. Then save.",
    );
    let folder = wizard.store_folder().filter(|folder| folder.is_dir());
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let open = style::secondary_button(ui, "Open the folder", folder.is_some());
        if open.clicked() {
            dialogs.open_folder(&folder.unwrap_or_default());
        }
    });
    tick(ui, wizard, &Tick::Listing(app), "The page is filled in");
}

/// What to do once one of these stages is done with and something has changed since.
pub(super) fn behind(stage: Stage) -> &'static str {
    match stage {
        Stage::Policy => {
            "Your game or what you gave has changed since the policy was written. Write it anew, \
             and put the new one at its address."
        }
        _ => "The page here has changed since it was sent. Send it again.",
    }
}
