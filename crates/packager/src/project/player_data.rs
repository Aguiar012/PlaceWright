//! The `[[player-data]]` entries: which keys of the data stores are about one player, where the
//! packager cannot find that in the scripts.

use placewright_roles::PlayerKeys;
use toml_edit::TableLike;

use super::{Checker, Note, ProjectError};

const WITHIN: &str = "player-data";

const FIELDS: [(&str, bool); 3] = [("store", true), ("scope", true), ("key", true)];

impl Checker<'_> {
    pub(super) fn player_data(
        &self,
        root: &dyn TableLike,
        notes: &mut Vec<Note>,
    ) -> Result<Vec<PlayerKeys>, ProjectError> {
        let Some(item) = root.get(WITHIN) else {
            return Ok(Vec::new());
        };
        let Some(array) = item.as_array_of_tables() else {
            let why = "player-data must be a list of tables, each written [[player-data]] on a \
                       line of its own";
            return Err(self.error(self.value_line(root, WITHIN), why));
        };
        let mut all = Vec::new();
        for one in array {
            self.note_fields(one, "player-data.", &FIELDS, notes);
            let text = |field: &str, example: &str| {
                let how = format!("{field} = \"{example}\"");
                self.string(one, WITHIN, field, &how)
            };
            let keys = PlayerKeys {
                store: text("store", "Coins")?.unwrap_or_default(),
                scope: text("scope", "global")?.unwrap_or_else(|| "global".to_owned()),
                key: text("key", "player-{UserId}")?,
            };
            if let Err(why) = keys.check() {
                let why = format!(
                    "this [[player-data]] cannot be used: {why}. It names the keys about one \
                     player, with {{UserId}} where the player's number is, as store = \"Coins\" \
                     and key = \"player-{{UserId}}\""
                );
                return Err(self.error(self.line(one.span()), &why));
            }
            all.push(keys);
        }
        Ok(all)
    }
}
