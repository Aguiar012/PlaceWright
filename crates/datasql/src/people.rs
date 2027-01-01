//! How what is kept of a game's players is read and written on SQL tables: the columns
//! `first_ms`, `last_ms`, `last_address` and `played_ms` of `users`, the table `bans`, and what
//! is left of users who were deleted: `deletions`, `erasures` and `kept_bans`. The SQLite records and the Postgres records share it, and each keeps its own schema.

use placewright_roles::{
    Ban, Counted, Credential, Erased, Erasure, FindPeople, GameId, KeptBan, ListBans, Network,
    NewBan, Person, UserAsk, UserId, UserRecord, UserReply, DELETION_KEPT_MS, MOST_DUE,
};

use crate::Query;

/// The user records of a database, on one connection.
#[allow(async_fn_in_trait)] // As `Tables`.
pub trait People {
    type Row;
    type Error;

    /// The function that says where in its first text its second is, or 0.
    const PLACE_OF: &'static str;
    /// The kinds of a user's credentials with commas between, as a subquery of `users`.
    const WAYS: &'static str;
    /// The column of a credential's or a session's user.
    const USER: &'static str;
    /// A credential's `id` as text in hex digits.
    const ID_IN_HEX: &'static str;
    /// What holds the rows a query reads until the transaction ends, where writing one row
    /// does not hold them all.
    const HOLD: &'static str;

    /// Every row a query gives.
    async fn rows(&mut self, query: Query) -> Result<Vec<Self::Row>, Self::Error>;

    fn number(row: &Self::Row, column: &str) -> Result<i64, Self::Error>;
    fn maybe_number(row: &Self::Row, column: &str) -> Result<Option<i64>, Self::Error>;
    fn text(row: &Self::Row, column: &str) -> Result<String, Self::Error>;
    fn maybe_text(row: &Self::Row, column: &str) -> Result<Option<String>, Self::Error>;
}

/// What is asked of the people, read: whether it only reads, and so needs no transaction.
pub fn only_reads(ask: &UserAsk) -> bool {
    matches!(
        ask,
        UserAsk::Barred { .. }
            | UserAsk::Bans(_)
            | UserAsk::Person(_)
            | UserAsk::People(_)
            | UserAsk::Count { .. }
            | UserAsk::Due { .. }
            | UserAsk::Deleted { .. }
    )
}

/// Does one thing asked of the people; `None` for what is asked of the logins, which each
/// store does itself. What does not [only read](only_reads) must be in a transaction.
pub async fn people<T: People>(
    tables: &mut T,
    ask: &UserAsk,
) -> Result<Option<UserReply>, T::Error> {
    Ok(Some(match ask {
        UserAsk::Ban(ban) => UserReply::Ban(make(tables, ban).await?),
        UserAsk::Lift { user, now_ms } => {
            let mut query = Query::new("DELETE FROM bans WHERE user_id = ");
            query.bind(user.0).push(" RETURNING *");
            let lifted = one_ban(tables, query).await?;
            UserReply::Ban(lifted.filter(|ban| ban.holds(*now_ms)))
        }
        UserAsk::Barred { user, from, now_ms } => {
            UserReply::Ban(barred(tables, *user, *from, *now_ms as i64).await?)
        }
        UserAsk::Bans(list) => UserReply::Bans(bans(tables, list).await?),
        UserAsk::Came { user, from, now_ms } => {
            let mut query = seen(*now_ms as i64);
            query.push(", last_address = COALESCE(");
            query.bind(from.map(|from| from.to_string()));
            query.push(", last_address) WHERE id = ").bind(user.0);
            tables.rows(query).await?;
            UserReply::Done
        }
        UserAsk::Played {
            user,
            now_ms,
            played_ms,
        } => {
            let mut query = seen(*now_ms as i64);
            query.push(", played_ms = played_ms + ");
            query.bind(*played_ms as i64);
            query.push(" WHERE id = ").bind(user.0);
            tables.rows(query).await?;
            UserReply::Done
        }
        UserAsk::Person(user) => {
            let mut query = every_person::<T>();
            query.push(" WHERE id = ").bind(user.0);
            UserReply::People(persons(tables, query).await?)
        }
        UserAsk::People(find) => UserReply::People(found(tables, find).await?),
        UserAsk::Count { since_ms } => UserReply::Counted(counted(tables, *since_ms as i64).await?),
        UserAsk::Delete { user, now_ms } => {
            UserReply::User(delete(tables, *user, *now_ms as i64).await?)
        }
        UserAsk::Due { game, now_ms } => {
            let mut query = every_erasure(*game);
            query.push(" WHERE passes IS NULL OR next_ms <= ");
            query.bind(*now_ms as i64);
            query.push(" ORDER BY asked_ms, deletions.user_id LIMIT ");
            query.bind(i64::from(MOST_DUE));
            UserReply::Erasures(erasures(tables, query).await?)
        }
        UserAsk::Deleted { game, limit } => {
            let mut query = every_erasure(*game);
            query.push(" ORDER BY asked_ms DESC, deletions.user_id DESC LIMIT ");
            query.bind(i64::from(*limit));
            UserReply::Erasures(erasures(tables, query).await?)
        }
        UserAsk::Erased(done) => {
            erased(tables, done).await?;
            UserReply::Done
        }
        _ => return Ok(None),
    }))
}

/// Starts the change of a user who is here at a time.
fn seen(now_ms: i64) -> Query {
    let mut query = Query::new("UPDATE users SET first_ms = CASE WHEN first_ms = 0 THEN ");
    query.bind(now_ms).push(" ELSE first_ms END, ");
    query.push("last_ms = CASE WHEN last_ms < ").bind(now_ms);
    query.push(" THEN ").bind(now_ms).push(" ELSE last_ms END");
    query
}

fn ban<T: People>(row: &T::Row) -> Result<Ban, T::Error> {
    let address = T::maybe_text(row, "address")?;
    Ok(Ban {
        user: UserId(T::number(row, "user_id")?),
        until_ms: T::maybe_number(row, "until_ms")?.map(|until| until as u64),
        told: T::text(row, "told")?,
        note: T::text(row, "note")?,
        made_ms: T::number(row, "made_ms")? as u64,
        address: address.and_then(|address| Network::parse(&address)),
    })
}

async fn one_ban<T: People>(tables: &mut T, query: Query) -> Result<Option<Ban>, T::Error> {
    let rows = tables.rows(query).await?;
    rows.first().map(ban::<T>).transpose()
}

async fn make<T: People>(tables: &mut T, new: &NewBan) -> Result<Option<Ban>, T::Error> {
    let mut over = Query::new("DELETE FROM bans WHERE until_ms <= ");
    over.bind(new.now_ms as i64);
    tables.rows(over).await?;
    let mut last = Query::new("SELECT last_address FROM users WHERE id = ");
    last.bind(new.user.0);
    let rows = tables.rows(last).await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let address = T::maybe_text(row, "last_address")?;
    let ban = new
        .clone()
        .made(address.and_then(|address| Network::parse(&address)));
    write_ban(tables, &ban).await?;
    Ok(Some(ban))
}

/// Writes a user's ban in place of any they have.
async fn write_ban<T: People>(tables: &mut T, ban: &Ban) -> Result<(), T::Error> {
    let mut query = Query::new(
        "INSERT INTO bans (user_id, until_ms, told, note, made_ms, address, address_until_ms)
         VALUES (",
    );
    query.bind(ban.user.0).push(", ");
    query.bind(ban.until_ms.map(|until| until as i64));
    query.push(", ").bind(ban.told.as_str());
    query.push(", ").bind(ban.note.as_str());
    query.push(", ").bind(ban.made_ms as i64).push(", ");
    query.bind(ban.address.map(|address| address.to_string()));
    query.push(", ");
    query.bind(ban.address_until_ms().map(|until| until as i64));
    query.push(
        ") ON CONFLICT (user_id) DO UPDATE SET
             until_ms = excluded.until_ms, told = excluded.told, note = excluded.note,
             made_ms = excluded.made_ms, address = excluded.address,
             address_until_ms = excluded.address_until_ms",
    );
    tables.rows(query).await.map(drop)
}

async fn barred<T: People>(
    tables: &mut T,
    user: UserId,
    from: Option<Network>,
    now_ms: i64,
) -> Result<Option<Ban>, T::Error> {
    let mut query = Query::new("SELECT * FROM bans WHERE (user_id = ");
    query.bind(user.0);
    query.push(" AND (until_ms IS NULL OR until_ms > ");
    query.bind(now_ms).push("))");
    if let Some(from) = from {
        query.push(" OR (address = ");
        query.bind(from.to_string().as_str());
        query.push(" AND address_until_ms > ");
        query.bind(now_ms).push(")");
    }
    // Their own first.
    query.push(" ORDER BY CASE WHEN user_id = ").bind(user.0);
    query.push(" THEN 0 ELSE 1 END, address_until_ms DESC LIMIT 1");
    if let Some(ban) = one_ban(tables, query).await? {
        return Ok(Some(ban));
    }
    let Some(from) = from else {
        return Ok(None);
    };
    let mut query = kept_bans();
    query.push(" WHERE address = ");
    query.bind(from.to_string().as_str());
    query.push(" AND address_until_ms > ").bind(now_ms);
    query.push(" ORDER BY address_until_ms DESC LIMIT 1");
    one_ban(tables, query).await
}

/// Starts a query of the bans of deleted users, as bans of nobody.
fn kept_bans() -> Query {
    Query::new(
        "SELECT CAST(0 AS bigint) AS user_id, until_ms, told, '' AS note, made_ms, address
         FROM kept_bans",
    )
}

/// Gives a user who is new with a credential the ban that was kept of it, if there is one.
/// Must be in the transaction that adds the user.
pub async fn come_back<T: People>(
    tables: &mut T,
    credential: &Credential,
    user: UserId,
) -> Result<(), T::Error> {
    let login = credential.trace();
    let mut query = kept_bans();
    query.push(" WHERE login = ").bind(login.as_str());
    let Some(ban) = one_ban(tables, query).await? else {
        return Ok(());
    };
    write_ban(tables, &KeptBan::of_ban(&ban).of(user)).await?;
    let mut query = Query::new("DELETE FROM kept_bans WHERE login = ");
    query.bind(login.as_str());
    tables.rows(query).await.map(drop)
}

async fn delete<T: People>(
    tables: &mut T,
    user: UserId,
    now_ms: i64,
) -> Result<Option<UserRecord>, T::Error> {
    let about = |sql: &str| {
        let mut query = Query::new(sql);
        query.push(" = ").bind(user.0);
        query
    };
    let mut held = about("SELECT name, display_name FROM users WHERE id");
    held.push(T::HOLD);
    let rows = tables.rows(held).await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let was = record::<T>(row, user)?;
    let mut over = Query::new("DELETE FROM kept_bans WHERE until_ms <= ");
    over.bind(now_ms);
    tables.rows(over).await?;
    let mut ban = about("DELETE FROM bans WHERE user_id");
    ban.push(" RETURNING *");
    let ban = one_ban(tables, ban).await?;
    let mut removed = about(&format!("DELETE FROM credentials WHERE {}", T::USER));
    removed.push(" RETURNING kind, ").push(T::ID_IN_HEX);
    removed.push(" AS hex_id");
    for row in tables.rows(removed).await? {
        let kind = T::text(&row, "kind")?;
        let id = placewright_roles::hex::decode(&T::text(&row, "hex_id")?).unwrap_or_default();
        if kind == "email" {
            let mut query = Query::new("DELETE FROM passwords WHERE email = ");
            query.bind(&*String::from_utf8_lossy(&id));
            tables.rows(query).await?;
        }
        if let Some(ban) = ban.as_ref().filter(|ban| ban.holds(now_ms as u64)) {
            keep_ban(tables, &Credential::trace_of(&kind, &id), ban).await?;
        }
    }
    for query in [
        about(&format!("DELETE FROM sessions WHERE {}", T::USER)),
        about("DELETE FROM users WHERE id"),
    ] {
        tables.rows(query).await?;
    }
    let mut query = Query::new("INSERT INTO deletions (user_id, asked_ms) VALUES (");
    query.bind(user.0).push(", ").bind(now_ms).push(")");
    tables.rows(query).await?;
    Ok(Some(was))
}

async fn keep_ban<T: People>(tables: &mut T, login: &str, ban: &Ban) -> Result<(), T::Error> {
    let mut query = Query::new(
        "INSERT INTO kept_bans (login, until_ms, told, made_ms, address, address_until_ms)
         VALUES (",
    );
    query.bind(login).push(", ");
    query.bind(ban.until_ms.map(|until| until as i64));
    query.push(", ").bind(ban.told.as_str());
    query.push(", ").bind(ban.made_ms as i64).push(", ");
    query.bind(ban.address.map(|address| address.to_string()));
    query.push(", ");
    query.bind(ban.address_until_ms().map(|until| until as i64));
    // One is there only if this login was banned and came back unseen; the last ban counts.
    query.push(
        ") ON CONFLICT (login) DO UPDATE SET
             until_ms = excluded.until_ms, told = excluded.told, made_ms = excluded.made_ms,
             address = excluded.address, address_until_ms = excluded.address_until_ms",
    );
    tables.rows(query).await.map(drop)
}

/// Starts a query of how far a game is with each deleted user.
fn every_erasure(game: GameId) -> Query {
    let mut query = Query::new(
        "SELECT deletions.user_id AS user_id, asked_ms, passes, next_ms, entries_left
         FROM deletions LEFT JOIN erasures
         ON erasures.user_id = deletions.user_id AND erasures.game = ",
    );
    query.bind(game.0 as i64);
    query
}

async fn erasures<T: People>(tables: &mut T, query: Query) -> Result<Vec<Erasure>, T::Error> {
    let rows = tables.rows(query).await?;
    rows.iter()
        .map(|row| {
            let passes = T::maybe_number(row, "passes")?;
            let next_ms = T::maybe_number(row, "next_ms")?;
            Ok(Erasure {
                user: UserId(T::number(row, "user_id")?),
                asked_ms: T::number(row, "asked_ms")? as u64,
                passes: passes.unwrap_or(0) as u32,
                next_ms: match passes {
                    Some(_) => next_ms.map(|next| next as u64),
                    None => Some(0),
                },
                left: T::maybe_number(row, "entries_left")?.unwrap_or(0) as u64,
            })
        })
        .collect()
}

async fn erased<T: People>(tables: &mut T, done: &Erased) -> Result<(), T::Error> {
    let (game, now_ms) = (done.game.0 as i64, done.now_ms as i64);
    // Only of a user that is known to be deleted: another may have dropped the note.
    let mut query = Query::new(
        "INSERT INTO erasures (user_id, game, passes, next_ms, entries_left) SELECT user_id, ",
    );
    query.bind(game).push(", ");
    query.bind(i64::from(done.passes)).push(", ");
    query.bind(done.next_ms.map(|next| next as i64)).push(", ");
    query.bind(done.left as i64);
    query
        .push(" FROM deletions WHERE user_id = ")
        .bind(done.user.0);
    query.push(
        " ON CONFLICT (user_id, game) DO UPDATE SET passes = excluded.passes,
             next_ms = excluded.next_ms, entries_left = excluded.entries_left",
    );
    tables.rows(query).await?;
    let mut old = Query::new("DELETE FROM deletions WHERE asked_ms <= ");
    old.bind(done.now_ms.saturating_sub(DELETION_KEPT_MS) as i64);
    old.push(" AND user_id IN (SELECT user_id FROM erasures WHERE next_ms IS NULL AND game = ");
    old.bind(game).push(")");
    tables.rows(old).await?;
    tables
        .rows(Query::new(
            "DELETE FROM erasures WHERE user_id NOT IN (SELECT user_id FROM deletions)",
        ))
        .await?;
    let mut over = Query::new("DELETE FROM kept_bans WHERE until_ms <= ");
    over.bind(now_ms);
    tables.rows(over).await?;
    let mut elsewhere = Query::new(
        "UPDATE kept_bans SET address = NULL, address_until_ms = NULL WHERE address_until_ms <= ",
    );
    elsewhere.bind(now_ms);
    tables.rows(elsewhere).await.map(drop)
}

async fn bans<T: People>(
    tables: &mut T,
    list: &ListBans,
) -> Result<Vec<(UserRecord, Ban)>, T::Error> {
    let mut query = Query::new(
        "SELECT bans.*, users.name, users.display_name FROM bans
         JOIN users ON users.id = bans.user_id WHERE (until_ms IS NULL OR until_ms > ",
    );
    query.bind(list.now_ms as i64).push(")");
    if let Some((made_ms, user)) = list.after {
        query.push(" AND (made_ms, user_id) < (");
        query.bind(made_ms as i64).push(", ").bind(user.0).push(")");
    }
    query.push(" ORDER BY made_ms DESC, user_id DESC LIMIT ");
    query.bind(i64::from(list.limit));
    let rows = tables.rows(query).await?;
    rows.iter()
        .map(|row| {
            let ban = ban::<T>(row)?;
            Ok((record::<T>(row, ban.user)?, ban))
        })
        .collect()
}

fn record<T: People>(row: &T::Row, user: UserId) -> Result<UserRecord, T::Error> {
    Ok(UserRecord {
        user,
        name: T::text(row, "name")?,
        display_name: T::text(row, "display_name")?,
    })
}

fn every_person<T: People>() -> Query {
    let mut query =
        Query::new("SELECT id, name, display_name, first_ms, last_ms, last_address, played_ms, ");
    query.push(T::WAYS).push(" AS ways FROM users");
    query
}

async fn persons<T: People>(tables: &mut T, query: Query) -> Result<Vec<Person>, T::Error> {
    let rows = tables.rows(query).await?;
    rows.iter()
        .map(|row| {
            // None is kept as 0.
            let time = |column| {
                let at = T::number(row, column)? as u64;
                Ok((at > 0).then_some(at))
            };
            let ways = T::maybe_text(row, "ways")?.unwrap_or_default();
            let mut ways: Vec<_> = ways.split(',').map(str::to_owned).collect();
            ways.retain(|way| !way.is_empty());
            ways.sort();
            let address = T::maybe_text(row, "last_address")?;
            Ok(Person {
                user: record::<T>(row, UserId(T::number(row, "id")?))?,
                first_ms: time("first_ms")?,
                last_ms: time("last_ms")?,
                address: address.and_then(|address| Network::parse(&address)),
                ways,
                played_ms: T::number(row, "played_ms")? as u64,
            })
        })
        .collect()
}

async fn counted<T: People>(tables: &mut T, since_ms: i64) -> Result<Counted, T::Error> {
    // No time is kept as 0, and is of nobody who was here.
    let since_ms = since_ms.max(1);
    let mut query = Query::new("SELECT count(*) AS every, count(CASE WHEN last_ms >= ");
    query.bind(since_ms);
    query.push(" THEN 1 END) AS here, count(CASE WHEN first_ms >= ");
    query
        .bind(since_ms)
        .push(" THEN 1 END) AS new_ones FROM users");
    let rows = tables.rows(query).await?;
    let Some(row) = rows.first() else {
        return Ok(Counted::default());
    };
    Ok(Counted {
        all: T::number(row, "every")? as u64,
        here: T::number(row, "here")? as u64,
        new: T::number(row, "new_ones")? as u64,
    })
}

async fn found<T: People>(tables: &mut T, find: &FindPeople) -> Result<Vec<Person>, T::Error> {
    let mut query = every_person::<T>();
    query.push(" WHERE true");
    if !find.text.is_empty() {
        // No name holds a zero, and Postgres takes no text that does.
        let text = find.text.replace('\0', "\u{fffd}");
        query.push(" AND (");
        for column in ["name", "display_name"] {
            query.push(T::PLACE_OF).push("(lower(").push(column);
            query.push("), lower(").bind(text.as_str());
            query.push(")) > 0 OR ");
        }
        query.push("id = ").bind(find.id()).push(")");
    }
    if let Some((last_ms, user)) = find.after {
        query.push(" AND (last_ms, id) < (");
        query.bind(last_ms as i64).push(", ").bind(user.0).push(")");
    }
    query.push(" ORDER BY last_ms DESC, id DESC LIMIT ");
    query.bind(i64::from(find.limit));
    persons(tables, query).await
}
