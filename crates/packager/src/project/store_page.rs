//! The table `[store-page]`: what the game's page in a store says, and what its privacy
//! policy has to be told.

use placewright_payments::google_play::upload::page::MOST_TITLE;
use toml_edit::{Table, TableLike};

use super::{put_text, Checker, Note, Project, ProjectError};

const WITHIN: &str = "store-page";

const TITLE: &str = "title";
const SHORT: &str = "short";
const DESCRIPTION: &str = "description";
const DEVELOPER: &str = "developer";
const CONTACT: &str = "contact";
const WEBSITE: &str = "website";
const PRIVACY_POLICY: &str = "privacy-policy";
const SENDS: &str = "sends";

const FIELDS: [(&str, bool); 8] = [
    (TITLE, true),
    (SHORT, true),
    (DESCRIPTION, true),
    (DEVELOPER, true),
    (CONTACT, true),
    (WEBSITE, true),
    (PRIVACY_POLICY, true),
    (SENDS, true),
];

/// What a game's page in a store says. Its pictures and its privacy policy are files: see
/// [`crate::store_page`]. Every field is as it was typed, and may be one that the store would
/// not take, which [`crate::store_page::wrongs`] says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorePage {
    /// The game's name there, if it is not [`Project::name`].
    pub title: Option<String>,
    pub short: Option<String>,
    pub description: Option<String>,
    /// Who makes the game, as its players are told.
    pub developer: Option<String>,
    /// The address for mail that players are given.
    pub contact: Option<String>,
    pub website: Option<String>,
    /// Where everybody can read the privacy policy.
    pub privacy_policy: Option<String>,
    /// What the game's scripts send elsewhere, and where, in the developer's words.
    pub sends: Option<String>,
}

impl StorePage {
    fn fields(&mut self) -> [(&'static str, &mut Option<String>); 8] {
        [
            (TITLE, &mut self.title),
            (SHORT, &mut self.short),
            (DESCRIPTION, &mut self.description),
            (DEVELOPER, &mut self.developer),
            (CONTACT, &mut self.contact),
            (WEBSITE, &mut self.website),
            (PRIVACY_POLICY, &mut self.privacy_policy),
            (SENDS, &mut self.sends),
        ]
    }
}

impl Project {
    /// The game's name in a store, never longer than one takes.
    pub fn store_title(&self) -> &str {
        shortened(self.store_page.title.as_deref().unwrap_or(&self.name))
    }
}

/// As much of a name as a store takes: whole words, unless the first alone is too long.
pub fn shortened(name: &str) -> &str {
    let Some((end, next)) = name.trim_end().char_indices().nth(MOST_TITLE) else {
        return name;
    };
    let cut = &name[..end];
    let whole = match cut.rfind(char::is_whitespace) {
        Some(space) if !next.is_whitespace() => &cut[..space],
        _ => cut,
    };
    // Nor does it end in what led on to the rest.
    let is_loose = |one: char| one.is_whitespace() || "-–—:,;&|/([".contains(one);
    match whole.trim_end_matches(is_loose) {
        "" => cut,
        whole => whole,
    }
}

impl Checker<'_> {
    pub(super) fn store_page(
        &self,
        root: &dyn TableLike,
        notes: &mut Vec<Note>,
    ) -> Result<StorePage, ProjectError> {
        let mut page = StorePage::default();
        if let Some(table) = self.table(root, WITHIN, false)? {
            self.note_fields(table, "store-page.", &FIELDS, notes);
            for (field, value) in page.fields() {
                let how = format!("as {field} = \"...\"");
                let given = self.string(table, WITHIN, field, &how)?;
                *value = given.filter(|text| !text.trim().is_empty());
            }
        }
        Ok(page)
    }
}

/// Writes the table, if it says anything or was there.
pub(super) fn write(root: &mut Table, page: &StorePage) {
    if !root.contains_key(WITHIN) && *page == StorePage::default() {
        return;
    }
    let table = root.entry(WITHIN).or_insert_with(toml_edit::table);
    if let Some(table) = table.as_table_like_mut() {
        for (field, value) in page.clone().fields() {
            put_text(table, field, value.as_deref());
        }
    }
}
