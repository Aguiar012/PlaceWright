//! A packaged game's coordinator, run as a process, and players who log in to it over
//! HTTPS.

mod support;

use placewright_pack::image::Effort;
use placewright_roles::{
    EnterAs, GameId, LoginAsk, LoginReply, NewBan, PlaceId, Secret, SignIn, UserRecords, BUILD_ID,
};
use placewright_store::SqliteUserRecords;
use placewright_testkit::places;
use support::{folder, Coordinator};

/// An account's session joins until it is logged off, and a game with no Guest Key lets no
/// guest in and nobody by a way it does not have.
#[test]
fn a_player_registers_joins_and_logs_off_over_https() {
    let dir = folder("login", "https");
    let project = dir.join("placewright.toml");
    let place = places::path(places::BASEPLATE);
    let place = place.to_string_lossy().replace('\\', "/");
    let text = format!(
        "[game]\nname = \"Login\"\n\n[login]\nguest = false\nemail = true\n\n\
         [[places]]\nid = 4\nfile = \"{place}\"\n"
    );
    std::fs::write(&project, text).unwrap();
    let project = placewright_packager::read(&project).unwrap();
    let built =
        placewright_packager::build_with(&project, BUILD_ID, Effort::Quick, &mut |_| {}).unwrap();
    placewright_roles::build::set_game(&built.server.index.build).unwrap();
    let pack = dir.join("pack");
    placewright_assets::write_folder(&built.server, &pack).unwrap();
    let run = Coordinator::start(&["run", pack.to_str().unwrap()], dir.join("save"));
    let client = run.client();
    let key = placewright_login::GuestKey::from_seed(&[1; 32]);
    let game = GameId(project.game_id);
    let join = |entry: &EnterAs| client.join(&key, entry, game, PlaceId(4));
    let sign_in = |sign_in: SignIn| client.ask_login(&key, LoginAsk::SignIn(game, sign_in));

    let ways = |client: &placewright_http::HttpsClient| match client.ask_login(&key, LoginAsk::Ways)
    {
        Ok(LoginReply::Ways(ways, _)) => ways.words(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ways(&client), ["email"]);
    let guest = join(&EnterAs::Guest).unwrap_err();
    assert!(!guest.session_ended, "{}", guest.why);

    let email = || "ada@example.com".to_owned();
    let password = || Secret("correct horse battery".to_owned());
    let registered = sign_in(SignIn::Register {
        email: email(),
        name: "Ada".to_owned(),
        password: password(),
    });
    let Ok(LoginReply::SignedIn(ada)) = registered else {
        panic!("{registered:?}");
    };
    assert_eq!(ada.user.name, "Ada");
    let wrong = sign_in(SignIn::Email {
        email: email(),
        password: Secret("something else".to_owned()),
    });
    assert_eq!(wrong.unwrap_err(), "The email or the password is wrong.");
    let again = sign_in(SignIn::Email {
        email: email().to_uppercase(),
        password: password(),
    });
    let Ok(LoginReply::SignedIn(again)) = again else {
        panic!("{again:?}");
    };
    assert_eq!(again.user.user, ada.user.user);
    assert_ne!(again.token, ada.token);

    let session = EnterAs::Session(ada.token.clone());
    let (_, user) = join(&session).map_err(|no| no.why).unwrap();
    assert_eq!((user.user, user.name.as_str()), (ada.user.user, "Ada"));
    let off = client.ask_login(&key, LoginAsk::SignOff(ada.token));
    assert_eq!(off, Ok(LoginReply::SignedOff));
    assert!(join(&session).unwrap_err().session_ended);
    // The other login of the same user is its own.
    let other = EnterAs::Session(again.token);
    assert_eq!(join(&other).map_err(|no| no.why).unwrap().1.user, user.user);

    let said = run.process.said();
    for secret in ["correct horse", "something else", "ada@example"] {
        assert!(!said.to_lowercase().contains(secret), "{said}");
    }
    drop(run);

    // The host chooses other ways for the same build, and the same client follows.
    let config = dir.join("server.toml");
    std::fs::write(
        &config,
        "pack = \"pack\"\nlogin = [\"guest\", \"steam\"]\nchat = false\n",
    )
    .unwrap();
    let args = ["run", "--config", config.to_str().unwrap()];
    let run = Coordinator::start(&args, dir.join("save"));
    let client = run.client();
    assert_eq!(ways(&client), ["guest", "steam"]);
    let told = client.ask_login(&key, LoginAsk::Ways);
    let Ok(LoginReply::Ways(_, host)) = told else {
        panic!("{told:?}");
    };
    assert_eq!(host.chat, Some(false));
    let (_, guest) = client
        .join(&key, &EnterAs::Guest, game, PlaceId(4))
        .map_err(|no| no.why)
        .unwrap();
    assert!(guest.name.starts_with("Guest"), "{}", guest.name);

    // A ban made in the records while the game runs keeps the player out at once.
    let mut records = SqliteUserRecords::open_in(&run.save).unwrap();
    let ban = NewBan {
        user: guest.user,
        until_ms: None,
        told: "Be kind.".to_owned(),
        note: String::new(),
        address: false,
        now_ms: 1,
    };
    records.ban(ban).unwrap().unwrap();
    let enter = || client.join(&key, &EnterAs::Guest, game, PlaceId(4));
    let no = enter().unwrap_err();
    assert_eq!(
        no.why,
        "You are banned from this game. Be kind. The ban has no end."
    );
    assert!(!no.session_ended);
    records.lift(guest.user, 1).unwrap().unwrap();
    assert!(enter().is_ok());
    let person = records.person(guest.user).unwrap().unwrap();
    assert_eq!(person.address.unwrap().to_string(), "127.0.0.1");
    assert_eq!(person.ways, ["guest-key"]);
    let refused = client.ask_login(
        &key,
        LoginAsk::SignIn(
            game,
            SignIn::Email {
                email: email(),
                password: password(),
            },
        ),
    );
    assert!(refused.is_err());
}
