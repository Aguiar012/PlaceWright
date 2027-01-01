//! The data store that lives in memory.

use std::collections::BTreeMap;

use super::data::{
    is_engines, kept_until, DataError, DataKey, DataReply, DataRequest, DataResult, DataStore,
    Entry, FoundKey, Info, ListKeys, ListKeysOf, ListStores, ListVersions, RequestId, Sorted,
    StoreInfo, Version, VersionInfo, Write, KEPT_MS,
};
use crate::purchases::sales::{SALES, SALES_KEPT_MS};
use crate::GameId;

/// One write or removal of a key.
#[derive(Clone, Debug)]
struct Kept {
    version: Version,
    /// Nothing for a removal.
    value: Option<Vec<u8>>,
    info: Info,
    rank: Option<i64>,
    /// When a later version took its place, for one that was the latest once.
    replaced_ms: Option<u64>,
}

impl Kept {
    fn entry(&self) -> Option<Entry> {
        Some(Entry {
            value: self.value.clone()?,
            version: self.version,
            info: self.info.clone(),
        })
    }

    /// Whether it can still be read: a version that was replaced and a removal go in
    /// the end.
    fn readable(&self, now_ms: u64) -> bool {
        let gone_ms = match self.replaced_ms {
            None if self.value.is_none() => self.info.updated_ms,
            None => return true,
            Some(replaced) => replaced,
        };
        gone_ms.saturating_add(KEPT_MS) > now_ms
    }
}

/// What is kept under a key.
#[derive(Debug, Default)]
struct Record {
    latest: Option<Kept>,
    /// The versions before the latest, oldest first.
    older: Vec<Kept>,
}

impl Record {
    fn versions(&self) -> impl DoubleEndedIterator<Item = &Kept> {
        self.older.iter().chain(&self.latest)
    }

    fn current(&self) -> Option<Entry> {
        self.latest.as_ref().and_then(Kept::entry)
    }
}

/// A store that lives in memory and is gone when it is dropped. A request is
/// carried out by the next [`poll`](DataStore::poll), never as it is made, so code
/// written against this store cannot come to need an answer at once.
#[derive(Debug, Default)]
pub struct MemoryDataStore {
    records: BTreeMap<DataKey, Record>,
    /// The last version given out, to any key.
    last_version: u64,
    /// The last request id given out.
    last_request: u64,
    /// The requests no poll has carried out yet, oldest first.
    queued: Vec<(RequestId, DataRequest)>,
}

impl MemoryDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a version in front of what a key held.
    fn put(&mut self, key: DataKey, value: Option<Vec<u8>>, write: Write) -> (Version, Info) {
        self.last_version += 1;
        let version = Version(self.last_version);
        let always = value.is_none() || write.keep;
        let ordered = key.ordered;
        let now_ms = write.now_ms;
        if key.store == SALES {
            let since = now_ms.saturating_sub(SALES_KEPT_MS) as i64;
            self.records.retain(|old, record| {
                let rank = record.latest.as_ref().and_then(|latest| latest.rank);
                old.game != key.game || old.store != SALES || rank > Some(since)
            });
        }
        let record = self.records.entry(key).or_default();
        let before = record.latest.take();
        let info = Info {
            user_ids: write.user_ids,
            metadata: write.metadata,
            created_ms: match &before {
                Some(before) if before.value.is_some() => before.info.created_ms,
                _ => now_ms,
            },
            updated_ms: now_ms,
        };
        if let Some(mut before) = before {
            let always = always || before.value.is_none();
            if kept_until(ordered, always, before.info.updated_ms, now_ms).is_some() {
                before.replaced_ms = Some(now_ms);
                record.older.push(before);
            }
        }
        record.older.retain(|old| old.readable(now_ms));
        record.latest = Some(Kept {
            version,
            value,
            info: info.clone(),
            rank: write.rank,
            replaced_ms: None,
        });
        (version, info)
    }

    fn current(&self, key: &DataKey) -> Option<Entry> {
        self.records.get(key).and_then(Record::current)
    }

    fn remove(&mut self, key: DataKey, now_ms: u64) -> Option<Entry> {
        let current = self.current(&key)?;
        if key.ordered {
            self.records.remove(&key);
        } else {
            self.put(key, None, Write::new([], now_ms));
        }
        Some(current)
    }

    fn remove_version(&mut self, key: &DataKey, version: Version) -> Option<Entry> {
        let record = self.records.get_mut(key)?;
        let removed = match &record.latest {
            Some(latest) if latest.version == version => record.latest.take(),
            _ => {
                let at = record.older.iter().position(|v| v.version == version)?;
                Some(record.older.remove(at))
            }
        };
        if record.latest.is_none() && record.older.is_empty() {
            self.records.remove(key);
        }
        removed.and_then(|removed| removed.entry())
    }

    fn versions(&self, list: &ListVersions) -> Vec<VersionInfo> {
        let Some(record) = self.records.get(&list.key) else {
            return Vec::new();
        };
        let mut found: Vec<VersionInfo> = record
            .versions()
            .filter(|kept| {
                let at = kept.info.updated_ms;
                kept.readable(list.now_ms)
                    && list.from_ms.is_none_or(|from| at >= from)
                    && list.to_ms.is_none_or(|to| at <= to)
                    && list.after.is_none_or(|after| match list.ascending {
                        true => kept.version > after,
                        false => kept.version < after,
                    })
            })
            .map(|kept| VersionInfo {
                version: kept.version,
                created_ms: kept.info.updated_ms,
                deleted: kept.value.is_none(),
            })
            .collect();
        if !list.ascending {
            found.reverse();
        }
        found.truncate(list.limit as usize);
        found
    }

    /// The records of a game's stores, ordered or standard, that hold something to list.
    fn listed(
        &self,
        game: GameId,
        ordered: bool,
        now_ms: u64,
    ) -> impl Iterator<Item = (&DataKey, &Kept)> {
        self.records
            .iter()
            .filter(move |(key, _)| key.game == game && key.ordered == ordered)
            .filter_map(|(key, record)| Some((key, record.latest.as_ref()?)))
            .filter(move |(_, latest)| latest.readable(now_ms))
    }

    fn keys(&self, list: &ListKeys) -> Vec<(String, &Kept)> {
        let mut found: Vec<_> = self
            .listed(list.game, list.ordered, list.now_ms)
            .filter(|(key, latest)| {
                key.store == list.store
                    && list.scope.as_ref().is_none_or(|scope| *scope == key.scope)
                    && !(list.exclude_deleted && latest.value.is_none())
            })
            .map(|(key, latest)| match list.scope {
                Some(_) => (key.key.clone(), latest),
                None => (format!("{}/{}", key.scope, key.key), latest),
            })
            .filter(|(path, _)| {
                path.starts_with(&list.prefix)
                    && list.after.as_ref().is_none_or(|after| path > after)
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.truncate(list.limit as usize);
        found
    }

    fn keys_of(&self, list: &ListKeysOf) -> Vec<FoundKey> {
        let about = |key: &DataKey, latest: &Kept| {
            latest.info.user_ids.contains(&list.user) || list.is_in(&key.key)
        };
        // The map has them in the order they are listed in.
        [false, true]
            .into_iter()
            .flat_map(|ordered| self.listed(list.game, ordered, list.now_ms))
            .filter(|(key, latest)| !is_engines(&key.store) && about(key, latest))
            .filter(|(key, _)| list.after.as_ref().is_none_or(|after| *key > after))
            .take(list.limit as usize)
            .map(|(key, latest)| FoundKey {
                key: key.clone(),
                updated_ms: latest.info.updated_ms,
                deleted: latest.value.is_none(),
            })
            .collect()
    }

    fn stores(&self, list: &ListStores) -> Vec<StoreInfo> {
        let mut found: BTreeMap<&str, StoreInfo> = BTreeMap::new();
        for (key, latest) in self.listed(list.game, list.ordered, list.now_ms) {
            let after = list.after.as_ref().is_none_or(|after| key.store > *after);
            if !after || !key.store.starts_with(&list.prefix) || is_engines(&key.store) {
                continue;
            }
            let info = found.entry(&key.store).or_insert_with(|| StoreInfo {
                name: key.store.clone(),
                created_ms: u64::MAX,
                updated_ms: 0,
            });
            info.created_ms = info.created_ms.min(latest.info.created_ms);
            info.updated_ms = info.updated_ms.max(latest.info.updated_ms);
        }
        found.into_values().take(list.limit as usize).collect()
    }

    fn sorted(&self, list: &Sorted) -> Vec<(i64, String, &Kept)> {
        let mut found: Vec<_> = self
            .records
            .iter()
            .filter(|(key, _)| {
                key.ordered
                    && key.game == list.game
                    && key.store == list.store
                    && key.scope == list.scope
                    && key.key.starts_with(&list.prefix)
            })
            .filter_map(|(key, record)| {
                let latest = record.latest.as_ref()?;
                Some((latest.rank?, key.key.clone(), latest))
            })
            .filter(|at| {
                let place = (at.0, &at.1);
                list.min.is_none_or(|min| at.0 >= min)
                    && list.max.is_none_or(|max| at.0 <= max)
                    && list
                        .after
                        .as_ref()
                        .is_none_or(|after| match list.ascending {
                            true => place > (after.0, &after.1),
                            false => place < (after.0, &after.1),
                        })
            })
            .collect();
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        if !list.ascending {
            found.reverse();
        }
        found.truncate(list.limit as usize);
        found
    }

    fn carry_out(&mut self, request: DataRequest) -> DataResult {
        Ok(match request {
            DataRequest::Get(key) => DataReply::Got(self.current(&key)),
            DataRequest::Set(key, mut write) => {
                let value = std::mem::take(&mut write.value);
                let (version, info) = self.put(key, Some(value), write);
                DataReply::Stored(version, info)
            }
            DataRequest::Remove { key, now_ms } => DataReply::Removed(self.remove(key, now_ms)),
            DataRequest::WriteIf {
                key,
                expected,
                mut write,
            } => {
                let current = self.current(&key);
                if current.as_ref().map(|entry| entry.version) != expected {
                    return Err(DataError::Conflict(current));
                }
                let value = std::mem::take(&mut write.value);
                let (version, info) = self.put(key, Some(value), write);
                DataReply::Stored(version, info)
            }
            DataRequest::GetVersion {
                key,
                version,
                now_ms,
            } => DataReply::Got(self.records.get(&key).and_then(|record| {
                let mut versions = record.versions();
                let kept = versions.find(|kept| kept.version == version)?;
                kept.readable(now_ms).then(|| kept.entry()).flatten()
            })),
            DataRequest::GetVersionAt { key, at_ms, now_ms } => {
                DataReply::Got(self.records.get(&key).and_then(|record| {
                    let mut versions = record.versions().rev();
                    let kept = versions.find(|kept| kept.info.updated_ms <= at_ms)?;
                    let was_latest = kept.replaced_ms.is_none_or(|replaced| replaced > at_ms);
                    (was_latest && kept.readable(now_ms))
                        .then(|| kept.entry())
                        .flatten()
                }))
            }
            DataRequest::RemoveVersion { key, version } => {
                DataReply::Removed(self.remove_version(&key, version))
            }
            DataRequest::ListVersions(list) => DataReply::Versions(self.versions(&list)),
            DataRequest::ListKeys(list) => {
                let keys = self.keys(&list).into_iter();
                DataReply::Keys(keys.map(|(path, _)| path).collect())
            }
            DataRequest::ListEntries(mut list) => {
                list.exclude_deleted = true;
                let keys = self.keys(&list).into_iter();
                let entries = keys.filter_map(|(path, kept)| Some((path, kept.entry()?)));
                DataReply::Entries(entries.collect())
            }
            DataRequest::ListStores(list) => DataReply::Stores(self.stores(&list)),
            DataRequest::Sorted(list) => {
                let keys = self.sorted(&list).into_iter();
                DataReply::Sorted(keys.map(|(rank, key, _)| (key, rank)).collect())
            }
            DataRequest::SortedEntries(list) => {
                let keys = self.sorted(&list).into_iter();
                let entries = keys.filter_map(|(_, key, kept)| Some((key, kept.entry()?)));
                DataReply::Entries(entries.collect())
            }
            DataRequest::ListKeysOf(list) => DataReply::Found(self.keys_of(&list)),
            DataRequest::Forget(forget) => {
                let before = self.records.len();
                self.records.retain(|key, _| !forget.takes(key));
                DataReply::Forgotten((before - self.records.len()) as u64)
            }
            DataRequest::ForgetUser { game, user } => {
                let only = |kept: &Kept| kept.info.user_ids == [user];
                let before = self.records.len();
                self.records.retain(|key, record| {
                    if key.game != game || is_engines(&key.store) {
                        return true;
                    }
                    let had = record.older.len();
                    record.older.retain(|old| !only(old));
                    match &record.latest {
                        Some(latest) if latest.value.is_none() => record.older.len() == had,
                        Some(latest) => !only(latest),
                        None => !record.older.is_empty(),
                    }
                });
                DataReply::Forgotten((before - self.records.len()) as u64)
            }
        })
    }
}

impl DataStore for MemoryDataStore {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.queued.push((id, request));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        std::mem::take(&mut self.queued)
            .into_iter()
            .map(|(id, request)| (id, self.carry_out(request)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{DataRequest, DataStore, MemoryDataStore, Write};
    use crate::conformance::key;

    crate::data_store_conformance!(MemoryDataStore::new());

    #[test]
    fn a_request_is_not_carried_out_as_it_is_made() {
        let mut store = MemoryDataStore::new();
        store.request(DataRequest::Set(key(1), Write::new(*b"5", 1)));
        assert!(store.records.is_empty());
        assert_eq!(store.poll().len(), 1);
        assert_eq!(store.records.len(), 1);
    }
}
