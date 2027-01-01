//! What every store of user records must do.

use crate::{
    Ban, Counted, Credential, Erased, FindPeople, GameId, GuestPublicKey, ListBans, Network,
    NewBan, Person, UserAsk, UserId, UserRecord, UserRecords, UserReply, ADDRESS_BAN_MS,
    DELETION_KEPT_MS, KEPT_BAN_NOTE,
};

fn user(records: &mut dyn UserRecords, ask: UserAsk) -> Option<UserRecord> {
    match records.ask(ask).unwrap() {
        UserReply::User(user) => user,
        _ => panic!("a user was asked for"),
    }
}

/// The checks of a store with no users yet that may be used for nothing after.
pub fn user_records(records: &mut dyn UserRecords) {
    // A guest is named for its id; an account by its provider, or for its id.
    let guest = records
        .user_for(&Credential::GuestKey(GuestPublicKey([7; 32])))
        .unwrap();
    assert_eq!(guest.name, format!("Guest{}", guest.user));
    let steam = Credential::Steam("76561190000000001".to_owned());
    let unnamed = records.user_for(&steam).unwrap();
    assert_eq!(unnamed.name, format!("Player{}", unnamed.user));
    let named = records.user_named(&steam, Some("Ada ✦")).unwrap();
    assert_eq!((named.user, named.name.as_str()), (unnamed.user, "Ada ✦"));
    assert_eq!(named.display_name, "Ada ✦");
    // A name that could not be fetched leaves the one there was.
    assert_eq!(records.user_for(&steam).unwrap(), named);
    // The same text is another user as another provider's.
    let google = Credential::Google("76561190000000001".to_owned());
    let google = records.user_named(&google, Some("Ada ✦")).unwrap();
    assert_ne!(google.user, named.user);

    // An email is registered once, and its password's hash read back.
    let register = |hash: &str| UserAsk::Register {
        email: "ada@example.com".to_owned(),
        hash: hash.to_owned(),
        name: "Ada".to_owned(),
    };
    let password = || UserAsk::Password {
        email: "ada@example.com".to_owned(),
    };
    assert_eq!(user(records, password()), None);
    let ada = user(records, register("first")).unwrap();
    assert_eq!(ada.name, "Ada");
    assert_eq!(user(records, register("second")), None);
    let kept = records.ask(password()).unwrap();
    assert!(kept == UserReply::Password(ada.clone(), "first".to_owned()));

    // A session lasts until it runs out, longer each time it is used, or is ended.
    let keep = |records: &mut dyn UserRecords, session: u8, now_ms, expires_ms| {
        let kept = records.ask(UserAsk::Keep {
            session: [session; 32],
            user: ada.user,
            now_ms,
            expires_ms,
        });
        assert!(kept == Ok(UserReply::Done));
    };
    let renew = |session: u8, now_ms, expires_ms| UserAsk::Renew {
        session: [session; 32],
        now_ms,
        expires_ms,
    };
    keep(records, 1, 0, 100);
    keep(records, 2, 0, 100);
    assert_eq!(user(records, renew(1, 99, 199)), Some(ada.clone()));
    assert_eq!(user(records, renew(2, 100, 200)), None);
    assert_eq!(user(records, renew(3, 0, 200)), None);
    assert_eq!(user(records, renew(1, 150, 300)), Some(ada.clone()));
    // Keeping another drops those that have run out, and no other.
    keep(records, 3, 200, 400);
    assert_eq!(user(records, renew(2, 50, 500)), None);
    assert_eq!(user(records, renew(1, 200, 300)), Some(ada.clone()));
    for _ in 0..2 {
        assert!(records.ask(UserAsk::End { session: [1; 32] }) == Ok(UserReply::Done));
        assert_eq!(user(records, renew(1, 200, 300)), None);
    }
    assert_eq!(user(records, renew(3, 200, 300)), Some(ada.clone()));
    people(records, &guest, &named, &ada);
    bans(records, &guest, &named, &ada);
    deletion(records, &guest, &named, &ada);
}

const NOW: u64 = 1_000_000;

/// What is kept of each user's visits, and finding them by it.
fn people(records: &mut dyn UserRecords, guest: &UserRecord, steam: &UserRecord, ada: &UserRecord) {
    let seen = |records: &mut dyn UserRecords, user: &UserRecord| {
        records.person(user.user).unwrap().unwrap()
    };
    let never = seen(records, guest);
    assert_eq!(
        never,
        Person {
            user: guest.clone(),
            first_ms: None,
            last_ms: None,
            address: None,
            ways: vec!["guest-key".to_owned()],
            played_ms: 0,
        }
    );
    assert_eq!(records.person(UserId(1 << 40)).unwrap(), None);
    let came = |user: &UserRecord, from: Option<&str>, now_ms| UserAsk::Came {
        user: user.user,
        from: from.and_then(Network::parse),
        now_ms,
    };
    let played = |user: &UserRecord, now_ms, played_ms| UserAsk::Played {
        user: user.user,
        now_ms,
        played_ms,
    };
    for ask in [
        came(guest, Some("192.0.2.1"), NOW),
        played(guest, NOW + 40, 40),
        // From where is not always known.
        came(guest, None, NOW + 50),
        played(guest, NOW + 55, 5),
        // By a clock that is behind.
        played(guest, NOW - 9, 1),
        came(steam, Some("2001:db8::5"), NOW + 60),
        came(ada, Some("192.0.2.1"), NOW + 60),
        // Nobody.
        came(
            &UserRecord {
                user: UserId(1 << 40),
                ..ada.clone()
            },
            None,
            NOW,
        ),
    ] {
        // Whoever asks after this waits for it, though it is not waited for itself.
        records.note(ask);
    }
    let of = seen(records, guest);
    assert_eq!((of.first_ms, of.last_ms), (Some(NOW), Some(NOW + 55)));
    assert_eq!(
        (of.address, of.played_ms),
        (Network::parse("192.0.2.1"), 46)
    );
    assert_eq!(
        seen(records, steam).address,
        Network::parse("2001:db8::/64")
    );
    // How they log in, and never with what.
    let of = seen(records, ada);
    assert_eq!(of.ways, ["email"]);
    assert!(!format!("{of:?}").contains('@'));

    // All four of them, three of whom were here.
    let count = |records: &mut dyn UserRecords, since| {
        let Counted { all, here, new } = records.count(since).unwrap();
        (all, here, new)
    };
    assert_eq!(count(records, 0), (4, 3, 3));
    assert_eq!(count(records, NOW + 55), (4, 3, 2));
    assert_eq!(count(records, u64::MAX >> 1), (4, 0, 0));

    let mut find = |text: &str, after: Option<&Person>, limit| {
        let text = text.to_owned();
        let after = after.map(Person::place);
        records.people(FindPeople { text, after, limit }).unwrap()
    };
    let ids = |found: &[Person]| found.iter().map(|one| one.user.user).collect::<Vec<_>>();
    // The last seen first, and those never seen last.
    let all = find("", None, 9);
    assert_eq!(all.len(), 4);
    assert_eq!(ids(&all[..3]), [ada.user, steam.user, guest.user]);
    assert_eq!(all[3].last_ms, None);
    let first = find("", None, 2);
    assert_eq!(first, all[..2]);
    assert_eq!(find("", first.last(), 9), all[2..]);
    assert_eq!(find("", all.last(), 9), []);
    // By a part of the name, in capitals or not, as plain text.
    assert_eq!(ids(&find("aDa", None, 9))[..2], [ada.user, steam.user]);
    assert_eq!(ids(&find("ada", first.last(), 9)), [all[3].user.user]);
    assert_eq!(find("%", None, 9), []);
    assert_eq!(find("a\0", None, 9), []);
    // By id, whoever's name that is not in.
    let id = ada.user.to_string();
    assert!(ids(&find(&id, None, 9)).contains(&ada.user));
}

/// Who is kept out, and until when.
fn bans(records: &mut dyn UserRecords, guest: &UserRecord, steam: &UserRecord, ada: &UserRecord) {
    let new = |user: &UserRecord, until_ms, address, now_ms| NewBan {
        user: user.user,
        until_ms,
        told: format!("Goodbye ✦ {}", user.name),
        note: "it's\nthe third time".to_owned(),
        address,
        now_ms,
    };
    let list = |after: Option<&Ban>, limit, now_ms| ListBans {
        after: after.map(|ban| (ban.made_ms, ban.user)),
        limit,
        now_ms,
    };
    assert_eq!(records.barred(guest.user, None, NOW).unwrap(), None);
    assert_eq!(records.bans(list(None, 9, NOW)).unwrap(), []);
    assert_eq!(records.lift(guest.user, NOW).unwrap(), None);
    let nobody = UserRecord {
        user: UserId(1 << 40),
        ..ada.clone()
    };
    assert_eq!(records.ban(new(&nobody, None, false, NOW)).unwrap(), None);
    assert!(records.ban(new(guest, Some(NOW), false, NOW)).is_err());

    // Until its time, to the millisecond.
    let asked = new(guest, Some(NOW + 10), false, NOW);
    let ban = records.ban(asked.clone()).unwrap().unwrap();
    assert_eq!(ban, asked.made(None));
    let mut holds = |user: &UserRecord, now| records.barred(user.user, None, now).unwrap();
    assert_eq!(holds(guest, NOW + 9), Some(ban));
    assert_eq!(holds(guest, NOW + 10), None);
    assert_eq!(holds(ada, NOW), None);
    // Another takes its place, and has no end until it is lifted.
    let ban = records.ban(new(guest, None, false, NOW + 1)).unwrap();
    assert_eq!(
        records.barred(guest.user, None, u64::MAX >> 1).unwrap(),
        ban
    );
    assert_eq!(records.lift(guest.user, NOW + 2).unwrap(), ban);
    assert_eq!(records.barred(guest.user, None, NOW + 2).unwrap(), None);
    assert_eq!(records.lift(guest.user, NOW + 2).unwrap(), None);

    // One for an address is for everyone there, for 30 days at most.
    let home = Network::parse("192.0.2.1");
    let ban = records.ban(new(guest, None, true, NOW)).unwrap().unwrap();
    assert_eq!(ban.address, home);
    let until = NOW + ADDRESS_BAN_MS;
    assert_eq!(ban.address_until_ms(), Some(until));
    let mut barred = |user: &UserRecord, from, now| records.barred(user.user, from, now).unwrap();
    assert_eq!(barred(ada, home, until - 1), Some(ban.clone()));
    assert_eq!(barred(ada, home, until), None);
    assert_eq!(barred(ada, None, NOW), None);
    assert_eq!(barred(ada, Network::parse("192.0.2.2"), NOW), None);
    assert_eq!(barred(guest, None, until), Some(ban.clone()));
    // A user's own is what they are told of.
    let own = records.ban(new(ada, Some(NOW + 9), false, NOW)).unwrap();
    assert_eq!(records.barred(ada.user, home, NOW).unwrap(), own);
    let others = records.barred(ada.user, home, NOW + 9).unwrap().unwrap();
    assert_eq!(others, ban);
    assert_eq!(
        others.barred(ada.user, NOW + 9).left_ms,
        Some(ADDRESS_BAN_MS - 9)
    );
    assert_eq!(others.barred(guest.user, NOW).left_ms, None);

    // Those that hold are listed with their users, the newest first.
    records.ban(new(steam, None, true, NOW + 1)).unwrap();
    let mut listed = |after: Option<&Ban>, limit, now_ms| {
        let found = records.bans(list(after, limit, now_ms)).unwrap();
        assert!(found.iter().all(|(user, ban)| user.user == ban.user));
        found
    };
    let all = listed(None, 9, NOW + 2);
    let users: Vec<_> = all.iter().map(|(user, _)| user.clone()).collect();
    assert_eq!(users, [steam.clone(), ada.clone(), guest.clone()]);
    assert_eq!(all[2].1, ban);
    assert_eq!(listed(None, 1, NOW + 2), all[..1]);
    assert_eq!(listed(Some(&all[0].1), 9, NOW + 2), all[1..]);
    assert_eq!(listed(None, 9, NOW + 9).len(), 2);
}

/// Users who are deleted, what is left of them, and their coming back. The guest and the
/// Steam user are banned for ever with their addresses, and the one with the email was.
fn deletion(
    records: &mut dyn UserRecords,
    guest: &UserRecord,
    steam: &UserRecord,
    ada: &UserRecord,
) {
    let (one, other) = (GameId(1), GameId(u64::MAX));
    let session = |since_ms| UserAsk::Fresh {
        session: [9; 32],
        since_ms,
        now_ms: NOW + 50,
    };
    let keep = |user: &UserRecord, session: u8| UserAsk::Keep {
        session: [session; 32],
        user: user.user,
        now_ms: NOW + 20,
        expires_ms: NOW + 1000,
    };
    // A login is fresh by when it was made, not by when it was used.
    assert!(records.ask(keep(ada, 9)) == Ok(UserReply::Done));
    let renew = UserAsk::Renew {
        session: [9; 32],
        now_ms: NOW + 40,
        expires_ms: NOW + 2000,
    };
    assert_eq!(user(records, renew.clone()), Some(ada.clone()));
    assert_eq!(user(records, session(NOW + 20)), Some(ada.clone()));
    assert_eq!(user(records, session(NOW + 21)), None);
    // Who has a credential is told without making anyone.
    let key = |byte| Credential::GuestKey(GuestPublicKey([byte; 32]));
    assert_eq!(user(records, UserAsk::Holder(key(7))), Some(guest.clone()));
    assert_eq!(user(records, UserAsk::Holder(key(8))), None);
    assert_eq!(user(records, UserAsk::Holder(key(8))), None);

    let before = records.count(0).unwrap().all;
    assert_eq!(records.due(one, NOW).unwrap(), []);
    assert_eq!(records.delete(UserId(1 << 40), NOW).unwrap(), None);
    assert_eq!(records.delete(ada.user, NOW + 50), Ok(Some(ada.clone())));
    assert_eq!(records.delete(ada.user, NOW + 51).unwrap(), None);
    assert_eq!(records.count(0).unwrap().all, before - 1);
    assert_eq!(records.person(ada.user).unwrap(), None);
    assert_eq!(user(records, renew), None);
    assert!(records.ask(keep(ada, 10)).is_err());
    let email = "ada@example.com".to_owned();
    let password = UserAsk::Password {
        email: email.clone(),
    };
    assert_eq!(user(records, password), None);
    // What is noted late of them makes them no one again.
    records.note(UserAsk::Came {
        user: ada.user,
        from: None,
        now_ms: NOW + 52,
    });
    assert_eq!(records.person(ada.user).unwrap(), None);
    // They may come back, as another, whom nothing is known of.
    let register = UserAsk::Register {
        email,
        hash: "new".to_owned(),
        name: "Ada".to_owned(),
    };
    let again = user(records, register).unwrap();
    assert!(again.user > steam.user && again.user > ada.user && again.user > guest.user);
    assert_eq!(records.barred(again.user, None, NOW + 60).unwrap(), None);

    // A ban outlives the account: for its network, and for who logs in the same way.
    let home = Network::parse("192.0.2.1");
    records.delete(guest.user, NOW + 60).unwrap().unwrap();
    assert!(records
        .bans(ListBans {
            after: None,
            limit: 9,
            now_ms: NOW + 60
        })
        .unwrap()
        .iter()
        .all(|(user, _)| user.user != guest.user));
    let there = records.barred(again.user, home, NOW + 60).unwrap().unwrap();
    assert_eq!(there.told, format!("Goodbye ✦ {}", guest.name));
    assert_eq!(records.barred(again.user, None, NOW + 60).unwrap(), None);
    let back = records.user_for(&key(7)).unwrap();
    assert_ne!(back.user, guest.user);
    let ban = records.barred(back.user, None, NOW + 60).unwrap().unwrap();
    assert_eq!((ban.user, ban.until_ms), (back.user, None));
    assert_eq!((ban.told, ban.note.as_str()), (there.told, KEPT_BAN_NOTE));
    // It is theirs alone now, and can be lifted.
    assert!(records.lift(back.user, NOW + 60).unwrap().is_some());
    assert_eq!(records.barred(back.user, home, NOW + 60).unwrap(), None);
    records.delete(back.user, NOW + 61).unwrap().unwrap();
    let back = records.user_for(&key(7)).unwrap();
    assert_eq!(records.barred(back.user, None, NOW + 62).unwrap(), None);

    // Each game erases its own stores, a pass at a time, and the note goes in the end.
    let due = |records: &mut dyn UserRecords, game, now_ms| {
        let due = records.due(game, now_ms).unwrap();
        due.iter().map(|one| one.user).collect::<Vec<_>>()
    };
    let all = due(records, one, NOW);
    assert_eq!(all.len(), 3);
    assert_eq!(all[..2], [ada.user, guest.user]);
    let first = records.due(one, NOW).unwrap()[0];
    assert_eq!((first.asked_ms, first.passes), (NOW + 50, 0));
    let done = first.done(one, 4, NOW + 100);
    records.erased(done.clone()).unwrap();
    assert_eq!(due(records, one, NOW + 100), all[1..]);
    assert_eq!(due(records, other, NOW + 100), all);
    assert_eq!(due(records, one, done.next_ms.unwrap()), all);
    let known = records.deleted(one, 9).unwrap();
    assert_eq!(known.len(), 3);
    assert_eq!((known[2].user, known[2].passes), (ada.user, 1));
    assert_eq!((known[2].left, known[2].next_ms), (4, done.next_ms));
    assert_eq!(records.deleted(one, 1).unwrap(), known[..1]);
    let last = |user, now_ms| Erased {
        user,
        passes: 4,
        next_ms: None,
        now_ms,
        ..done.clone()
    };
    records.erased(last(ada.user, NOW + 200)).unwrap();
    assert_eq!(due(records, one, u64::MAX >> 1), all[1..]);
    assert_eq!(records.deleted(one, 9).unwrap().len(), 3);
    let end = NOW + 50 + DELETION_KEPT_MS;
    records.erased(last(guest.user, end)).unwrap();
    let known = records.deleted(one, 9).unwrap();
    assert_eq!(known.len(), 2);
    assert!(known.iter().all(|one| one.user != ada.user));
    // Of one who is not known to be deleted nothing is noted.
    records.erased(last(ada.user, end)).unwrap();
    assert_eq!(records.deleted(one, 9).unwrap().len(), 2);
    // By then no ban holds for an address, and the one for ever still does for who it is of.
    assert_eq!(records.barred(back.user, home, end).unwrap(), None);
    records.delete(steam.user, end).unwrap().unwrap();
    let same = Credential::Steam("76561190000000001".to_owned());
    let back = records.user_for(&same).unwrap();
    assert!(records.barred(back.user, None, end).unwrap().is_some());
}
