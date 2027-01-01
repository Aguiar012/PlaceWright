//! What the outputs for Android are made with: which of them are, the apps' ids, and the key
//! that signs the game. Players can be given no update that another key signed, so the wizard
//! never copies, moves or changes the key, and has the project file say which one it is.

use std::path::{Path, PathBuf};

use placewright_packager::project::{
    fingerprints_in, Android, Fingerprints, DEFAULT_ANDROID_KEY_FOLDER,
};

use super::play::Notes;
use super::{absolute, made_for, make_for, relative_to, Wizard};

/// The step's state, beside the project.
pub(super) struct Phone {
    /// The key as it was last looked at: what it is known by, `None` while it is not made, or
    /// why it cannot be used.
    key: Result<Option<Fingerprints>, String>,
    /// The ids that the payment provider was last given from the apps' own.
    given_ids: Option<String>,
    /// What the developer ticked and pasted in the Android step.
    pub(super) notes: Notes,
    /// Whether a bundle of each app was there when it was last looked for.
    pub(super) built: [bool; 2],
}

impl Default for Phone {
    fn default() -> Phone {
        Phone {
            key: Ok(None),
            given_ids: None,
            notes: Notes::default(),
            built: [false; 2],
        }
    }
}

impl Wizard {
    /// Whether the single-player game is made for Android, and the client is.
    pub fn android(&self) -> (bool, bool) {
        self.project.outputs.for_android()
    }

    /// Has the single-player game and the client made for Android, or not.
    pub fn set_android(&mut self, alone: bool, client: bool) {
        self.set_outputs(|o| {
            let (windows, linux) = made_for(o.standalone, o.standalone_windows, o.standalone_linux);
            (o.standalone, o.standalone_windows, o.standalone_linux) =
                make_for(windows, linux, alone);
            o.standalone_android = alone;
            o.attach &= o.standalone;
            let (windows, linux) = made_for(o.client, o.client_windows, o.client_linux);
            (o.client, o.client_windows, o.client_linux) = make_for(windows, linux, client);
            o.client_android = client;
        });
        self.look_at_key();
    }

    fn change_android(&mut self, change: impl FnOnce(&mut Android)) {
        let mut android = self.project.android.clone();
        change(&mut android);
        if android != self.project.android {
            self.project.android = android;
            self.changed = true;
        }
    }

    /// The app ids of the single-player game and the client; empty for none. One that will
    /// not do is kept, and stops the step with the packager's words.
    pub fn set_app_ids(&mut self, alone: &str, client: &str) {
        let given = |id: &str| (!id.trim().is_empty()).then(|| id.trim().to_owned());
        self.change_android(|android| {
            android.standalone_id = given(alone);
            android.client_id = given(client);
        });
        self.follow_app_ids();
    }

    /// The build number, which goes up with each upload. The packager says which will do.
    pub fn set_build_number(&mut self, number: u32) {
        self.change_android(|android| android.build = number);
    }

    /// The ids of the apps made for Android, as a payment provider that sells in them has
    /// them; `None` while there are none.
    pub fn apps_made(&self) -> Option<String> {
        let android = &self.project.android;
        let (alone, client) = self.android();
        let ids = [
            (alone, &android.standalone_id),
            (client, &android.client_id),
        ];
        let ids = ids.into_iter().filter(|(made, _)| *made);
        let ids: Vec<_> = ids.filter_map(|(_, id)| id.as_deref()).collect();
        (!ids.is_empty()).then(|| ids.join(", "))
    }

    /// Gives each chosen provider that goes by the apps' ids those of the apps made, unless
    /// the developer gave others.
    pub(super) fn follow_app_ids(&mut self) {
        let Some(ids) = self.apps_made() else {
            return;
        };
        let through = self.project.purchases.through().iter();
        let wants = through.filter_map(|paid| {
            let key = paid.provider().app_ids()?;
            let told = paid.settings.get(key);
            let is_ours = told.is_none() || told == self.phone.given_ids.as_ref();
            (is_ours && told != Some(&ids)).then(|| (paid.provider().name(), key))
        });
        for (name, key) in wants.collect::<Vec<_>>() {
            self.set_provider_field(name, key, &ids);
        }
        self.phone.given_ids = Some(ids);
    }

    /// The key that signs the game for Android, as it was last looked at: what Google knows it
    /// by, `None` while it is not made, or why it cannot be used.
    pub fn signing_key(&self) -> &Result<Option<Fingerprints>, String> {
        &self.phone.key
    }

    /// The folder of that key, once it is known where that is: it is beside the project's
    /// file unless the developer chose another.
    pub fn signing_key_folder(&self) -> Option<PathBuf> {
        let is_known = self.saved.is_some() || self.project.android.key.is_absolute();
        is_known.then(|| self.project.android_key_folder())
    }

    /// Looks at the key again. Once the game is made for Android and has one, the project
    /// says which it is, so that no build signs with another. Whether it says so only now.
    pub(super) fn look_at_key(&mut self) -> bool {
        self.phone.key = match self.signing_key_folder() {
            Some(folder) => self.project.check_android_key().map_err(|why| {
                // The command's words name the project file's fields; here there are buttons.
                let begins = match fingerprints_in(&folder) {
                    Ok(None) => "The key that signs the game for Android is not in its folder",
                    Ok(Some(_)) => "Another key is in the folder of the one that signs the game",
                    Err(_) => return why,
                };
                format!(
                    "{begins}. Put the folder back from your backup, or choose \"Key is \
                     elsewhere...\" in the Android step. Signed with another key, the game can never \
                     update the copies players have"
                )
            }),
            None => Ok(None),
        };
        let (Ok(Some(key)), (true, _) | (_, true)) = (&self.phone.key, self.android()) else {
            return false;
        };
        if self.project.android.key_sha256.is_some() {
            return false;
        }
        let key = key.sha256.clone();
        self.change_android(|android| android.key_sha256 = Some(key));
        true
    }

    /// Says where the key is. One that is another than the game is signed with is refused.
    pub fn set_signing_key_folder(&mut self, folder: &Path) -> Result<(), String> {
        let there = match fingerprints_in(folder) {
            Ok(there) => there,
            Err(why) => return self.refuse(super::capitalise(&why)),
        };
        let print = there.map(|key| key.sha256);
        let is_damaged = self.phone.key.is_err() && print.is_none();
        let ours = &self.project.android.key_sha256;
        if is_damaged || (ours.is_some() && *ours != print) {
            let what = match print {
                Some(_) => "holds another key than this game is signed with",
                None => "holds no key",
            };
            return self.refuse(format!("{} {what}. Nothing was changed.", folder.display()));
        }
        self.take_key_folder(folder);
        Ok(())
    }

    /// Has the next build make a new key, in a folder that has none. The old one stays where
    /// it is. Players who have the game can be given no update after this.
    pub fn start_new_signing_key(&mut self) {
        let beside = match self.signing_key_folder() {
            Some(folder) => folder.parent().map(Path::to_owned).unwrap_or_default(),
            None => return,
        };
        let names = (2..).map(|n| format!("{DEFAULT_ANDROID_KEY_FOLDER}-{n}"));
        let names = std::iter::once(DEFAULT_ANDROID_KEY_FOLDER.to_owned()).chain(names);
        let mut free = names.map(|name| beside.join(name));
        if let Some(folder) = free.find(|folder| !folder.exists()) {
            self.change_android(|android| android.key_sha256 = None);
            self.take_key_folder(&folder);
            self.done(format!(
                "The next build for Android makes a new key in {}. The old one was not touched.",
                folder.display()
            ));
        }
    }

    /// Signs the game with the key in another folder from now on. Players who have the game
    /// can be given no update after this.
    pub fn use_another_signing_key(&mut self, folder: &Path) -> Result<(), String> {
        match fingerprints_in(folder) {
            Ok(Some(_)) => {}
            Ok(None) => return self.refuse(format!("{} holds no key.", folder.display())),
            Err(why) => return self.refuse(super::capitalise(&why)),
        }
        self.change_android(|android| android.key_sha256 = None);
        self.take_key_folder(folder);
        Ok(())
    }

    fn take_key_folder(&mut self, folder: &Path) {
        let key = self.relative(folder);
        self.change_android(|android| android.key = key);
        self.look_at_key();
    }

    /// The folder of the key as a project saved at `to` is to name it: the one it is in now,
    /// as a game has one key wherever its project file is.
    pub(super) fn key_folder_from(&self, to: &Path) -> PathBuf {
        let android = &self.project.android;
        let moves = self.saved.is_some() && absolute(to) != absolute(self.project.folder());
        let has_key =
            *android != Android::default() || self.project.outputs.for_android() != (false, false);
        if android.key.is_absolute() || (moves && has_key) {
            return relative_to(to, &self.project.android_key_folder());
        }
        android.key.clone()
    }

    /// What is said of the key as the project is saved in another folder than it was in.
    pub(super) fn key_stays(&self, before: Option<&Path>) -> Option<String> {
        let before = before?.parent()?;
        let has_key = self.project.android.key != Path::new(DEFAULT_ANDROID_KEY_FOLDER);
        if absolute(before) == absolute(self.project.folder()) || !has_key {
            return None;
        }
        let folder = self.project.android_key_folder();
        let folder = folder.display();
        Some(match self.phone.key {
            Ok(None) => format!(
                "The key that will sign it for Android is to be made in {folder}, for the project \
                 saved before too."
            ),
            _ => format!(
                "The key that signs it for Android was not copied: it stays in {folder}, and both \
                 projects use it there."
            ),
        })
    }

    /// Takes the key a build has made, and saves which one it is if nothing else changed
    /// meanwhile.
    pub(super) fn take_built_key(&mut self) {
        let was_saved = !self.changed;
        if self.look_at_key() && was_saved {
            let notice = self.notice.take();
            // One that cannot be written says so.
            if self.save().is_ok() {
                self.notice = notice;
            }
        }
    }
}
