//! The program as this machine has it: its own file, and the game and the join file that
//! came with it. On a computer these are in the program's folder; on Android they are in
//! the app's file.

#[cfg(target_os = "android")]
pub use app::Program;
#[cfg(not(target_os = "android"))]
pub use executable::Program;

/// Whether the machine is held in the hand, as a phone or a tablet is. What is drawn starts
/// at less there, and the picture has fewer pixels than the display.
pub const IN_HAND: bool = cfg!(target_os = "android");

#[cfg(not(target_os = "android"))]
mod executable {
    use std::path::PathBuf;

    use winit::error::EventLoopError;
    use winit::event_loop::EventLoop;

    use crate::session::pack::{self, Found, JoinFile};

    /// An executable, whose game is attached to it or beside it.
    pub struct Program;

    impl Program {
        pub fn file(&self) -> Result<PathBuf, String> {
            std::env::current_exe()
                .map_err(|error| format!("cannot find this program's own file: {error}"))
        }

        /// The game's pack, if it has one.
        pub fn pack(&self) -> Result<Option<Found>, String> {
            Ok(pack::find(&self.file()?))
        }

        /// Where to join, in a client made for a hosted game.
        pub fn join_file(&self) -> Result<Option<JoinFile>, String> {
            pack::join_file(&self.file()?)
        }

        /// What the player is told when there is no pack.
        pub fn without_pack(&self) -> String {
            pack::missing(&self.file().unwrap_or_default())
        }

        pub fn event_loop(&self) -> Result<EventLoop<()>, EventLoopError> {
            EventLoop::new()
        }
    }
}

#[cfg(target_os = "android")]
mod app {
    use std::ffi::CString;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};

    use winit::error::EventLoopError;
    use winit::event_loop::EventLoop;
    use winit::platform::android::activity::ndk::asset::Asset;
    use winit::platform::android::activity::AndroidApp;
    use winit::platform::android::EventLoopBuilderExtAndroid;

    use placewright_assets::Piece;

    use crate::session::pack::{self, Found, JoinFile, JOIN_FILE, PIECES};

    /// An installed app, whose game is among its assets.
    pub struct Program(pub AndroidApp);

    impl Program {
        /// The app's own folder, which no other app can read or write. It stands for the
        /// program's file where what is beside that is looked for.
        pub fn file(&self) -> Result<PathBuf, String> {
            self.0
                .internal_data_path()
                .ok_or_else(|| "the app has no folder of its own".to_owned())
        }

        /// The game's pack, if it has one: where it lies in the app's file, or in that of the
        /// part of the app that Google Play installed it with. It is read there.
        pub fn pack(&self) -> Result<Option<Found>, String> {
            let lengths = self.text(PIECES)?;
            pack::find_within(lengths.as_deref(), |name| self.piece(name))
        }

        /// Where an asset stored as it is lies, if it is there.
        fn piece(&self, name: &str) -> Result<Option<Piece>, String> {
            let Some(asset) = self.asset(name) else {
                return Ok(None);
            };
            let wrong = |error: std::io::Error| {
                format!("the game's files cannot be read where they are in the app: {error}")
            };
            let opened = asset.open_file_descriptor().map_err(wrong)?;
            // The app's file by its name, as each read opens it anew.
            let name = format!("/proc/self/fd/{}", opened.fd.as_raw_fd());
            Ok(Some(Piece {
                file: std::fs::read_link(Path::new(&name)).map_err(wrong)?,
                start: opened.offset as u64,
                len: opened.size as u64,
            }))
        }

        fn asset(&self, name: &str) -> Option<Asset> {
            let name = CString::new(name).ok()?;
            self.0.asset_manager().open(&name)
        }

        /// The text of an asset, if it is there.
        fn text(&self, name: &str) -> Result<Option<String>, String> {
            let Some(mut asset) = self.asset(name) else {
                return Ok(None);
            };
            let mut text = String::new();
            asset
                .read_to_string(&mut text)
                .map_err(|error| format!("`{name}` cannot be read in the app: {error}"))?;
            Ok(Some(text))
        }

        /// Where to join, in a client made for a hosted game.
        pub fn join_file(&self) -> Result<Option<JoinFile>, String> {
            let text = self.text(JOIN_FILE)?;
            text.map(|text| pack::read_join_file(&text)).transpose()
        }

        /// What the player is told when there is no pack.
        pub fn without_pack(&self) -> String {
            "The game's files are missing from the app. Install it again.".to_owned()
        }

        pub fn event_loop(&self) -> Result<EventLoop<()>, EventLoopError> {
            EventLoop::builder()
                .with_android_app(self.0.clone())
                .build()
        }
    }
}
