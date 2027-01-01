//! What a store asks of a game, made from the project: its [pictures](pictures), its
//! [privacy policy](policy), and the [answers](answers) that follow from what the game does.
//!
//! The pictures and the policy are files in the folder [`FOLDER`] beside the project file,
//! which the developer may replace with their own:
//!
//! ```text
//! store-page/icon.png                     512 by 512
//! store-page/banner.png                   1024 by 500
//! store-page/screenshot-1.png ...         up to eight
//! store-page/view.png                     the game's world alone, for the banner
//! store-page/privacy-policy/index.html    the privacy policy, in a folder for a web host
//! store-page/sent.txt                     what was last sent to each app
//! ```

pub mod answers;
mod keeps;
pub mod pictures;
pub mod policy;
pub mod shots;
mod uses;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use placewright_payments::google_play::upload::page::{
    Known, Page, MOST_FULL, MOST_SHORT, MOST_TITLE,
};

use crate::outputs::Runtimes;
use crate::project::{Project, StorePage};

pub use keeps::{scan, Keeps};
pub use uses::{Seller, Uses};

/// Where what a store is given is kept, from the project file's folder.
pub const FOLDER: &str = "store-page";

const SENT: &str = "sent.txt";

impl Project {
    /// Where what a store is given is kept.
    pub fn store_folder(&self) -> PathBuf {
        self.folder().join(FOLDER)
    }
}

/// Whether something could be an address for mail.
pub fn is_mail(text: &str) -> bool {
    let text = text.trim();
    let has_host = |(who, host): (&str, &str)| {
        !who.is_empty()
            && host.split('.').count() > 1
            && host.split('.').all(|part| !part.is_empty())
    };
    !text.contains(|c: char| c.is_whitespace() || c == '<' || c == ',')
        && text.split_once('@').is_some_and(has_host)
}

/// Whether something is a whole address on the web. A store opens a policy by `https` alone.
pub fn is_address(text: &str, secure: bool) -> bool {
    let text = text.trim();
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://").filter(|_| !secure));
    rest.is_some_and(|rest| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        host.contains('.') && !rest.contains(|c: char| c.is_whitespace() || "<>\"".contains(c))
    })
}

/// What a store would not take of the page's texts, or still needs, each as a sentence.
pub fn wrongs(project: &Project) -> Vec<String> {
    let page = &project.store_page;
    let mut wrongs = Vec::new();
    if project.outputs.for_android() == (true, true) {
        let [one, other] = [project.store_title(), &project.client_title()]
            .map(|title| title.trim().to_lowercase());
        if one == other {
            wrongs.push("The two apps have the same name.".to_owned());
        }
    }
    for (what, text, most) in [
        ("name", Some(project.store_title()), MOST_TITLE),
        ("short description", page.short.as_deref(), MOST_SHORT),
        ("full description", page.description.as_deref(), MOST_FULL),
    ] {
        match text.map_or(0, |text| text.trim().chars().count()) {
            0 => wrongs.push(format!("The {what} is empty.")),
            count if count > most => wrongs.push(format!(
                "The {what} has {count} characters, and Google Play takes {most}."
            )),
            _ => {}
        }
    }
    match page.contact.as_deref() {
        None => wrongs.push("There is no address for mail.".to_owned()),
        Some(contact) if !is_mail(contact) => {
            wrongs.push(format!("`{contact}` is no address for mail."));
        }
        Some(_) => {}
    }
    let website = page.website.as_deref();
    if let Some(website) = website.filter(|website| !is_address(website, false)) {
        wrongs.push(format!(
            "`{website}` is no address of a website: it begins with https://"
        ));
    }
    wrongs.extend(pictures::wrongs(&project.store_folder()));
    wrongs
}

/// The page of the app with this id, as it is sent to Google Play.
pub fn page(project: &Project, app: &str) -> Page {
    let StorePage {
        short,
        description,
        contact,
        website,
        ..
    } = project.store_page.clone();
    let folder = project.store_folder();
    let one = |kind| pictures::find(&folder, kind);
    Page {
        title: project.title_of_app(app),
        short: short.unwrap_or_default(),
        full: description.unwrap_or_default(),
        contact: contact.unwrap_or_default(),
        website: website.unwrap_or_default(),
        icon: one(pictures::Kind::Icon),
        banner: one(pictures::Kind::Banner),
        screenshots: pictures::screenshots(&folder),
    }
}

/// Makes each picture that is not there: the screenshots from the game itself, if it has none,
/// the icon from the game's own, and the banner from a screenshot. One that cannot be made
/// keeps none of the others back: why, for each.
pub fn make_pictures(
    project: &Project,
    runtimes: &Runtimes,
    stop: &AtomicBool,
    say: &dyn Fn(&str),
) -> Vec<String> {
    let folder = project.store_folder();
    let title = project.store_title();
    let mut wrongs = Vec::new();
    if pictures::screenshots(&folder).is_empty() {
        wrongs.extend(shots::take(project, runtimes, stop, say).err());
    }
    if stop.load(Ordering::Relaxed) {
        return wrongs;
    }
    if pictures::find(&folder, pictures::Kind::Icon).is_none() {
        say("Making the icon");
        let own = project.icon_path();
        wrongs.extend(pictures::make_icon(&folder, own.as_deref(), title).err());
    }
    if pictures::find(&folder, pictures::Kind::Banner).is_none() {
        say("Making the banner");
        let behind = pictures::best_behind(&folder, title);
        wrongs.extend(pictures::make_banner(&folder, title, &behind).err());
    }
    wrongs
}

/// What was last sent to an app, by [`keep_sent`].
pub fn sent(folder: &Path, app: &str) -> Known {
    let text = std::fs::read_to_string(folder.join(SENT)).unwrap_or_default();
    Known::read(&part_of(&text, app))
}

/// Notes what was sent to an app, for the next time.
pub fn keep_sent(folder: &Path, app: &str, known: &Known) -> Result<(), String> {
    let path = folder.join(SENT);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut text = String::from(
        "# What was last sent to Google Play, by which PlaceWright knows what there is its own.\n",
    );
    for other in old.lines().filter_map(app_of).filter(|one| *one != app) {
        text += &format!("[{other}]\n{}", part_of(&old, other));
    }
    text += &format!("[{app}]\n{}", known.to_text());
    placewright_assets::disk::write(path, text.as_bytes())
}

fn app_of(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

/// The lines under an app's heading.
fn part_of(text: &str, app: &str) -> String {
    let lines = text.lines().skip_while(|line| app_of(line) != Some(app));
    let lines = lines.skip(1).take_while(|line| app_of(line).is_none());
    lines.map(|line| format!("{line}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_sent_is_kept_by_app() {
        let folder = std::env::temp_dir().join(format!("placewright-sent-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [one, two] = ["title a b\n", "title c d\nicon e f\n"].map(Known::read);
        keep_sent(&folder, "com.a.one", &one).unwrap();
        keep_sent(&folder, "com.a.two", &two).unwrap();
        keep_sent(&folder, "com.a.one", &two).unwrap();
        assert_eq!(sent(&folder, "com.a.one"), two);
        assert_eq!(sent(&folder, "com.a.two"), two);
        assert_eq!(sent(&folder, "com.a"), Known::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn addresses_are_told_from_other_texts() {
        for good in ["me@example.com", " a.b+c@mail.example.org "] {
            assert!(is_mail(good), "{good}");
        }
        for bad in [
            "",
            "me",
            "me@",
            "@example.com",
            "me@example",
            "a b@example.com",
        ] {
            assert!(!is_mail(bad), "{bad}");
        }
        assert!(is_address("https://example.com/privacy-policy", true));
        assert!(is_address("http://example.com", false));
        for bad in [
            "http://example.com",
            "example.com",
            "https://",
            "https://a b.c",
        ] {
            assert!(!is_address(bad, true), "{bad}");
        }
    }
}
