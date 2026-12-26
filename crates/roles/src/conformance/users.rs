//! What every store of user records must do.

use crate::{Credential, GuestPublicKey, UserAsk, UserRecord, UserRecords, UserReply};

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
    assert_eq!(user(records, renew(3, 200, 300)), Some(ada));
}
