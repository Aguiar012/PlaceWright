//! What a bundle that was made says of itself, and whether a file of symbols is of its
//! library.

use std::path::Path;

use crate::proto::Message;
use crate::zip::Template;

/// A bundle's app id, build number and version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleInfo {
    pub id: String,
    pub version_code: u32,
    pub version_name: String,
}

/// Reads them from a bundle's own manifest.
pub fn read_bundle(path: &Path) -> Result<BundleInfo, String> {
    let damaged = || {
        format!(
            "`{}` is not a whole bundle: build the game again",
            path.display()
        )
    };
    let mut zip = Template::open(path).map_err(|why| match path.is_file() {
        true => damaged(),
        false => why,
    })?;
    let manifest = zip.need("base/manifest/AndroidManifest.xml");
    let root = Message::read(&manifest.map_err(|_| damaged())?).ok_or_else(damaged)?;
    let element = root.get(1).ok_or_else(damaged)?;
    let of = |name: &str| {
        let mut all = element.all(4).filter_map(Message::read);
        let found = all.find(|attribute| attribute.get_text(2) == name);
        found.map(|attribute| attribute.get_text(3))
    };
    Ok(BundleInfo {
        id: of("package").ok_or_else(damaged)?,
        version_code: of("versionCode")
            .and_then(|code| code.parse().ok())
            .ok_or_else(damaged)?,
        version_name: of("versionName").unwrap_or_default(),
    })
}

/// How much of a library is looked through for its id, which is in its first page.
const START: u32 = 64 * 1024;

/// The build id of each native library under a folder of a zip, by its name from there.
fn build_ids(path: &Path, folder: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut zip = Template::open(path)?;
    let mut ids = Vec::new();
    for (name, record) in zip.under(folder) {
        if name.ends_with(".so") {
            let start = zip.start(&record, START)?;
            ids.extend(build_id(&start).map(|id| (name, id.to_vec())));
        }
    }
    Ok(ids)
}

/// The id in an ELF note of the type `NT_GNU_BUILD_ID`, which the linker makes of the
/// library's contents and which stays in the symbols that are taken out of it.
fn build_id(library: &[u8]) -> Option<&[u8]> {
    const NAME: &[u8] = b"GNU\0";
    const HEAD: usize = 12;
    library
        .windows(HEAD + NAME.len())
        .enumerate()
        .find_map(|(at, note)| {
            let word = |at: usize| note[at..at + 4].try_into().map(u32::from_le_bytes).ok();
            let is_id = word(0)? == NAME.len() as u32 && word(8)? == 3 && note.ends_with(NAME);
            let len = word(4)? as usize;
            let from = at + note.len();
            (is_id && (8..=64).contains(&len)).then(|| library.get(from..from + len))?
        })
}

/// Whether a zip holds the symbols of a library in a bundle: those of another build are of no
/// use for its crashes.
pub fn fits(symbols: &Path, bundle: &Path) -> bool {
    let (Ok(theirs), Ok(ours)) = (build_ids(symbols, ""), build_ids(bundle, "base/lib/")) else {
        return false;
    };
    ours.iter().any(|one| theirs.contains(one))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_known_by_its_build_id() {
        let note = |kind: u8, len: u8| {
            let head = [4, 0, 0, 0, len, 0, 0, 0, kind, 0, 0, 0];
            [&head[..], b"GNU\0", &[9; 20]].concat()
        };
        let library = [&[1; 33][..], &note(1, 16), &note(3, 20), &[2; 9]].concat();
        assert_eq!(build_id(&library), Some(&[9; 20][..]));
        for none in [
            note(1, 20),
            note(3, 200),
            note(3, 20)[..30].to_vec(),
            vec![],
        ] {
            assert_eq!(build_id(&none), None);
        }
    }
}
