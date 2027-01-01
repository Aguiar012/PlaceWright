//! The checks of what a data store keeps beside its values: older versions, notes,
//! times and lists.

use super::{Blocking, START_MS};
use crate::{
    DataError, DataKey, DataReply, DataRequest, DataStore, Entry, Forget, FoundKey, GameId, Goods,
    Info, ListKeys, ListKeysOf, ListOrders, ListSales, ListStores, ListVersions, Money, Order,
    OrderId, Outcome, Sale, Sorted, Stage, StoreInfo, Version, VersionInfo, Write, KEPT_MS, LEDGER,
    SALES, SALES_KEPT_MS,
};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

fn key(key: &str) -> DataKey {
    DataKey::new(GameId(1), "coins", "global", key)
}

fn ranked(key: &str) -> DataKey {
    DataKey::new(GameId(1), "best", "global", key).ordered()
}

impl<S: DataStore> Blocking<S> {
    fn put(&mut self, key: &DataKey, value: &str, now_ms: u64) -> Version {
        self.write(key, Write::new(value, now_ms)).unwrap()
    }

    fn got(&mut self, request: DataRequest) -> Option<Entry> {
        match self.ask(request) {
            Ok(DataReply::Got(entry)) => entry,
            other => panic!("a read was answered with {other:?}"),
        }
    }

    fn version(&mut self, key: &DataKey, version: Version, now_ms: u64) -> Option<String> {
        let key = key.clone();
        self.got(DataRequest::GetVersion {
            key,
            version,
            now_ms,
        })
        .map(|entry| String::from_utf8(entry.value).unwrap())
    }

    fn version_at(&mut self, key: &DataKey, at_ms: u64, now_ms: u64) -> Option<String> {
        let key = key.clone();
        self.got(DataRequest::GetVersionAt { key, at_ms, now_ms })
            .map(|entry| String::from_utf8(entry.value).unwrap())
    }

    fn versions(&mut self, list: ListVersions) -> Vec<VersionInfo> {
        match self.ask(DataRequest::ListVersions(list)) {
            Ok(DataReply::Versions(versions)) => versions,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn keys(&mut self, list: ListKeys) -> Vec<String> {
        match self.ask(DataRequest::ListKeys(list)) {
            Ok(DataReply::Keys(keys)) => keys,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn stores(&mut self, list: ListStores) -> Vec<StoreInfo> {
        match self.ask(DataRequest::ListStores(list)) {
            Ok(DataReply::Stores(stores)) => stores,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn entries(&mut self, request: DataRequest) -> Vec<(String, String)> {
        match self.ask(request) {
            Ok(DataReply::Entries(entries)) => entries
                .into_iter()
                .map(|(key, entry)| (key, String::from_utf8(entry.value).unwrap()))
                .collect(),
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn keys_of(&mut self, list: ListKeysOf) -> Vec<FoundKey> {
        match self.ask(DataRequest::ListKeysOf(list)) {
            Ok(DataReply::Found(keys)) => keys,
            other => panic!("a list was answered with {other:?}"),
        }
    }

    fn sales(&mut self, list: &ListSales) -> Vec<Sale> {
        let reply = self.ask(list.request()).unwrap();
        list.read(reply)
    }

    fn sorted(&mut self, list: Sorted) -> Vec<(String, i64)> {
        match self.ask(DataRequest::Sorted(list)) {
            Ok(DataReply::Sorted(keys)) => keys,
            other => panic!("a list was answered with {other:?}"),
        }
    }
}

fn all_versions(key: &DataKey, now_ms: u64) -> ListVersions {
    ListVersions {
        key: key.clone(),
        ascending: true,
        from_ms: None,
        to_ms: None,
        after: None,
        limit: 100,
        now_ms,
    }
}

fn all_keys(scope: Option<&str>) -> ListKeys {
    ListKeys {
        game: GameId(1),
        ordered: false,
        store: "coins".to_owned(),
        scope: scope.map(str::to_owned),
        prefix: String::new(),
        after: None,
        limit: 100,
        exclude_deleted: false,
        now_ms: START_MS,
    }
}

fn all_stores() -> ListStores {
    ListStores {
        game: GameId(1),
        ordered: false,
        prefix: String::new(),
        after: None,
        limit: 100,
        now_ms: START_MS,
    }
}

fn all_sorted() -> Sorted {
    Sorted {
        game: GameId(1),
        store: "best".to_owned(),
        scope: "global".to_owned(),
        prefix: String::new(),
        ascending: true,
        min: None,
        max: None,
        after: None,
        limit: 100,
    }
}

pub fn what_is_kept_beside_a_value_comes_back(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let write = Write {
        user_ids: vec![156, -2, i64::MAX],
        metadata: Some(b"{\"a\":1}".to_vec()),
        ..Write::new("5", START_MS)
    };
    let request = DataRequest::Set(key("a"), write.clone());
    let Ok(DataReply::Stored(version, info)) = store.ask(request) else {
        panic!("a write was not answered as one");
    };
    let expected = Info {
        user_ids: write.user_ids,
        metadata: write.metadata,
        created_ms: START_MS,
        updated_ms: START_MS,
    };
    assert_eq!(info, expected);
    let entry = store.get(&key("a")).unwrap().unwrap();
    assert_eq!((entry.version, entry.info), (version, expected));
    // A write that gives none has none, and the key keeps when it was made.
    let later = START_MS + MINUTE;
    let request = DataRequest::WriteIf {
        key: key("a"),
        expected: Some(version),
        write: Write::new("6", later),
    };
    let Ok(DataReply::Stored(_, info)) = store.ask(request) else {
        panic!("a write was not answered as one");
    };
    let expected = Info {
        created_ms: START_MS,
        updated_ms: later,
        ..Info::default()
    };
    assert_eq!(info, expected);
    let removed = store.remove_at(&key("a"), later).unwrap().unwrap();
    assert_eq!(removed.info, expected);
    // A key written again after its removal is a new one.
    store.put(&key("a"), "7", later + MINUTE);
    let entry = store.get(&key("a")).unwrap().unwrap();
    assert_eq!(entry.info.created_ms, later + MINUTE);
}

pub fn the_last_write_of_each_hour_is_kept(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    let second = store.put(&key, "2", START_MS + MINUTE);
    let third = store.put(&key, "3", START_MS + HOUR);
    let now = START_MS + HOUR;
    assert_eq!(store.version(&key, first, now), None);
    assert_eq!(store.version(&key, second, now).as_deref(), Some("2"));
    assert_eq!(store.version(&key, third, now).as_deref(), Some("3"));
    let listed = store.versions(all_versions(&key, now));
    let expected =
        [(second, START_MS + MINUTE), (third, now)].map(|(version, created_ms)| VersionInfo {
            version,
            created_ms,
            deleted: false,
        });
    assert_eq!(listed, expected);
    // The hours are the clock's, not counted from the first write.
    let fourth = store.put(&key, "4", now + 55 * MINUTE);
    assert_eq!(store.version(&key, third, now + HOUR).as_deref(), Some("3"));
    assert_eq!(
        store.version(&key, fourth, now + HOUR).as_deref(),
        Some("4")
    );
    assert_eq!(store.version(&key, Version(u64::MAX >> 1), now), None);
}

pub fn a_removal_is_a_version_that_reads_as_nothing(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    store.remove_at(&key, START_MS + 1).unwrap();
    // Nothing is removed twice.
    assert_eq!(store.remove_at(&key, START_MS + 2).unwrap(), None);
    let second = store.put(&key, "2", START_MS + 3);
    let now = START_MS + 3;
    // The same hour or not, a removal keeps what was there.
    assert_eq!(store.version(&key, first, now).as_deref(), Some("1"));
    let listed = store.versions(all_versions(&key, now));
    let marks: Vec<(u64, bool)> = listed.iter().map(|v| (v.created_ms, v.deleted)).collect();
    assert_eq!(
        marks,
        [
            (START_MS, false),
            (START_MS + 1, true),
            (START_MS + 3, false)
        ]
    );
    assert_eq!(store.version(&key, listed[1].version, now), None);
    assert_eq!((listed[0].version, listed[2].version), (first, second));
}

pub fn a_version_that_was_replaced_is_kept_for_thirty_days(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    // It counts from when it was replaced, however old it is.
    let replaced = START_MS + 3 * KEPT_MS;
    let second = store.put(&key, "2", replaced);
    let (before, after) = (replaced + KEPT_MS - 1, replaced + KEPT_MS);
    assert_eq!(store.version(&key, first, before).as_deref(), Some("1"));
    assert_eq!(store.versions(all_versions(&key, before)).len(), 2);
    assert_eq!(store.version(&key, first, after), None);
    assert_eq!(store.versions(all_versions(&key, after)).len(), 1);
    // The latest is kept for ever.
    let late = replaced + 9 * KEPT_MS;
    assert_eq!(store.version(&key, second, late).as_deref(), Some("2"));
    // A removed key is listed as long as it is kept.
    store.remove_at(&key, late).unwrap();
    let list = |now_ms| ListKeys {
        now_ms,
        ..all_keys(Some("global"))
    };
    assert_eq!(store.keys(list(late + KEPT_MS - 1)), ["a"]);
    assert_eq!(store.keys(list(late + KEPT_MS)), [""; 0]);
}

pub fn the_version_of_a_time_is_found(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    store.put(&key, "1", START_MS);
    store.put(&key, "2", START_MS + HOUR);
    store.put(&key, "3", START_MS + HOUR + MINUTE);
    store.remove_at(&key, START_MS + 2 * HOUR).unwrap();
    let now = START_MS + 3 * HOUR;
    let mut at = |at_ms: u64| store.version_at(&key, at_ms, now);
    assert_eq!(at(START_MS - 1), None);
    assert_eq!(at(START_MS).as_deref(), Some("1"));
    assert_eq!(at(START_MS + HOUR - 1).as_deref(), Some("1"));
    // The version of this time was written over within its hour.
    assert_eq!(at(START_MS + HOUR), None);
    assert_eq!(at(START_MS + HOUR + MINUTE).as_deref(), Some("3"));
    assert_eq!(at(START_MS + 2 * HOUR), None);
    assert_eq!(at(now), None);
}

pub fn one_version_is_removed_for_good(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let first = store.put(&key, "1", START_MS);
    let second = store.put(&key, "2", START_MS + HOUR);
    let third = store.put(&key, "3", START_MS + 2 * HOUR);
    let now = START_MS + 2 * HOUR;
    let mut remove = |version| {
        let key = key.clone();
        match store.ask(DataRequest::RemoveVersion { key, version }) {
            Ok(DataReply::Removed(entry)) => entry.map(|entry| entry.value),
            other => panic!("a removal was answered with {other:?}"),
        }
    };
    assert_eq!(remove(second), Some(b"2".to_vec()));
    assert_eq!(remove(second), None);
    assert_eq!(remove(third), Some(b"3".to_vec()));
    // With its latest version gone the key is absent, and no removal is listed.
    assert_eq!(store.get(&key).unwrap(), None);
    let left = store.versions(all_versions(&key, now));
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].version, left[0].deleted), (first, false));
    let stale = store.write_if(&key, Some(third), b"x".to_vec());
    assert_eq!(stale, Err(DataError::Conflict(None)));
    store.write_if(&key, None, b"4".to_vec()).unwrap();
    assert_eq!(store.get(&key).unwrap().unwrap().value, b"4");
}

pub fn versions_are_listed_both_ways_and_in_parts(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let written: Vec<Version> = (0..5)
        .map(|hour| store.put(&key, "1", START_MS + hour * HOUR))
        .collect();
    let now = START_MS + 5 * HOUR;
    let mut list = |ascending, from: Option<u64>, to: Option<u64>, after, limit| {
        let list = ListVersions {
            ascending,
            from_ms: from.map(|hour| START_MS + hour * HOUR),
            to_ms: to.map(|hour| START_MS + hour * HOUR),
            after,
            limit,
            ..all_versions(&key, now)
        };
        let found = store.versions(list).into_iter();
        let at = |found: VersionInfo| written.iter().position(|v| *v == found.version).unwrap();
        found.map(at).collect::<Vec<usize>>()
    };
    assert_eq!(list(true, None, None, None, 2), [0, 1]);
    assert_eq!(list(true, None, None, Some(written[1]), 2), [2, 3]);
    assert_eq!(list(true, None, None, Some(written[3]), 2), [4]);
    assert_eq!(list(false, None, None, None, 2), [4, 3]);
    assert_eq!(list(false, None, None, Some(written[3]), 9), [2, 1, 0]);
    // Both ends are in.
    assert_eq!(list(true, Some(1), Some(3), None, 9), [1, 2, 3]);
    assert_eq!(list(false, Some(4), None, None, 9), [4]);
    let other = all_versions(&self::key("b"), now);
    assert_eq!(store.versions(other), []);
}

pub fn keys_are_listed_by_scope_and_prefix(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let keys = [
        ("global", "b"),
        ("global", "a%1"),
        ("global", "a_1"),
        ("global", "B"),
        ("global", "\u{e9}"),
        ("other", "a_2"),
    ];
    for (scope, key) in keys {
        store.put(&DataKey::new(GameId(1), "coins", scope, key), "1", START_MS);
    }
    for elsewhere in [
        DataKey::new(GameId(2), "coins", "global", "z"),
        DataKey::new(GameId(1), "gems", "global", "z"),
        DataKey::new(GameId(1), "coins", "global", "z").ordered(),
    ] {
        let write = Write::ranked("1", 1, START_MS);
        store.write(&elsewhere, write).unwrap();
    }
    // In the order of their bytes, on every store.
    let all = store.keys(all_keys(Some("global")));
    assert_eq!(all, ["B", "a%1", "a_1", "b", "\u{e9}"]);
    let mut list = |scope: Option<&str>, prefix: &str, after: Option<&str>, limit| {
        store.keys(ListKeys {
            prefix: prefix.to_owned(),
            after: after.map(str::to_owned),
            limit,
            ..all_keys(scope)
        })
    };
    // A prefix is plain text.
    assert_eq!(list(Some("global"), "a_", None, 9), ["a_1"]);
    assert_eq!(list(Some("global"), "a%", None, 9), ["a%1"]);
    assert_eq!(list(Some("global"), "", Some("a%1"), 2), ["a_1", "b"]);
    assert_eq!(list(Some("nowhere"), "", None, 9), [""; 0]);
    let every = list(None, "", Some("global/b"), 9);
    assert_eq!(every, ["global/\u{e9}", "other/a_2"]);
    assert_eq!(list(None, "other/a", None, 9), ["other/a_2"]);
    // A removed key is listed unless it is asked not to be.
    store.remove(&key("b")).unwrap();
    assert_eq!(store.keys(all_keys(Some("global"))).len(), 5);
    let without = store.keys(ListKeys {
        exclude_deleted: true,
        ..all_keys(Some("global"))
    });
    assert_eq!(without, ["B", "a%1", "a_1", "\u{e9}"]);
    // With what they hold, a removed key is left out in any case.
    let list = ListKeys {
        after: Some("global/a%1".to_owned()),
        limit: 2,
        ..all_keys(None)
    };
    let pairs = [("global/a_1", "1"), ("global/\u{e9}", "1")];
    let pairs = pairs.map(|(key, value)| (key.to_owned(), value.to_owned()));
    assert_eq!(store.entries(DataRequest::ListEntries(list)), pairs);
    let ordered = ListKeys {
        ordered: true,
        ..all_keys(None)
    };
    assert_eq!(store.keys(ordered), ["global/z"]);
}

pub fn stores_are_listed_with_their_times(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let at = |store: &str, scope: &str, key: &str| DataKey::new(GameId(1), store, scope, key);
    store.put(&at("coins", "global", "a"), "1", START_MS + 1);
    store.put(&at("coins", "other", "b"), "1", START_MS);
    store.put(&at("coins", "global", "a"), "2", START_MS + 5);
    store.put(&at("Coins", "global", "a"), "1", START_MS);
    store.put(&at("gems", "global", "a"), "1", START_MS);
    store
        .write(&ranked("a"), Write::ranked("1", 1, START_MS))
        .unwrap();
    store.put(
        &DataKey::new(GameId(2), "theirs", "global", "a"),
        "1",
        START_MS,
    );
    let all = store.stores(all_stores());
    let names: Vec<&str> = all.iter().map(|store| store.name.as_str()).collect();
    assert_eq!(names, ["Coins", "coins", "gems"]);
    assert_eq!(
        (all[1].created_ms, all[1].updated_ms),
        (START_MS, START_MS + 5)
    );
    let mut list = |prefix: &str, after: Option<&str>, limit| {
        let list = ListStores {
            prefix: prefix.to_owned(),
            after: after.map(str::to_owned),
            limit,
            ..all_stores()
        };
        let found = store.stores(list).into_iter();
        found.map(|store| store.name).collect::<Vec<String>>()
    };
    assert_eq!(list("", None, 2), ["Coins", "coins"]);
    assert_eq!(list("", Some("coins"), 2), ["gems"]);
    assert_eq!(list("co", None, 9), ["coins"]);
    let ordered = store.stores(ListStores {
        ordered: true,
        ..all_stores()
    });
    assert_eq!(ordered.len(), 1);
    assert_eq!(ordered[0].name, "best");
    // The engine's own are in neither list.
    store.put(&at(LEDGER, "orders", "42/a"), "1", START_MS);
    let own = at(SALES, "sales", "42/a").ordered();
    store.write(&own, Write::ranked("1", 1, START_MS)).unwrap();
    for (is_ordered, count) in [(false, 3), (true, 1)] {
        let list = ListStores {
            ordered: is_ordered,
            ..all_stores()
        };
        assert_eq!(store.stores(list).len(), count);
    }
}

pub fn an_ordered_store_sorts_its_keys(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let ranks = [("a", 5), ("b", -3), ("c", 5), ("d", i64::MAX), ("e", 0)];
    for (key, rank) in ranks {
        let write = Write::ranked(rank.to_string(), rank, START_MS);
        store.write(&ranked(key), write).unwrap();
    }
    // Others that must not be in the list.
    let elsewhere = DataKey::new(GameId(1), "best", "other", "z").ordered();
    store
        .write(&elsewhere, Write::ranked("1", 1, START_MS))
        .unwrap();
    store.put(
        &DataKey::new(GameId(1), "best", "global", "z"),
        "1",
        START_MS,
    );
    let mut list = |ascending, min, max, after: Option<(i64, &str)>, limit| {
        let list = Sorted {
            ascending,
            min,
            max,
            after: after.map(|(rank, key)| (rank, key.to_owned())),
            limit,
            ..all_sorted()
        };
        let found = store.sorted(list);
        assert!(found
            .iter()
            .all(|(key, rank)| ranks.iter().any(|(k, r)| k == key && r == rank)));
        let keys = found.into_iter().map(|(key, _)| key);
        keys.collect::<Vec<String>>().concat()
    };
    assert_eq!(list(true, None, None, None, 9), "beacd");
    assert_eq!(list(false, None, None, None, 9), "dcaeb");
    assert_eq!(list(true, Some(0), Some(5), None, 9), "eac");
    assert_eq!(list(true, None, None, Some((5, "a")), 9), "cd");
    assert_eq!(list(false, None, None, Some((5, "c")), 2), "ae");
    assert_eq!(list(false, None, None, None, 1), "d");
    let entries = store.entries(DataRequest::SortedEntries(Sorted {
        ascending: false,
        max: Some(5),
        limit: 2,
        ..all_sorted()
    }));
    let pair = |key: &str| (key.to_owned(), "5".to_owned());
    assert_eq!(entries, [pair("c"), pair("a")]);
    let starts = store.sorted(Sorted {
        prefix: "b".to_owned(),
        ..all_sorted()
    });
    assert_eq!(starts, [("b".to_owned(), -3)]);
}

pub fn an_ordered_store_keeps_no_older_version(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let first = store
        .write(&ranked("a"), Write::ranked("1", 1, START_MS))
        .unwrap();
    let later = START_MS + 5 * HOUR;
    store
        .write(&ranked("a"), Write::ranked("2", 2, later))
        .unwrap();
    assert_eq!(store.version(&ranked("a"), first, later), None);
    assert_eq!(store.versions(all_versions(&ranked("a"), later)).len(), 1);
    assert_eq!(store.sorted(all_sorted()), [("a".to_owned(), 2)]);
    let removed = store.remove_at(&ranked("a"), later).unwrap().unwrap();
    assert_eq!(removed.value, b"2");
    assert_eq!(store.get(&ranked("a")).unwrap(), None);
    assert_eq!(store.versions(all_versions(&ranked("a"), later)), []);
    assert_eq!(store.sorted(all_sorted()), []);
}

pub fn what_is_about_a_user_is_found(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let at = |store: &str, scope: &str, key: &str| DataKey::new(GameId(1), store, scope, key);
    let by_text = [
        at("coins", "global", "1042"),
        at("coins", "global", "Player_1042"),
        at("coins", "slots", "1042-a"),
        at("gems", "global", "a10421 b1042"),
        at("best", "global", "1042").ordered(),
    ];
    for key in &by_text {
        let write = Write::ranked("1", 1, START_MS);
        store.write(key, write).unwrap();
    }
    for key in ["10421", "11042", "Player_110421", "104 2", "player"] {
        store.put(&at("coins", "global", key), "1", START_MS);
    }
    // By who the value is about, which no other number there is taken for.
    for (key, user_ids) in [("both", vec![7, 1042]), ("others", vec![10421, 11042, 42])] {
        let write = Write {
            user_ids,
            ..Write::new("1", START_MS)
        };
        store.write(&at("about", "global", key), write).unwrap();
    }
    // Another game's, and the engine's own.
    let elsewhere = DataKey::new(GameId(2), "coins", "global", "1042");
    store.put(&elsewhere, "1", START_MS);
    for key in [
        at(LEDGER, "orders", "1042/a"),
        at(SALES, "sales", "1042/a").ordered(),
    ] {
        let write = Write {
            user_ids: vec![1042],
            ..Write::ranked("1", 1, START_MS)
        };
        store.write(&key, write).unwrap();
    }
    let list = |after: Option<&DataKey>, limit| ListKeysOf {
        game: GameId(1),
        user: 1042,
        after: after.cloned(),
        limit,
        now_ms: START_MS,
    };
    let mut expected = vec![at("about", "global", "both")];
    expected.extend(by_text);
    let all = store.keys_of(list(None, 99));
    let keys: Vec<_> = all.iter().map(|found| found.key.clone()).collect();
    assert_eq!(keys, expected);
    assert!(all
        .iter()
        .all(|found| !found.deleted && found.updated_ms == START_MS));
    // In parts, from standard stores into ordered ones.
    let mut parts = Vec::new();
    while let found @ [_, ..] = &store.keys_of(list(parts.last(), 2))[..] {
        assert!(found.len() <= 2);
        parts.extend(found.iter().map(|found| found.key.clone()));
    }
    assert_eq!(parts, expected);
    // One that was removed can be put back as long as its versions are kept.
    store.remove(&expected[1]).unwrap();
    let found = store.keys_of(list(Some(&expected[0]), 1));
    assert_eq!((&found[0].key, found[0].deleted), (&expected[1], true));
}

fn erased(store: &mut Blocking<impl DataStore>, request: DataRequest) -> u64 {
    match store.ask(request).unwrap() {
        DataReply::Forgotten(count) => count,
        other => panic!("something was to be erased: {other:?}"),
    }
}

pub fn what_is_about_a_user_alone_is_erased(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let at = |game, store: &str, key: &str| DataKey::new(GameId(game), store, "global", key);
    let write = |user_ids: &[i64], now_ms| Write {
        user_ids: user_ids.to_vec(),
        ..Write::ranked("1", 1, now_ms)
    };
    let later = START_MS + 5 * HOUR;
    let (own, removed) = (at(1, "coins", "a"), at(1, "coins", "b"));
    let ranked = at(1, "best", "a").ordered();
    let (shared, once) = (at(1, "coins", "both"), at(1, "coins", "once"));
    for key in [&own, &removed, &ranked, &once] {
        store.write(key, write(&[12], START_MS)).unwrap();
    }
    // An older version goes with its key, whomever it names.
    store.write(&own, write(&[12, 7], later)).unwrap();
    store.write(&own, write(&[12], later + 2 * HOUR)).unwrap();
    store.write(&shared, write(&[12, 7], START_MS)).unwrap();
    store.write(&once, write(&[7], later)).unwrap();
    store.remove_at(&removed, later).unwrap();
    // Kept: what is about others, by text alone, another game's, and the engine's own.
    let kept = [
        (at(1, "coins", "12"), vec![]),
        (at(1, "coins", "c"), vec![120]),
        (at(1, "coins", "d"), vec![1]),
        (at(2, "coins", "a"), vec![12]),
        (at(1, LEDGER, "12/a"), vec![12]),
    ];
    for (key, user_ids) in &kept {
        store.write(key, write(user_ids, START_MS)).unwrap();
    }
    let forget = |user| DataRequest::ForgetUser {
        game: GameId(1),
        user,
    };
    assert_eq!(erased(&mut store, forget(12)), 3);
    for key in [&own, &removed, &ranked] {
        assert_eq!(store.get(key).unwrap(), None);
        assert_eq!(store.versions(all_versions(key, later)), []);
    }
    assert!(store.get(&shared).unwrap().is_some());
    assert!(store.get(&once).unwrap().is_some());
    assert_eq!(store.versions(all_versions(&once, later)).len(), 1);
    for (key, _) in &kept {
        assert!(store.get(key).unwrap().is_some(), "{key:?}");
    }
    assert_eq!(erased(&mut store, forget(12)), 0);
}

pub fn a_key_is_erased_with_every_version(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let at = |scope: &str, key: &str| DataKey::new(GameId(1), "coins", scope, key);
    let later = START_MS + 5 * HOUR;
    let (one, other) = (at("a", "1"), at("a", "2"));
    for (key, now_ms) in [(&one, START_MS), (&one, later), (&other, later)] {
        store.put(key, "1", now_ms);
    }
    store.remove_at(&other, later).unwrap();
    store.put(&at("b", "1"), "1", later);
    let best = at("a", "1").ordered();
    store.write(&best, Write::ranked("1", 1, later)).unwrap();
    assert_eq!(erased(&mut store, Forget::key(one.clone())), 1);
    assert_eq!(store.get(&one).unwrap(), None);
    assert_eq!(store.versions(all_versions(&one, later)), []);
    assert_eq!(erased(&mut store, Forget::key(one.clone())), 0);
    // Every key of a scope, and the marks of those removed.
    store.put(&one, "2", later);
    let scope = Forget {
        game: GameId(1),
        ordered: false,
        store: "coins".to_owned(),
        scope: "a".to_owned(),
        key: None,
    };
    assert_eq!(erased(&mut store, DataRequest::Forget(scope)), 2);
    assert_eq!(store.versions(all_versions(&other, later)), []);
    assert!(store.get(&at("b", "1")).unwrap().is_some());
    assert!(store.get(&best).unwrap().is_some());
}

pub fn an_edit_keeps_what_it_replaces(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let key = key("a");
    let write = Write {
        user_ids: vec![42],
        metadata: Some(b"{}".to_vec()),
        ..Write::new("1", START_MS)
    };
    store.write(&key, write).unwrap();
    let shown = store.get(&key).unwrap().unwrap();
    let edit = |entry: &Entry, value: &str, now_ms| DataRequest::WriteIf {
        key: key.clone(),
        expected: Some(entry.version),
        write: Write::edit(entry, value, None, now_ms),
    };
    // In the same hour, where the game's own write would leave nothing.
    let now = START_MS + MINUTE;
    let Ok(DataReply::Stored(edited, info)) = store.ask(edit(&shown, "2", now)) else {
        panic!("an edit was not answered as a write");
    };
    assert_eq!((info.user_ids, info.created_ms), (vec![42], START_MS));
    assert_eq!(info.metadata.as_deref(), Some(&b"{}"[..]));
    let before = store.version(&key, shown.version, now);
    assert_eq!(before.as_deref(), Some("1"));
    assert_eq!(store.versions(all_versions(&key, now)).len(), 2);
    // The game saves, and an edit of what was shown before changes nothing.
    let saved = store.put(&key, "3", now + 1);
    let Err(DataError::Conflict(Some(there))) = store.ask(edit(&shown, "4", now + 2)) else {
        panic!("an edit wrote over a newer save");
    };
    assert_eq!((there.value.as_slice(), there.version), (&b"3"[..], saved));
    assert_eq!(store.get(&key).unwrap(), Some(there));
    // What the game itself wrote over within the hour is gone, as ever.
    assert_eq!(store.version(&key, edited, now), None);
    assert_eq!(
        store.version(&key, shown.version, now).as_deref(),
        Some("1")
    );
    // An ordered store keeps none.
    store
        .write(&ranked("a"), Write::ranked("1", 1, START_MS))
        .unwrap();
    let shown = store.get(&ranked("a")).unwrap().unwrap();
    let request = DataRequest::WriteIf {
        key: ranked("a"),
        expected: Some(shown.version),
        write: Write::edit(&shown, "2", Some(2), now),
    };
    store.ask(request).unwrap();
    assert_eq!(store.version(&ranked("a"), shown.version, now), None);
    assert_eq!(store.sorted(all_sorted()), [("a".to_owned(), 2)]);
}

pub fn sales_are_listed_and_kept_for_two_years(store: impl DataStore) {
    let mut store = Blocking::new(store);
    let order = Order {
        goods: Goods::Product,
        item: 71,
        robux: 300,
        through: "paypal".to_owned(),
        amount: Money::new(300, "USD"),
        place: 1,
        made_ms: START_MS - 5,
        begun: Some("5O1".to_owned()),
        token: None,
        paid: None,
    };
    let id = |user, unique: &str| OrderId {
        game: GameId(1),
        user,
        unique: unique.to_owned(),
    };
    let declined = || Outcome::Declined("no money".to_owned());
    let line = |user, unique: &str, outcome, at| {
        let name = Some("Coins".to_owned());
        Sale::of(&id(user, unique), &order, name, outcome, at)
    };
    let first = line(4, "a", declined(), START_MS);
    let lines = [
        line(42, "b", Outcome::Given, START_MS + 2),
        line(4, "d", Outcome::Given, START_MS + 1),
        line(4, "c", declined(), START_MS + 1),
        first.clone(),
    ];
    for line in &lines {
        store.ask(line.request(None)).unwrap();
    }
    // The line of an order is there once, whoever writes it again.
    let again = line(4, "a", declined(), START_MS + 9);
    let Err(DataError::Conflict(Some(there))) = store.ask(again.request(None)) else {
        panic!("an order has two lines");
    };
    assert!(!again.over(&there));
    let given = line(4, "a", Outcome::Given, START_MS + 9);
    assert!(given.over(&there));

    let list = ListSales {
        game: GameId(1),
        user: None,
        from_ms: None,
        until_ms: None,
        after: None,
        limit: 9,
        now_ms: START_MS,
    };
    assert_eq!(store.sales(&list), lines);
    let with = |change: &dyn Fn(&mut ListSales)| {
        let mut list = list.clone();
        change(&mut list);
        list
    };
    let page = with(&|list| list.limit = 2);
    assert_eq!(store.sales(&page), lines[..2]);
    let next = with(&|list| list.after = Some(lines[1].clone()));
    assert_eq!(store.sales(&next), lines[2..]);
    let own = with(&|list| list.user = Some(4));
    assert_eq!(store.sales(&own), lines[1..]);
    let day = with(&|list| {
        list.from_ms = Some(START_MS);
        list.until_ms = Some(START_MS + 2);
    });
    assert_eq!(store.sales(&day), lines[1..]);
    store.ask(given.request(Some(there.version))).unwrap();
    assert_eq!(store.sales(&list)[0], given);

    // Gone after two years, whether a write has removed them yet or not.
    let late = START_MS + 1 + SALES_KEPT_MS;
    let then = with(&|list| list.now_ms = late);
    assert_eq!(store.sales(&then), [given.clone(), lines[0].clone()]);
    let last = line(4, "e", Outcome::Given, late);
    store.ask(last.request(None)).unwrap();
    assert_eq!(store.sales(&list), [last, given, lines[0].clone()]);

    // The orders that are not done with are listed beside them.
    let paid = Order {
        paid: Some("9AB".to_owned()),
        ..order.clone()
    };
    for (id, order) in [(id(42, "x"), &paid), (id(4, "y"), &order)] {
        store.put(
            &id.key(),
            std::str::from_utf8(&order.write()).unwrap(),
            late,
        );
    }
    store.put(&id(4, "z").key(), "1", late);
    store.remove_at(&id(4, "z").key(), late).unwrap();
    let mut list = ListOrders {
        game: GameId(1),
        user: None,
        after: None,
        limit: 1,
        now_ms: late,
    };
    let mut orders = |list: &ListOrders| {
        let reply = store.ask(list.request()).unwrap();
        list.read(reply)
    };
    assert_eq!(orders(&list), [(id(4, "y"), order.clone())]);
    list.after = Some(id(4, "y"));
    assert_eq!(orders(&list), [(id(42, "x"), paid.clone())]);
    list.user = Some(4);
    assert_eq!(orders(&list), []);
    assert_eq!((order.stage(), paid.stage()), (Stage::Begun, Stage::Paid));
}
