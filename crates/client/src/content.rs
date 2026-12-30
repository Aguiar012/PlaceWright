//! What the client's scripts ask for ahead of need, fetched from the game's pack and kept
//! until whatever shows or plays it asks for it.

use std::collections::HashMap;

use placewright_pack::ids::Form;
use placewright_pack::{Fetches, Loader};
use placewright_script::Preload;

/// Feeds a client what its scripts preload.
pub struct ContentFeed {
    loader: Loader,
    /// How many forms of each asset are still to come.
    left: HashMap<String, usize>,
    /// The assets one form of which has come before the rest.
    held: Vec<String>,
}

impl ContentFeed {
    /// Takes assets from a loader over the game's pack, which must report to the
    /// client's [`fetches`](crate::Client::fetches).
    pub fn new(loader: Loader) -> ContentFeed {
        ContentFeed {
            loader,
            left: HashMap::new(),
            held: Vec::new(),
        }
    }

    /// Asks for the assets `wanted` and keeps those that have come. `now` is the host's
    /// clock in seconds. Returns a warning for each that cannot be had.
    pub(crate) fn run(&mut self, wanted: Vec<Preload>, fetches: &Fetches, now: f64) -> Vec<String> {
        for Preload { id, drawn, file } in wanted {
            // As it is drawn, if it is: what the pack made ready of it is what is asked for.
            let forms = [drawn.then(|| Form::Drawn.of(&id)), file.then(|| id.clone())];
            let forms = forms.iter().flatten();
            *self.left.entry(id.clone()).or_default() += forms.clone().count();
            for form in forms {
                self.loader.request(form);
            }
        }
        let mut warnings = Vec::new();
        for loaded in self.loader.poll(now) {
            let id = Form::split(&loaded.id).0;
            if let Some(left) = self.left.get_mut(id) {
                *left -= 1;
                if *left == 0 {
                    self.left.remove(id);
                }
            }
            match loaded.result {
                Ok(bytes) => fetches.keep(loaded.id, self.loader.index(), bytes),
                Err(error) => {
                    warnings.push(format!("cannot load the asset `{id}`: {error}"));
                }
            }
        }
        warnings
    }

    /// Whether to tell of an asset that has come only later, with the rest of it.
    pub(crate) fn hold(&mut self, id: &str) -> bool {
        let holds = self.left.contains_key(id);
        if holds {
            self.held.push(id.to_owned());
        }
        holds
    }

    /// Hears that an asset cannot be had whole.
    pub(crate) fn forget(&mut self, id: &str) {
        self.held.retain(|held| held != id);
    }

    /// The assets held back of which all has come.
    pub(crate) fn whole(&mut self) -> Vec<String> {
        let left = &self.left;
        self.held
            .extract_if(.., |id| !left.contains_key(id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use placewright_core::Value;
    use std::cell::RefCell;
    use std::rc::Rc;

    use placewright_pack::{Kind, Location, MemoryFetch, PackBuilder, Side};
    use placewright_script::OutputLevel;
    use placewright_transport::{Connector, LoopbackNetwork};

    use super::*;
    use crate::Client;

    #[test]
    fn a_script_preloads_from_the_games_pack() {
        let network = LoopbackNetwork::new();
        let _listener = network.listen("game").unwrap();
        let connection = network.connector().connect("game").unwrap();
        let lines = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lines);
        let said = move |_: OutputLevel, text: &str| sink.borrow_mut().push(text.to_owned());
        let mut client = Client::new(connection, said, || 0.0).unwrap();
        let mut pack = PackBuilder::new();
        pack.add("placewright://a", Kind::Image, vec![1, 2, 3]);
        let pack = pack.build("b", Side::Client.into()).unwrap();
        let loader = || {
            let mut fetch = MemoryFetch::new();
            fetch.insert_folder("p", pack.folder());
            Loader::new(Box::new(fetch), Location::Folder("p".to_owned()))
        };
        let shown = loader().report_to(client.fetches());
        client.set_content(ContentFeed::new(loader().report_to(client.fetches())));
        client.runtime.run_source(
            "Test",
            "game:GetService('ContentProvider'):PreloadAsync({'placewright://a', 'placewright://b'},
                function(id, status) print(id, status.Name) end)
            print('done')",
        );
        client.load_content();
        client.runtime.step(0.02);
        assert_eq!(
            lines.borrow()[..],
            [
                "client: cannot load the asset `placewright://b`: the game's files hold no such asset",
                "placewright://b Failure",
                "placewright://a Success",
                "done",
            ]
        );
        // What shows it has it without a fetch.
        let mut shown = shown;
        shown.request("placewright://a");
        assert_eq!(shown.poll(0.0)[0].result, Ok(vec![1, 2, 3]));
    }

    #[test]
    fn what_clothes_are_fitted_by_is_preloaded_as_its_file_too() {
        let network = LoopbackNetwork::new();
        let _listener = network.listen("game").unwrap();
        let connection = network.connector().connect("game").unwrap();
        let mut client = Client::new(connection, |_, _: &str| {}, || 0.0).unwrap();
        let mut pack = PackBuilder::new();
        for id in ["mesh", "cage"] {
            let id = format!("placewright://{id}");
            pack.add(&id, Kind::Mesh, id.clone().into_bytes());
            let ready = Form::Drawn.of(&id);
            pack.add(&ready, Kind::DrawnMesh, ready.clone().into_bytes());
        }
        let pack = pack.build("b", Side::Client.into()).unwrap();
        let loader = || {
            let mut fetch = MemoryFetch::new();
            fetch.insert_folder("p", pack.folder());
            Loader::new(Box::new(fetch), Location::Folder("p".to_owned()))
        };
        client.set_content(ContentFeed::new(loader().report_to(client.fetches())));
        {
            let mut model = client.runtime.model().borrow_mut();
            let mut above = model.create_service("Workspace").unwrap();
            for (class, property, mesh) in [
                ("MeshPart", "MeshContent", "placewright://mesh"),
                ("WrapTarget", "CageMeshContent", "placewright://cage"),
            ] {
                let made = model.create(class).unwrap();
                let content = Value::Content(Some(mesh.into()));
                model.set_unchecked(made, property, content).unwrap();
                model.set_parent(made, Some(above)).unwrap();
                above = made;
            }
        }
        client.runtime.run_source(
            "Test",
            "local part = workspace.MeshPart
            game:GetService('ContentProvider'):PreloadAsync({part})
            part.Name = 'Loaded'",
        );
        client.load_content();
        client.runtime.step(0.02);
        let model = client.runtime.model().borrow();
        let workspace = model.service("Workspace").unwrap();
        assert!(model
            .find_first_child(workspace, "Loaded")
            .unwrap()
            .is_some());
        // Kept ahead is what is drawn of the part, its file, and the cage's file alone.
        let mut ahead = Loader::new(Box::new(MemoryFetch::new()), Location::Folder("q".into()))
            .report_to(client.fetches());
        for (id, is_there) in [
            ("placewright://mesh", true),
            ("placewright://mesh#drawn", true),
            ("placewright://cage", true),
            ("placewright://cage#drawn", false),
        ] {
            ahead.request(id);
            let came = ahead.poll(0.0).into_iter().any(|came| came.result.is_ok());
            assert_eq!(came, is_there, "{id}");
        }
    }
}
