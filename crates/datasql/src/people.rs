//! How what is kept of a game's players is read and written on SQL tables: the columns
//! `first_ms`, `last_ms`, `last_address` and `played_ms` of `users`, and the table `bans`.
//! The SQLite records and the Postgres records share it, and each keeps its own schema.

use placewright_roles::{
    Ban, Counted, FindPeople, ListBans, Network, NewBan, Person, UserAsk, UserId, UserRecord,
    UserReply,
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
    tables.rows(query).await?;
    Ok(Some(ban))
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
    one_ban(tables, query).await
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
