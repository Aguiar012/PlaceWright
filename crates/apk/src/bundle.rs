//! What only a bundle holds: the manifest and the table of resources as protocol buffers,
//! as `aapt2` writes them, and the files that `bundletool` reads, by
//! [its](https://github.com/google/bundletool/tree/master/src/main/proto) and
//! [`aapt2`'s](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/tools/aapt2/Resources.proto)
//! public `.proto` files. A field is named here by its number there.

use crate::icon::Picture;
use crate::manifest::{Changes, Value};
use crate::proto::{Field, Message};
use crate::App;

/// The version of `bundletool` whose rules the bundle is made by. Some of what it does
/// depends on the version a bundle says.
const BUNDLETOOL: &str = "1.18.3";

/// A bundle's manifest as a game's, and the id of its icon.
pub fn manifest(xml: &[u8], app: &App) -> Result<(Vec<u8>, u32), String> {
    let damaged = || "the template's bundle manifest is not a protocol buffer".to_owned();
    let root = Message::read(xml).ok_or_else(damaged)?;
    let element = root.get(1).ok_or_else(damaged)?;
    let placeholder = element
        .all(4)
        .filter_map(Message::read)
        .find(|attribute| attribute.get_text(2) == "package")
        .map(|attribute| attribute.get_text(3))
        .unwrap_or_default();
    let mut changes = Changes::new(app, placeholder);
    let out = node(root, &mut changes, &damaged)?;
    Ok((out.write(), changes.finish()?))
}

/// An `XmlNode` with its element's attributes changed, and those of all in it.
fn node(
    mut node: Message,
    changes: &mut Changes,
    damaged: &dyn Fn() -> String,
) -> Result<Message, String> {
    let read = |bytes: &[u8]| Message::read(bytes).ok_or_else(damaged);
    for (number, field) in &mut node.0 {
        let (1, Field::Bytes(bytes)) = (*number, field) else {
            continue;
        };
        let mut element = read(bytes)?;
        let name = element.get_text(3);
        // Attributes come before children, whichever order they are written in.
        for wanted in [4, 5] {
            for (number, field) in &mut element.0 {
                let Field::Bytes(bytes) = field else { continue };
                if *number != wanted {
                    continue;
                }
                let inner = read(bytes)?;
                let new = match wanted {
                    4 => attribute(inner, &name, changes)?,
                    _ => self::node(inner, changes, damaged)?,
                };
                *bytes = new.write();
            }
        }
        *bytes = element.write();
    }
    Ok(node)
}

/// An `XmlAttribute`, changed if the rules say so.
fn attribute(attribute: Message, element: &str, changes: &mut Changes) -> Result<Message, String> {
    let item = attribute.get(6).unwrap_or_default();
    let value = if let Some(reference) = item.get(1) {
        Value::Reference(reference.get_number(2).unwrap_or(0) as u32)
    } else if let Some(text) = item.get(2) {
        Value::Text(text.get_text(1))
    } else if let Some(primitive) = item.get(7) {
        let number = primitive.get_number(6).or(primitive.get_number(7));
        number.map_or(Value::Other, |n| Value::Number(n as u32))
    } else {
        Value::Text(attribute.get_text(3))
    };
    let new = changes.attribute(element, &attribute.get_text(2), &value)?;
    Ok(match new {
        Some(Value::Text(text)) => attribute.without(3).without(6).text(3, &text),
        Some(Value::Number(n)) => attribute
            .without(3)
            .without(6)
            .text(3, &n.to_string())
            .message(6, &decimal(n)),
        _ => attribute,
    })
}

/// An `Item` holding a whole number.
fn decimal(n: u32) -> Message {
    Message::default().message(7, &Message::default().number(6, n.into()))
}

/// A bundle's table of resources with the game's app id as its package's name, and the
/// pictures in it that are the icon, whose resource id is `icon`.
pub fn resources(table: &[u8], id: &str, icon: u32) -> Result<(Vec<u8>, Vec<Picture>), String> {
    let damaged = || "the template's resources.pb is not a table of resources".to_owned();
    let mut table = Message::read(table).ok_or_else(damaged)?;
    let mut found = Vec::new();
    for (number, field) in &mut table.0 {
        let (2, Field::Bytes(bytes)) = (*number, field) else {
            continue;
        };
        let package = Message::read(bytes).ok_or_else(damaged)?;
        pictures(&package, icon, &mut found).ok_or_else(damaged)?;
        *bytes = package.without(2).text(2, id).write();
    }
    Ok((table.write(), found))
}

/// Finds the icon's pictures in a package.
fn pictures(package: &Message, icon: u32, found: &mut Vec<Picture>) -> Option<()> {
    // Each id is a message of its own, and not there for 0.
    let id = |message: &Message| {
        let id = message.get(1).unwrap_or_default();
        id.get_number(1).unwrap_or(0) as u32
    };
    for kind in package.all(3) {
        let kind = Message::read(kind)?;
        for entry in kind.all(3) {
            let entry = Message::read(entry)?;
            let whole = id(package) << 24 | id(&kind) << 16 | id(&entry);
            let name = entry.get_text(2);
            for value in entry.all(6) {
                let value = Message::read(value)?;
                let density = value.get(1).and_then(|config| config.get_number(18));
                let item = value.get(2).and_then(|value| value.get(4));
                let Some(file) = item.and_then(|item| item.get(5)) else {
                    continue;
                };
                let density = density.unwrap_or(0) as u32;
                let path = file.get_text(1);
                found.extend(Picture::of(whole == icon, &name, path, density));
            }
        }
    }
    Some(())
}

/// `BundleConfig.pb`: a phone is given the code for its processor alone, no split for its
/// screen or its language, and native libraries and assets that are not compressed, which
/// is how the player reads them.
pub fn config() -> Vec<u8> {
    const ABI: u64 = 1;
    const SCREEN_DENSITY: u64 = 2;
    const LANGUAGE: u64 = 3;
    const PAGES_OF_16K: u64 = 2;
    let split = |by| Message::default().number(1, by);
    let splits = Message::default()
        .message(1, &split(ABI))
        .message(1, &split(SCREEN_DENSITY).number(2, 1))
        .message(1, &split(LANGUAGE).number(2, 1));
    let libraries = Message::default().number(1, 1).number(2, PAGES_OF_16K);
    Message::default()
        .message(1, &Message::default().text(2, BUNDLETOOL))
        .message(
            2,
            &Message::default()
                .message(1, &splits)
                .message(2, &libraries),
        )
        .message(3, &Message::default().text(1, "assets/**"))
        .write()
}

/// `native.pb`: which processor each folder of native libraries is for.
pub fn native(abis: &[String]) -> Result<Vec<u8>, String> {
    let mut out = Message::default();
    for abi in abis {
        let alias = match abi.as_str() {
            "arm64-v8a" => 3,
            "x86_64" => 5,
            _ => {
                return Err(format!(
                    "the template has libraries for `{abi}`, which no game is made for"
                ))
            }
        };
        let targeting = Message::default().message(1, &Message::default().number(1, alias));
        let folder = Message::default()
            .text(1, &format!("lib/{abi}"))
            .message(2, &targeting);
        out = out.message(1, &folder);
    }
    Ok(out.write())
}

/// The manifest of an asset pack that is installed with the app.
pub fn asset_pack(id: &str, name: &str) -> Vec<u8> {
    const DIST: &str = "http://schemas.android.com/apk/distribution";
    let attribute = |uri: &str, name: &str, value: &str| {
        Message::default().text(1, uri).text(2, name).text(3, value)
    };
    let element = |uri: &str, name: &str, attributes: &[Message], inner: &[Message]| {
        let mut element = Message::default().text(2, uri).text(3, name);
        for attribute in attributes {
            element = element.message(4, attribute);
        }
        for node in inner {
            element = element.message(5, node);
        }
        element
    };
    let node = |element: Message| Message::default().message(1, &element);
    // An `Item` holding `true`.
    let yes = Message::default().message(7, &Message::default().number(8, 1));
    let include = attribute(DIST, "include", "true").message(6, &yes);
    let delivery = element(
        DIST,
        "delivery",
        &[],
        &[node(element(DIST, "install-time", &[], &[]))],
    );
    let module = element(
        DIST,
        "module",
        &[attribute(DIST, "type", "asset-pack")],
        &[
            node(delivery),
            node(element(DIST, "fusing", &[include], &[])),
        ],
    );
    let space = Message::default().text(1, "dist").text(2, DIST);
    let manifest = Message::default().message(1, &space);
    let rest = element(
        "",
        "manifest",
        &[attribute("", "package", id), attribute("", "split", name)],
        &[node(module)],
    );
    node(Message([manifest.0, rest.0].concat())).write()
}
