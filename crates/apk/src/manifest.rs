//! What changes in the template's manifest to make it a game's. The manifest is binary XML
//! in an APK and a protocol buffer in a bundle; each is walked by its own module, which
//! asks here about every attribute, so both are changed by the same rules.

use crate::App;

/// What an attribute holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(u32),
    /// A resource, by its id.
    Reference(u32),
    /// Anything else, which no rule changes.
    Other,
}

/// The attributes that name a class of the app's code. The code is the template's, and
/// its classes keep their names whatever the app id becomes.
const CLASSES: [&str; 6] = [
    "appComponentFactory",
    "backupAgent",
    "manageSpaceActivity",
    "parentActivityName",
    "targetActivity",
    "zygotePreloadName",
];

/// The elements whose `android:name` is a class.
const COMPONENTS: [&str; 7] = [
    "activity",
    "activity-alias",
    "application",
    "instrumentation",
    "provider",
    "receiver",
    "service",
];

/// The changes to one manifest, and what has been met of it so far.
pub struct Changes<'a> {
    app: &'a App<'a>,
    /// The template's own app id, which the game's takes the place of.
    placeholder: Option<String>,
    label: Option<Value>,
    icon: Option<u32>,
    version_code: bool,
    version_name: bool,
}

impl<'a> Changes<'a> {
    /// `placeholder` is the template's own app id.
    pub fn new(app: &'a App<'a>, placeholder: String) -> Changes<'a> {
        Changes {
            app,
            placeholder: Some(placeholder).filter(|id| !id.is_empty()),
            label: None,
            icon: None,
            version_code: false,
            version_name: false,
        }
    }

    /// What an attribute becomes, if it changes. Elements are given in the order of the
    /// file, so the application's label is known when an activity's is met.
    pub fn attribute(
        &mut self,
        element: &str,
        name: &str,
        value: &Value,
    ) -> Result<Option<Value>, String> {
        let app = self.app;
        match (element, name) {
            ("manifest", "versionCode") => {
                self.version_code = true;
                return Ok(Some(Value::Number(app.version_code)));
            }
            ("manifest", "versionName") => {
                self.version_name = true;
                return Ok(Some(Value::Text(app.version_name.to_owned())));
            }
            ("application", "label") => self.label = Some(value.clone()),
            ("application", "icon") => {
                if let Value::Reference(id) = value {
                    self.icon = Some(*id);
                }
            }
            _ => {}
        }
        // The application's label, and that of an activity that has the same.
        if name == "label" && self.label.as_ref() == Some(value) {
            return Ok(Some(Value::Text(app.label.to_owned())));
        }
        let (Value::Text(text), Some(placeholder)) = (value, &self.placeholder) else {
            return Ok(None);
        };
        let Some(renamed) = rename(text, placeholder, app.id) else {
            return Ok(None);
        };
        let class = CLASSES.contains(&name) || (name == "name" && COMPONENTS.contains(&element));
        if class {
            return Err(format!(
                "the template's class `{text}` is under its app id, `{placeholder}`, which \
                 changes with the game: give its classes a package of their own"
            ));
        }
        Ok(Some(Value::Text(renamed)))
    }

    /// Checks that the manifest had all there is to change; gives its icon's resource id.
    pub fn finish(self) -> Result<u32, String> {
        let lacks = |what: &str| format!("the template's manifest has no {what}");
        if self.placeholder.is_none() {
            return Err(lacks("package"));
        }
        if !self.version_code {
            return Err(lacks("android:versionCode"));
        }
        if !self.version_name {
            return Err(lacks("android:versionName"));
        }
        if self.label.is_none() {
            return Err(lacks("android:label on its application"));
        }
        self.icon
            .ok_or_else(|| lacks("android:icon on its application, as a resource"))
    }
}

/// `text` with the app id `to` wherever it has `from`, alone or as the start of a longer
/// name, such as a provider's authority. `None` if it has it nowhere.
fn rename(text: &str, from: &str, to: &str) -> Option<String> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = text;
    let mut found = false;
    let mut before = None;
    while let Some(at) = rest.find(from) {
        let (skipped, here) = rest.split_at(at);
        let after = &here[from.len()..];
        let starts = !skipped
            .chars()
            .next_back()
            .or(before)
            .is_some_and(|c| part(c) || c == '.');
        let whole = starts && !after.starts_with(part);
        out.push_str(skipped);
        out.push_str(if whole { to } else { from });
        found |= whole;
        before = from.chars().next_back();
        rest = after;
    }
    out.push_str(rest);
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_id_is_changed_where_it_is_whole() {
        let to = |text| rename(text, "dev.placewright.template", "com.a.b");
        assert_eq!(to("dev.placewright.template").unwrap(), "com.a.b");
        assert_eq!(
            to("dev.placewright.template.files;dev.placewright.template.start").unwrap(),
            "com.a.b.files;com.a.b.start"
        );
        assert_eq!(
            to("content://dev.placewright.template/x").unwrap(),
            "content://com.a.b/x"
        );
        for other in [
            "dev.placewright.templates",
            "dev.placewright.player.Main",
            "x.dev.placewright.template",
            "",
        ] {
            assert_eq!(to(other), None, "{other}");
        }
    }
}
