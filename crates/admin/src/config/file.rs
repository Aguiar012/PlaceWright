//! The config file written. A service may be let write it and not its folder, or not at all.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use placewright_native::files;
use sha2::{Digest, Sha256};

/// What the file's text is known by, so that an edit made over a newer one is refused.
pub(crate) fn revision(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    hash.iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why the file cannot be written, with what to change; `None` if it can.
pub(crate) fn cannot_write(path: &Path) -> Option<String> {
    let error = OpenOptions::new().write(true).open(path).err()?;
    let how = if cfg!(windows) {
        "Let the account the server runs as write that file."
    } else {
        "Let the user the server runs as write that file. Under systemd with ProtectSystem, name \
         it in ReadWritePaths= too, and start the service again."
    };
    Some(format!(
        "The server may not write `{}` ({error}), so nothing can be changed here. {how} Or \
         change the file on the server.",
        path.display()
    ))
}

/// Puts `text` in the file, having kept `before` beside it as `<name>.before`, or in the save
/// folder if its own may not be written. Where a new file can take its place it does so at
/// once and whole; elsewhere it is written over, and put back if that fails.
pub(crate) fn replace(path: &Path, save: &Path, text: &str, before: &str) -> Result<(), String> {
    if let Some(why) = cannot_write(path) {
        return Err(why);
    }
    keep(path, save, "before", before)?;
    // A link's own file, and not the link, is replaced.
    let path = match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_symlink() => {
            std::fs::canonicalize(path).map_err(|error| files::cannot_write(path, &error))?
        }
        _ => path.to_path_buf(),
    };
    put(&path, text.as_bytes())
        .or_else(|_| write_over(&path, text.as_bytes()))
        .map_err(|error| files::cannot_write(&path, &error))
}

/// `<name>.<word>`, beside the file.
fn beside(path: &Path, word: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(word);
    path.with_file_name(name)
}

/// Keeps a text as `<name>.<word>` beside the file, or else in the save folder. It may hold
/// secrets, so whoever could not read the file cannot read this. Gives where.
fn keep(path: &Path, save: &Path, word: &str, text: &str) -> Result<PathBuf, String> {
    let here = beside(path, word);
    if put_like(&here, path, text.as_bytes()).is_ok() {
        return Ok(here);
    }
    let there = save.join(here.file_name().unwrap_or_default());
    put_like(&there, path, text.as_bytes()).map_err(|error| files::cannot_write(&there, &error))?;
    Ok(there)
}

/// Replaces a file by a new one, written whole first.
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    put_like(path, path, bytes)
}

/// As [`put`], for the same user and with the same rights as `like`.
fn put_like(path: &Path, like: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = beside(path, "new");
    match std::fs::remove_file(&new) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    files::write_secret(&new, bytes)?;
    let placed = same_rights(&new, like, path == like).and_then(|()| std::fs::rename(&new, path));
    if placed.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    placed
}

/// Gives a file the rights of another. One that stands in for it must have its owner too, or
/// whoever edits it by hand no longer could; any other copy that cannot stays its maker's
/// alone.
#[cfg(unix)]
fn same_rights(new: &Path, like: &Path, stands_in: bool) -> io::Result<()> {
    use std::os::unix::fs::{chown, MetadataExt};
    let (made, like) = (std::fs::metadata(new)?, std::fs::metadata(like)?);
    if (made.uid(), made.gid()) != (like.uid(), like.gid()) {
        match chown(new, Some(like.uid()), Some(like.gid())) {
            Err(error) if stands_in => return Err(error),
            Err(_) => return Ok(()),
            Ok(()) => {}
        }
    }
    std::fs::set_permissions(new, like.permissions())
}

#[cfg(not(unix))]
fn same_rights(_: &Path, _: &Path, _: bool) -> io::Result<()> {
    Ok(())
}

/// Writes over a file that cannot be replaced, and puts back what it held if that fails.
fn write_over(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let held = std::fs::read(path)?;
    let over = |bytes: &[u8]| {
        let mut file = OpenOptions::new().write(true).open(path)?;
        fill(&mut file, bytes)
    };
    over(bytes).inspect_err(|_| {
        let _ = over(&held);
    })
}

fn fill(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()
}

/// What became of a file the game could not start with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PutBack {
    /// Where it is kept, as `<name>.not-started`.
    pub kept: Result<PathBuf, String>,
    /// Whether the one before is in its place again.
    pub back: Result<(), String>,
}

/// Puts back the text the game last started with, and keeps the one it could not start with.
pub fn put_back(path: &Path, save: &Path, good: &str) -> PutBack {
    let kept = files::read_text(path).and_then(|bad| keep(path, save, "not-started", &bad));
    let back = match &kept {
        Ok(_) => replace(path, save, good, good),
        // It is the only copy of what was written in it.
        Err(why) => Err(why.clone()),
    };
    PutBack { kept, back }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pw-admin-file-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("save")).unwrap();
        std::fs::write(dir.join("server.toml"), "old, and longer\n").unwrap();
        (dir.join("server.toml"), dir.join("save"))
    }

    fn holds(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_file_before_is_kept_beside_it_and_nothing_is_left_over() {
        let (path, save) = folder("beside");
        for _ in 0..2 {
            replace(&path, &save, "new\n", "old, and longer\n").unwrap();
            assert_eq!(holds(&path), "new\n");
            assert_eq!(holds(&beside(&path, "before")), "old, and longer\n");
        }
        let put = put_back(&path, &save, "old, and longer\n");
        assert_eq!(put.back, Ok(()));
        assert_eq!(holds(&put.kept.unwrap()), "new\n");
        assert_eq!(holds(&path), "old, and longer\n");
        assert!(!beside(&path, "new").exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_that_cannot_be_replaced_is_written_over() {
        let (path, save) = folder("over");
        // What a folder that may not be written does to each new name, on every system.
        for word in ["new", "before.new"] {
            std::fs::create_dir_all(beside(&path, word).join("in the way")).unwrap();
        }
        replace(&path, &save, "new\n", "old, and longer\n").unwrap();
        assert_eq!(holds(&path), "new\n");
        assert!(!beside(&path, "before").exists());
        assert_eq!(holds(&save.join("server.toml.before")), "old, and longer\n");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_that_may_not_be_written_is_left_with_words_for_it() {
        let (path, save) = folder("locked");
        let free = std::fs::metadata(&path).unwrap().permissions();
        let mut locked = free.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&path, locked).unwrap();
        // Whoever may do everything, as in a container, may write it all the same.
        if let Some(why) = cannot_write(&path) {
            assert_eq!(replace(&path, &save, "new\n", "old"), Err(why.clone()));
            assert!(why.contains("Let the"), "{why}");
            assert_eq!(holds(&path), "old, and longer\n");
            assert!(!beside(&path, "before").exists());
            assert!(put_back(&path, &save, "good").back.is_err());
        }
        std::fs::set_permissions(&path, free).unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// As a service has it whose unit lets it write the file and not the folder.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_may_not_be_written_keeps_the_copy_in_the_save_folder() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let (path, save) = folder("closed");
        let dir = path.parent().unwrap();
        let rights = |mode| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode));
        let file = std::fs::metadata(&path).unwrap().ino();
        rights(0o555).unwrap();
        let closed = File::create(dir.join("try")).is_err();
        let done = replace(&path, &save, "new\n", "old, and longer\n");
        let put = put_back(&path, &save, "good\n");
        rights(0o755).unwrap();
        // Root may write anywhere.
        if closed {
            done.unwrap();
            assert_eq!(std::fs::metadata(&path).unwrap().ino(), file);
            assert_eq!(holds(&save.join("server.toml.before")), "good\n");
            assert_eq!(put.kept, Ok(save.join("server.toml.not-started")));
            assert_eq!(holds(&put.kept.unwrap()), "new\n");
            assert_eq!(holds(&path), "good\n");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_can_be_read_by_no_more_than_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let (path, save) = folder("rights");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        replace(&path, &save, "new\n", "old\n").unwrap();
        for path in [&path, &beside(&path, "before")] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o640);
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
