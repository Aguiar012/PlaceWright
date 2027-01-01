//! Puts a game's page in Google Play: its name, its descriptions, its pictures, and how its
//! players reach the developer. Like a release, all of it is done in an edit, so a stop or a
//! fault leaves the page as it was.
//!
//! What the page has already is replaced only if it was sent from here, or if the developer
//! says so.
//!
//! <https://developers.google.com/android-publisher/api-ref/rest/v3/edits.listings>
//! <https://developers.google.com/android-publisher/api-ref/rest/v3/edits.images>

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use placewright_roles::hex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::edit::{language_of, Edit};
use super::file::Source;
use super::{Fault, Job, Kind, Left, Method, Refused, Work};

/// The most characters that Google takes of each text.
pub const MOST_TITLE: usize = 30;
pub const MOST_SHORT: usize = 80;
pub const MOST_FULL: usize = 4000;

/// How much of the work is done once what Google has is known, and once all is sent.
const KNOWN: f32 = 0.05;
const SENT: f32 = 0.93;

/// A part of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Title,
    Short,
    Full,
    Icon,
    Banner,
    Screenshots,
    Contact,
    Website,
}

impl Field {
    pub const ALL: [Field; 8] = [
        Field::Title,
        Field::Short,
        Field::Full,
        Field::Icon,
        Field::Banner,
        Field::Screenshots,
        Field::Contact,
        Field::Website,
    ];

    /// What it is called where it is spoken of.
    pub fn words(self) -> &'static str {
        match self {
            Field::Title => "name",
            Field::Short => "short description",
            Field::Full => "full description",
            Field::Icon => "icon",
            Field::Banner => "banner",
            Field::Screenshots => "screenshots",
            Field::Contact => "contact address",
            Field::Website => "website",
        }
    }

    /// What it is called where it is written down.
    fn key(self) -> &'static str {
        match self {
            Field::Title => "title",
            Field::Short => "short",
            Field::Full => "full",
            Field::Icon => "icon",
            Field::Banner => "banner",
            Field::Screenshots => "screenshots",
            Field::Contact => "contact",
            Field::Website => "website",
        }
    }

    /// What Google calls a text of the listing.
    fn of_listing(self) -> Option<&'static str> {
        match self {
            Field::Title => Some("title"),
            Field::Short => Some("shortDescription"),
            Field::Full => Some("fullDescription"),
            _ => None,
        }
    }

    /// What Google calls a kind of picture.
    fn of_images(self) -> Option<&'static str> {
        match self {
            Field::Icon => Some("icon"),
            Field::Banner => Some("featureGraphic"),
            Field::Screenshots => Some("phoneScreenshots"),
            _ => None,
        }
    }

    /// What Google calls one of the app's details.
    fn of_details(self) -> Option<&'static str> {
        match self {
            Field::Contact => Some("contactEmail"),
            Field::Website => Some("contactWebsite"),
            _ => None,
        }
    }
}

/// The page as the developer has it. What is empty is not sent, and stays in Google Play as it
/// is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub short: String,
    pub full: String,
    /// An address for mail.
    pub contact: String,
    pub website: String,
    pub icon: Option<PathBuf>,
    pub banner: Option<PathBuf>,
    /// In the order they are shown.
    pub screenshots: Vec<PathBuf>,
}

impl Page {
    fn text(&self, field: Field) -> &str {
        match field {
            Field::Title => &self.title,
            Field::Short => &self.short,
            Field::Full => &self.full,
            Field::Contact => &self.contact,
            Field::Website => &self.website,
            Field::Icon | Field::Banner | Field::Screenshots => "",
        }
    }

    fn pictures(&self, field: Field) -> &[PathBuf] {
        match field {
            Field::Icon => self.icon.as_slice(),
            Field::Banner => self.banner.as_slice(),
            Field::Screenshots => &self.screenshots,
            _ => &[],
        }
    }

    fn check(&self) -> Result<(), Refused> {
        for (field, most) in [
            (Field::Title, MOST_TITLE),
            (Field::Short, MOST_SHORT),
            (Field::Full, MOST_FULL),
        ] {
            let count = tidy(self.text(field)).chars().count();
            if count > most {
                let why = format!(
                    "The {} has {count} characters, and Google Play takes {most}. Make it shorter.",
                    field.words()
                );
                return Err(Fault::new("Too much text", why).into());
            }
        }
        Ok(())
    }
}

/// What was last sent of each field, as sums: of ours, and of what Google had of it then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known(BTreeMap<Field, (String, String)>);

impl Known {
    /// Reads what [`Known::to_text`] wrote. A line that is none of it is passed over.
    pub fn read(text: &str) -> Known {
        let fields = text.lines().filter_map(|line| {
            let mut words = line.split_whitespace();
            let (key, ours, theirs) = (words.next()?, words.next()?, words.next()?);
            let field = Field::ALL.into_iter().find(|field| field.key() == key)?;
            Some((field, (ours.to_owned(), theirs.to_owned())))
        });
        Known(fields.collect())
    }

    /// Whether all of this page was sent, as it is now.
    pub fn is_of(&self, page: &Page) -> bool {
        let of_file =
            |path: &Path| std::fs::read(path).map(|file| hex::encode(&Sha256::digest(file)));
        let Ok(ours) = ours(page, of_file) else {
            return false;
        };
        let mut ours = ours.iter();
        ours.all(|(field, sum)| self.0.get(field).is_some_and(|(sent, _)| sent == sum))
    }

    pub fn to_text(&self) -> String {
        let lines = self.0.iter();
        lines
            .map(|(field, (ours, theirs))| format!("{} {ours} {theirs}\n", field.key()))
            .collect()
    }
}

/// A page that was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// The language it is in there.
    pub language: String,
    /// What was not there already.
    pub changed: Vec<Field>,
    pub left: Left,
    /// To be given with the next.
    pub known: Known,
}

/// How a page is to be sent.
#[derive(Clone, Copy, Debug, Default)]
pub struct How {
    /// Whether what Google Play has of it from elsewhere may be replaced.
    pub replaces: bool,
    /// See [`Order::anew`](super::Order::anew).
    pub anew: bool,
}

/// Sends a page to its app in Google Play. What is there already is not sent again.
pub fn put(
    key: &str,
    app: &str,
    page: &Page,
    known: &Known,
    how: How,
    job: &Job<'_>,
) -> Result<Sent, Refused> {
    page.check()?;
    let mut work = Work::new(key, app, job)?;
    work.say("Asking Google Play what the page has", 0.0)?;
    let ours = ours(page, |path| work.sum(path))?;
    Edit::with(&mut work, |edit| {
        let language = language_of(&edit.get("details")?);
        let fields: Vec<_> = ours.keys().copied().collect();
        let path = edit.path.clone();
        let theirs = Theirs::ask(edit.work, &path, &language, &fields, true)?;
        let was_sent = |field: &Field| {
            let there = known.0.get(field).map(|(_, there)| there);
            there.is_some() && there == theirs.sums.get(field)
        };
        // Google may keep a text or a picture otherwise than it was sent.
        let is_same = |field: &Field| {
            ours.get(field) == theirs.sums.get(field)
                || (was_sent(field) && known.0.get(field).map(|(ours, _)| ours) == ours.get(field))
        };
        let changed: Vec<_> = fields.iter().copied().filter(|one| !is_same(one)).collect();
        let others: Vec<_> = changed
            .iter()
            .filter(|field| theirs.sums.contains_key(field) && !was_sent(field))
            .map(|field| field.words())
            .collect();
        if !others.is_empty() && !how.replaces {
            return Err(differs(app, &others));
        }
        let mut left = Left::Nothing;
        let mut now = theirs.sums.clone();
        if !changed.is_empty() {
            edit.fill(page, &language, &theirs.listing, &changed)?;
            let filled = Theirs::ask(edit.work, &path, &language, &changed, true)?;
            now.extend(filled.sums.clone());
            let changes = Changes {
                language: language.clone(),
                sums: filled.sums,
            };
            left = edit.commit_page(changes, how.anew)?;
        }
        let mut known = known.clone();
        for (field, ours) in &ours {
            if let Some(theirs) = now.remove(field) {
                known.0.insert(*field, (ours.clone(), theirs));
            }
        }
        Ok(Sent {
            language,
            changed,
            left,
            known,
        })
    })
}

fn differs(app: &str, fields: &[&str]) -> Refused {
    let (last, others) = fields.split_last().expect("something differs");
    let all = match others {
        [] => (*last).to_owned(),
        others => format!("{} and {last}", others.join(", ")),
    };
    Refused::new(
        Kind::Differs,
        Fault::warning(
            "The page has something else already",
            format!(
                "The page of `{app}` in Google Play has another {all} already, put there by \
                 somebody in Play Console or by another program. Nothing was sent. If yours \
                 should take the place of that, say so and send it again."
            ),
        ),
    )
}

/// A text as it is sent and compared.
fn tidy(text: &str) -> String {
    text.trim().replace("\r\n", "\n")
}

/// The sum of a text, `None` of an empty one.
fn sum_of(text: &str) -> Option<String> {
    let text = tidy(text);
    (!text.is_empty()).then(|| hex::encode(&Sha256::digest(text)))
}

/// The sums of all that the developer gave, with the sum of a file as `of_file` takes it.
fn ours<E>(
    page: &Page,
    of_file: impl Fn(&Path) -> Result<String, E>,
) -> Result<BTreeMap<Field, String>, E> {
    let mut sums = BTreeMap::new();
    for field in Field::ALL {
        let pictures = page.pictures(field).iter();
        let pictures: Result<Vec<_>, _> = pictures.map(|path| of_file(path)).collect();
        let pictures = pictures?.join(",");
        let sum = sum_of(page.text(field)).or((!pictures.is_empty()).then_some(pictures));
        sums.extend(sum.map(|sum| (field, sum)));
    }
    Ok(sums)
}

/// What Google has of the page, in one edit.
struct Theirs {
    listing: Value,
    /// The fields that are not empty.
    sums: BTreeMap<Field, String>,
}

impl Theirs {
    fn ask(
        work: &mut Work,
        edit: &str,
        language: &str,
        fields: &[Field],
        heeds_stop: bool,
    ) -> Result<Theirs, Refused> {
        let mut get =
            |path: &str| work.call(Method::Get, &format!("{edit}/{path}"), None, heeds_stop);
        let listings = get("listings")?;
        let mut listings = listings["listings"].as_array().into_iter().flatten();
        let listing = listings.find(|one| one["language"] == language);
        let listing = listing.cloned().unwrap_or_default();
        let details = match fields.iter().any(|field| field.of_details().is_some()) {
            true => get("details")?,
            false => Value::Null,
        };
        let mut sums = BTreeMap::new();
        for field in fields {
            let sum = if let Some(name) = field.of_listing() {
                listing[name].as_str().and_then(sum_of)
            } else if let Some(name) = field.of_details() {
                details[name].as_str().and_then(sum_of)
            } else {
                let kind = field.of_images().unwrap_or_default();
                let said = get(&format!("listings/{language}/{kind}"))?;
                let all = said["images"].as_array().into_iter().flatten();
                let all: Vec<_> = all
                    .map(|one| one["sha256"].as_str().unwrap_or_default().to_lowercase())
                    .collect();
                (!all.is_empty()).then(|| all.join(","))
            };
            sums.extend(sum.map(|sum| (*field, sum)));
        }
        Ok(Theirs { listing, sums })
    }
}

/// What an edit changes of the page, by which it is known whether it was committed.
pub(super) struct Changes {
    language: String,
    sums: BTreeMap<Field, String>,
}

impl Changes {
    /// Whether the page has them in this edit.
    pub(super) fn are_there(&self, work: &mut Work, edit: &str) -> Result<bool, Refused> {
        let fields: Vec<_> = self.sums.keys().copied().collect();
        let theirs = Theirs::ask(work, edit, &self.language, &fields, false)?;
        Ok(theirs.sums == self.sums)
    }
}

impl Edit<'_, '_> {
    /// Puts what changed of the page into the edit.
    fn fill(
        &mut self,
        page: &Page,
        language: &str,
        listing: &Value,
        changed: &[Field],
    ) -> Result<(), Refused> {
        self.work.say("Sending the texts", KNOWN)?;
        let listing_path = format!("{}/listings/{language}", self.path);
        if changed.iter().any(|field| field.of_listing().is_some()) {
            // It is replaced as a whole, so what is not changed goes with it.
            let mut body = listing.as_object().cloned().unwrap_or_default();
            body.insert("language".to_owned(), json!(language));
            for field in changed {
                if let Some(name) = field.of_listing() {
                    body.insert(name.to_owned(), json!(tidy(page.text(*field))));
                }
            }
            let body = Value::Object(body);
            self.work
                .call(Method::Put, &listing_path, Some(&body), true)?;
        }
        let details: Map<_, _> = changed
            .iter()
            .filter_map(|field| {
                let name = field.of_details()?;
                Some((name.to_owned(), json!(tidy(page.text(*field)))))
            })
            .collect();
        if !details.is_empty() {
            let path = format!("{}/details", self.path);
            self.work
                .call(Method::Patch, &path, Some(&Value::Object(details)), true)?;
        }
        let pictures = changed.iter().map(|field| page.pictures(*field).len());
        let (all, mut at) = (pictures.sum::<usize>(), 0);
        for field in changed {
            let Some(kind) = field.of_images() else {
                continue;
            };
            let to = format!("{listing_path}/{kind}");
            self.work.call(Method::Delete, &to, None, true)?;
            for (number, path) in page.pictures(*field).iter().enumerate() {
                let what = match field {
                    Field::Screenshots => format!("screenshot {}", number + 1),
                    field => format!("the {}", field.words()),
                };
                let share = |at: usize| KNOWN + (SENT - KNOWN) * at as f32 / all.max(1) as f32;
                let sum = self.work.sum(path)?;
                let taken = self.work.put_file(
                    &to,
                    &Source {
                        path,
                        what: &what,
                        share: (share(at), share(at + 1)),
                        kind: kind_of(path)?,
                    },
                )?;
                self.work.is_whole(&taken["image"], &sum, path)?;
                at += 1;
            }
        }
        Ok(())
    }
}

/// The kind of a picture's file, which its first bytes tell.
fn kind_of(path: &Path) -> Result<&'static str, Refused> {
    let mut first = [0; 4];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut first));
    match (read, first) {
        (Ok(()), [0x89, b'P', b'N', b'G']) => Ok("image/png"),
        (Ok(()), [0xff, 0xd8, 0xff, _]) => Ok("image/jpeg"),
        _ => {
            let why = format!("{} is no PNG and no JPEG picture.", path.display());
            Err(Fault::new("Not a picture", why).into())
        }
    }
}

#[cfg(test)]
mod tests;
