//! Logins by email, Steam and Google through the identity role, with stand-ins for Steam
//! and Google: nothing here reaches the network.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use placewright_identity::{
    AccountIdentity, Outside, FRESH_LOGIN_MS, MOST_BY_EMAIL, PAGE_CHALLENGE_LIFETIME_MS,
    SESSION_LIFETIME_MS,
};
use placewright_login::pages::{field, read_query, Provider, Trip};
use placewright_login::{DeskLink, GuestKey};
use placewright_pack::Logins;
use placewright_roles::{
    hex, CoordinatorLink, EnterAs, GameId, Identity, InProcessCoordinator, InProcessLauncher,
    LaunchError, Login, LoginAsk, LoginError, LoginRefusal, LoginReply, MemoryUserRecords, PlaceId,
    Secret, SessionToken, SignIn, SignedIn, UserId,
};
use placewright_ticket::TicketSigner;
use ring::rsa::PublicKeyComponents;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use serde_json::json;

const GAME: GameId = GameId(12);
const PLACE: PlaceId = PlaceId(1);
const PAGE: &str = "https://play.example.com:50000";
const STEAM_ID: &str = "76561190000000001";

/// A key made for this test, which signs as Google does.
const KEY: &[u8] = include_bytes!("google-stand-in.der");

/// Steam and Google as they answer here: what was asked, and what is said.
#[derive(Default)]
struct StandIn {
    asked: Mutex<Vec<(String, String)>>,
    /// The ID token a code stands for.
    token: Mutex<String>,
    /// Whether Steam does not confirm an assertion, and whether its profiles are away.
    steam_denies: Mutex<bool>,
    profiles_away: Mutex<bool>,
    /// What Steam says of a profile before it gives it.
    first: Mutex<Vec<Result<String, String>>>,
}

impl StandIn {
    fn asked(&self, address: &str) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        let to = asked.iter().filter(|(to, _)| to.contains(address));
        to.map(|(_, form)| form.clone()).collect()
    }
}

fn pair() -> RsaKeyPair {
    RsaKeyPair::from_pkcs8(KEY).unwrap()
}

impl Outside for StandIn {
    fn get(&self, address: &str) -> Result<String, String> {
        let asked = (address.to_owned(), String::new());
        self.asked.lock().unwrap().push(asked);
        if address == "https://www.googleapis.com/oauth2/v3/certs" {
            let parts = PublicKeyComponents::<Vec<u8>>::from(pair().public());
            let (n, e) = (
                URL_SAFE_NO_PAD.encode(parts.n),
                URL_SAFE_NO_PAD.encode(parts.e),
            );
            return Ok(json!({"keys": [{"kid": "one", "n": n, "e": e}]}).to_string());
        }
        assert_eq!(
            address,
            format!("https://steamcommunity.com/profiles/{STEAM_ID}?xml=1")
        );
        if *self.profiles_away.lock().unwrap() {
            return Err("away".to_owned());
        }
        if let Some(first) = self.first.lock().unwrap().pop() {
            return first;
        }
        Ok("<profile><steamID><![CDATA[Ada of Steam]]></steamID></profile>".to_owned())
    }

    fn post(&self, address: &str, form: &str) -> Result<String, String> {
        let asked = (address.to_owned(), form.to_owned());
        self.asked.lock().unwrap().push(asked);
        match address {
            "https://steamcommunity.com/openid/login" => {
                let valid = !*self.steam_denies.lock().unwrap();
                Ok(format!(
                    "ns:http://specs.openid.net/auth/2.0\nis_valid:{valid}\n"
                ))
            }
            "https://oauth2.googleapis.com/token" => {
                Ok(json!({"id_token": *self.token.lock().unwrap()}).to_string())
            }
            other => panic!("asked {other}"),
        }
    }
}

struct Setup {
    identity: AccountIdentity,
    outside: Arc<StandIn>,
    time: Arc<AtomicU64>,
}

fn every_way() -> Logins {
    Logins {
        steam: true,
        google: true,
        email: true,
        google_client: Some("desktop.example".to_owned()),
        google_secret: Some("not-so-secret".to_owned()),
        google_web_client: Some("web.example".to_owned()),
        ..Logins::default()
    }
}

fn setup(logins: Logins) -> Setup {
    let time = Arc::new(AtomicU64::new(1_800_000_000_000));
    let outside = Arc::new(StandIn::default());
    let reads = Arc::clone(&time);
    let identity = AccountIdentity::new(
        logins,
        vec![PAGE.to_owned()],
        Box::new(MemoryUserRecords::new()),
        Box::new(move || reads.load(Ordering::Relaxed)),
        outside.clone(),
    );
    Setup {
        identity,
        outside,
        time,
    }
}

impl Setup {
    /// Signs in and waits for the answer.
    fn sign_in(&mut self, sign_in: SignIn) -> Result<SignedIn, LoginError> {
        let id = self.identity.sign_in(sign_in, None)?;
        loop {
            if let Some((answered, result)) = self.identity.poll_sign_ins().pop() {
                assert_eq!(answered, id);
                return result;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn trip(&mut self, provider: Provider, back_to: &str) -> Trip {
        Trip {
            provider,
            challenge: self.identity.page_challenge().unwrap(),
            client: String::new(),
            verifier: Secret("v".repeat(64)),
            back_to: back_to.to_owned(),
        }
    }

    fn user_of(&mut self, token: &SessionToken) -> Result<UserId, LoginError> {
        let user = self.identity.login(&Login::Session(token.clone()))?;
        Ok(user.user)
    }

    fn pass(&self, ms: u64) {
        self.time.fetch_add(ms, Ordering::Relaxed);
    }
}

fn email(email: &str, password: &str) -> SignIn {
    SignIn::Email {
        email: email.to_owned(),
        password: Secret(password.to_owned()),
    }
}

fn register(email: &str, name: &str, password: &str) -> SignIn {
    SignIn::Register {
        email: email.to_owned(),
        name: name.to_owned(),
        password: Secret(password.to_owned()),
    }
}

fn refused<T: std::fmt::Debug>(result: Result<T, LoginError>) -> LoginRefusal {
    match result {
        Err(LoginError::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn an_account_is_registered_and_logged_in_to_by_its_email_in_any_case() {
    let mut s = setup(every_way());
    let made = s
        .sign_in(register("Ada@Example.com", "Ada", "correct horse"))
        .unwrap();
    assert_eq!(made.user.name, "Ada");
    let again = s
        .sign_in(email(" ada@example.COM", "correct horse"))
        .unwrap();
    assert_eq!(again.user, made.user);
    assert_ne!(again.token, made.token);
    // Both are logged in, each by its own session.
    for signed_in in [&made, &again] {
        assert_eq!(s.user_of(&signed_in.token), Ok(made.user.user));
    }
    let taken = s.sign_in(register("ada@example.com", "Eve", "another one"));
    assert_eq!(refused(taken), LoginRefusal::EmailTaken);
    for (wrong, why) in [
        (
            register("ada", "Ada", "correct horse"),
            LoginRefusal::BadEmail,
        ),
        (
            register("b@example.com", "A b", "correct horse"),
            LoginRefusal::BadName,
        ),
        (
            register("b@example.com", "Bob", "short"),
            LoginRefusal::ShortPassword,
        ),
    ] {
        assert_eq!(refused(s.sign_in(wrong)), why);
    }
    // A user of the same name is another user.
    let other = s
        .sign_in(register("b@example.com", "Ada", "correct horse"))
        .unwrap();
    assert_ne!(other.user.user, made.user.user);
}

#[test]
fn a_wrong_password_and_an_unknown_email_are_refused_alike_and_soon_not_tried() {
    let mut s = setup(every_way());
    s.sign_in(register("ada@example.com", "Ada", "correct horse"))
        .unwrap();
    for who in ["ada@example.com", "nobody@example.com"] {
        for _ in 0..MOST_BY_EMAIL {
            let wrong = refused(s.sign_in(email(who, "wrong horse")));
            assert_eq!(wrong, LoginRefusal::WrongPassword);
        }
        // Then not even the right one is, for a while.
        let many = refused(s.sign_in(email(who, "correct horse")));
        assert_eq!(many, LoginRefusal::TooManyAttempts);
    }
    s.pass(placewright_identity::ATTEMPTS_WINDOW_MS);
    assert!(s.sign_in(email("ada@example.com", "correct horse")).is_ok());
}

#[test]
fn a_session_lasts_while_it_is_used_and_ends_when_logged_off() {
    let mut s = setup(every_way());
    let made = s
        .sign_in(register("ada@example.com", "Ada", "correct horse"))
        .unwrap();
    for _ in 0..3 {
        s.pass(SESSION_LIFETIME_MS - 1);
        assert_eq!(s.user_of(&made.token), Ok(made.user.user));
    }
    s.pass(SESSION_LIFETIME_MS);
    assert_eq!(refused(s.user_of(&made.token)), LoginRefusal::SessionEnded);
    let again = s
        .sign_in(email("ada@example.com", "correct horse"))
        .unwrap();
    assert!(s.user_of(&again.token).is_ok());
    s.identity.sign_off(&again.token).unwrap();
    assert_eq!(refused(s.user_of(&again.token)), LoginRefusal::SessionEnded);
    let guessed = SessionToken([0; 32]);
    assert_eq!(refused(s.user_of(&guessed)), LoginRefusal::SessionEnded);
}

#[test]
fn an_account_is_deleted_by_a_login_made_just_before_and_by_no_other() {
    let mut s = setup(every_way());
    let made = s
        .sign_in(register("ada@example.com", "Ada", "correct horse"))
        .unwrap();
    let session = |token: &SessionToken| Login::Session(token.clone());
    s.pass(FRESH_LOGIN_MS + 1);
    // Used a moment ago, and made too long ago.
    assert_eq!(s.user_of(&made.token), Ok(made.user.user));
    let stale = s.identity.delete(&session(&made.token));
    assert_eq!(refused(stale), LoginRefusal::NotFresh);
    let guessed = s.identity.delete(&session(&SessionToken([0; 32])));
    assert_eq!(refused(guessed), LoginRefusal::NotFresh);
    assert_eq!(
        s.identity.delete(&Login::Local),
        Err(LoginError::Unsupported)
    );
    assert!(s.user_of(&made.token).is_ok());

    let fresh = s
        .sign_in(email("ada@example.com", "correct horse"))
        .unwrap();
    s.pass(FRESH_LOGIN_MS);
    s.identity.delete(&session(&fresh.token)).unwrap();
    // Every session is ended and the login is no more, as if it had never been.
    for token in [&made.token, &fresh.token] {
        assert_eq!(refused(s.user_of(token)), LoginRefusal::SessionEnded);
    }
    let gone = s.sign_in(email("ada@example.com", "correct horse"));
    assert_eq!(refused(gone), LoginRefusal::WrongPassword);
    let again = s
        .sign_in(register("ada@example.com", "Ada", "correct horse"))
        .unwrap();
    assert_ne!(again.user.user, made.user.user);
}

#[test]
fn a_guest_is_deleted_by_a_proof_made_for_that_once() {
    let mut s = setup(every_way());
    let key = GuestKey::from_seed(&[1; 32]);
    let challenge = s.identity.challenge(GAME).unwrap();
    let ada = s.identity.login(&key.login(GAME, &challenge)).unwrap();
    // A proof made to log in, which another may have seen, deletes nobody.
    let challenge = s.identity.challenge(GAME).unwrap();
    let login = s.identity.delete(&key.login(GAME, &challenge));
    assert_eq!(refused(login), LoginRefusal::BadSignature);
    let challenge = s.identity.challenge(GAME).unwrap();
    let proof = key.delete(GAME, &challenge);
    s.identity.delete(&proof).unwrap();
    let again = s.identity.delete(&proof);
    assert_eq!(refused(again), LoginRefusal::UnknownChallenge);
    // One who is no user is deleted already, and is made none by asking.
    for byte in [1, 2] {
        let key = GuestKey::from_seed(&[byte; 32]);
        let challenge = s.identity.challenge(GAME).unwrap();
        s.identity.delete(&key.delete(GAME, &challenge)).unwrap();
    }
    let challenge = s.identity.challenge(GAME).unwrap();
    let back = s.identity.login(&key.login(GAME, &challenge)).unwrap();
    assert_eq!(back.user.0, ada.user.0 + 1);
}

type Fields = Vec<(String, String)>;
type Change<'a> = &'a dyn Fn(&mut serde_json::Value, &mut serde_json::Value);

/// What Steam's page sends back for a trip, as its own fields and the trip's state.
fn assertion(trip: &Trip) -> Vec<(String, String)> {
    let asked = read_query(trip.address().split_once('?').unwrap().1);
    let back = field(&asked, "openid.return_to").unwrap();
    let id = format!("https://steamcommunity.com/openid/id/{STEAM_ID}");
    let mut fields = read_query(back.split_once('?').unwrap().1);
    for (name, value) in [
        ("ns", "http://specs.openid.net/auth/2.0"),
        ("mode", "id_res"),
        ("op_endpoint", "https://steamcommunity.com/openid/login"),
        ("claimed_id", &id),
        ("identity", &id),
        ("return_to", back),
        ("response_nonce", "2026-01-01T00:00:00Zabc"),
        ("assoc_handle", "1234567890"),
        (
            "signed",
            "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,assoc_handle",
        ),
        ("sig", "c2ln"),
    ] {
        fields.push((format!("openid.{name}"), value.to_owned()));
    }
    fields
}

#[test]
fn a_steam_login_is_the_account_steam_confirms_and_is_good_once() {
    let mut s = setup(every_way());
    let trip = s.trip(Provider::Steam, "http://127.0.0.1:5000/signed-in");
    let sign_in = trip.sign_in(&assertion(&trip)).unwrap();
    let ada = s.sign_in(sign_in.clone()).unwrap();
    assert_eq!(ada.user.name, "Ada of Steam");
    let form = read_query(&s.outside.asked("openid/login")[0]);
    assert_eq!(field(&form, "openid.mode"), Some("check_authentication"));
    assert_eq!(field(&form, "openid.sig"), Some("c2ln"));
    assert_eq!(refused(s.sign_in(sign_in)), LoginRefusal::UnknownChallenge);
    // From the game's page, and with no name to be had, it is the same user as before.
    *s.outside.profiles_away.lock().unwrap() = true;
    let trip = s.trip(Provider::Steam, &format!("{PAGE}/index.html"));
    let again = s.sign_in(trip.sign_in(&assertion(&trip)).unwrap()).unwrap();
    assert_eq!(again.user, ada.user);
}

#[test]
fn a_name_steam_does_not_give_at_once_is_asked_for_again() {
    let mut s = setup(every_way());
    let nameless = "<response><error>Try again</error></response>";
    *s.outside.first.lock().unwrap() = vec![Err("busy".to_owned()), Ok(nameless.to_owned())];
    let trip = s.trip(Provider::Steam, "http://127.0.0.1:5000/signed-in");
    let ada = s.sign_in(trip.sign_in(&assertion(&trip)).unwrap()).unwrap();
    assert_eq!(ada.user.name, "Ada of Steam");
    assert_eq!(s.outside.asked("/profiles/").len(), 3);
}

#[test]
fn a_player_whose_name_steam_does_not_give_is_let_in_and_named_at_the_next_login() {
    let mut s = setup(every_way());
    *s.outside.profiles_away.lock().unwrap() = true;
    let trip = s.trip(Provider::Steam, "http://127.0.0.1:5000/signed-in");
    let first = s.sign_in(trip.sign_in(&assertion(&trip)).unwrap()).unwrap();
    assert_eq!(first.user.name, format!("Player{}", first.user.user));
    assert_eq!(s.outside.asked("/profiles/").len(), 3);
    *s.outside.profiles_away.lock().unwrap() = false;
    let trip = s.trip(Provider::Steam, "http://127.0.0.1:5000/signed-in");
    let next = s.sign_in(trip.sign_in(&assertion(&trip)).unwrap()).unwrap();
    assert_eq!(next.user.user, first.user.user);
    assert_eq!(next.user.name, "Ada of Steam");
}

#[test]
fn a_steam_answer_that_proves_nothing_here_is_refused() {
    let mut s = setup(every_way());
    let own = "http://127.0.0.1:5000/signed-in";
    let edit = |s: &mut Setup, back: &str, change: &dyn Fn(&mut Fields)| {
        let trip = s.trip(Provider::Steam, back);
        let mut fields = assertion(&trip);
        change(&mut fields);
        let sign_in = trip.sign_in(&fields).unwrap();
        refused(s.sign_in(sign_in))
    };
    let set = |name: &'static str, value: &'static str| {
        move |fields: &mut Vec<(String, String)>| {
            fields.retain(|(given, _)| given != name);
            fields.push((name.to_owned(), value.to_owned()));
        }
    };
    // One made for another site, which would have a player's assertion to hand on.
    for site in ["https://evil.example/", "http://127.0.0.1:80.evil.example/"] {
        assert_eq!(edit(&mut s, site, &|_| {}), LoginRefusal::Unproven);
    }
    for change in [
        set("openid.op_endpoint", "https://evil.example/openid/login"),
        set("openid.claimed_id", "https://evil.example/openid/id/1"),
        set("openid.identity", "https://steamcommunity.com/openid/id/2"),
        set("openid.signed", "op_endpoint,return_to,response_nonce"),
        set("openid.return_to", "http://127.0.0.1:5000/?state=00"),
    ] {
        assert_eq!(edit(&mut s, own, &change), LoginRefusal::Unproven);
    }
    let twice = |fields: &mut Vec<(String, String)>| {
        fields.push(("openid.sig".to_owned(), "other".to_owned()));
    };
    assert_eq!(edit(&mut s, own, &twice), LoginRefusal::Unproven);
    assert!(
        s.outside.asked("openid/login").is_empty(),
        "Steam was asked"
    );
    *s.outside.steam_denies.lock().unwrap() = true;
    assert_eq!(edit(&mut s, own, &|_| {}), LoginRefusal::Unproven);

    let trip = s.trip(Provider::Steam, own);
    s.pass(PAGE_CHALLENGE_LIFETIME_MS);
    let late = s.sign_in(trip.sign_in(&assertion(&trip)).unwrap());
    assert_eq!(refused(late), LoginRefusal::ChallengeExpired);
}

/// An ID token of these claims, signed as Google signs one.
fn token(head: serde_json::Value, claims: serde_json::Value) -> String {
    let part = |json: serde_json::Value| URL_SAFE_NO_PAD.encode(json.to_string());
    let signed = format!("{}.{}", part(head), part(claims));
    let pair = pair();
    let mut signature = vec![0; pair.public().modulus_len()];
    let random = ring::rand::SystemRandom::new();
    pair.sign(
        &RSA_PKCS1_SHA256,
        &random,
        signed.as_bytes(),
        &mut signature,
    )
    .unwrap();
    format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
}

fn claims(s: &Setup, trip: &Trip, client: &str) -> serde_json::Value {
    json!({
        "iss": "https://accounts.google.com",
        "aud": client,
        "sub": "1234567890",
        "nonce": hex::encode(&trip.challenge.0),
        "exp": s.time.load(Ordering::Relaxed) / 1000 + 3600,
        "name": "Ada of Google",
    })
}

fn head() -> serde_json::Value {
    json!({"alg": "RS256", "kid": "one", "typ": "JWT"})
}

#[test]
fn a_google_login_is_the_account_its_token_names_by_a_code_or_from_a_page() {
    let mut s = setup(every_way());
    let trip = s.trip(Provider::GoogleCode, "http://127.0.0.1:5000/signed-in");
    *s.outside.token.lock().unwrap() = token(head(), claims(&s, &trip, "desktop.example"));
    let state = hex::encode(&trip.challenge.0);
    let sent = read_query(&format!("state={state}&code=the-code"));
    let by_code = s.sign_in(trip.sign_in(&sent).unwrap()).unwrap();
    assert_eq!(by_code.user.name, "Ada of Google");
    let form = read_query(&s.outside.asked("oauth2.googleapis.com")[0]);
    for (name, value) in [
        ("code", "the-code"),
        ("client_id", "desktop.example"),
        ("client_secret", "not-so-secret"),
        ("redirect_uri", "http://127.0.0.1:5000/signed-in"),
        ("code_verifier", &"v".repeat(64)),
    ] {
        assert_eq!(field(&form, name), Some(value));
    }
    let trip = s.trip(Provider::GoogleToken, PAGE);
    let from_page = SignIn::GoogleToken {
        challenge: trip.challenge,
        token: Secret(token(head(), claims(&s, &trip, "web.example"))),
    };
    let from_page = s.sign_in(from_page).unwrap();
    assert_eq!(from_page.user, by_code.user);
    // The keys were asked for once.
    assert_eq!(s.outside.asked("certs").len(), 1);
}

#[test]
fn a_google_token_that_proves_nothing_here_is_refused() {
    let mut s = setup(every_way());
    let mut given = |change: Change| {
        let trip = s.trip(Provider::GoogleToken, PAGE);
        let (mut head, mut claims) = (head(), claims(&s, &trip, "web.example"));
        change(&mut head, &mut claims);
        let sign_in = SignIn::GoogleToken {
            challenge: trip.challenge,
            token: Secret(token(head, claims)),
        };
        s.sign_in(sign_in)
    };
    assert!(given(&|_, _| {}).is_ok());
    let changes: [Change; 8] = [
        &|_, claims| claims["aud"] = json!("another-game.example"),
        &|_, claims| claims["aud"] = json!("desktop.example"),
        &|_, claims| claims["iss"] = json!("https://evil.example"),
        &|_, claims| claims["nonce"] = json!("00"),
        &|_, claims| claims["exp"] = json!(1_799_999_999),
        &|_, claims| claims["sub"] = json!(""),
        &|head, _| head["alg"] = json!("none"),
        &|head, _| head["kid"] = json!("two"),
    ];
    for (n, change) in changes.iter().enumerate() {
        assert_eq!(refused(given(*change)), LoginRefusal::Unproven, "{n}");
    }
    // One whose claims were changed after it was signed.
    let trip = s.trip(Provider::GoogleToken, PAGE);
    let good = token(head(), claims(&s, &trip, "web.example"));
    let mut other = claims(&s, &trip, "web.example");
    other["sub"] = json!("someone else");
    let parts: Vec<&str> = good.split('.').collect();
    let other = URL_SAFE_NO_PAD.encode(other.to_string());
    let forged = SignIn::GoogleToken {
        challenge: trip.challenge,
        token: Secret(format!("{}.{other}.{}", parts[0], parts[2])),
    };
    assert_eq!(refused(s.sign_in(forged)), LoginRefusal::Unproven);
}

#[test]
fn a_way_the_game_does_not_have_is_not_taken() {
    let mut s = setup(Logins {
        guest: false,
        email: true,
        ..Logins::default()
    });
    assert_eq!(s.identity.challenge(GAME), Err(LoginError::Unsupported));
    assert_eq!(s.identity.page_challenge(), Err(LoginError::Unsupported));
    let steam = SignIn::Steam {
        challenge: placewright_roles::Challenge([0; 32]),
        fields: Vec::new(),
    };
    assert_eq!(s.sign_in(steam), Err(LoginError::Unsupported));
    let mut s = setup(Logins::default());
    let made = s.sign_in(register("ada@example.com", "Ada", "correct horse"));
    assert_eq!(made, Err(LoginError::Unsupported));
    assert!(s.identity.challenge(GAME).is_ok());
}

/// The whole of it as a client in the same process sees it: a sign-in, a join by its
/// session, a log-off after which a join says the login has ended, and a guest.
#[test]
fn a_client_signs_in_joins_logs_off_and_is_told_its_login_has_ended() {
    let Setup { identity, .. } = setup(every_way());
    let signer = TicketSigner::generate(placewright_ticket::wall_clock()).unwrap();
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    // The join is refused for want of a server once the login has been taken.
    coordinator.add_launcher(Box::new(InProcessLauncher::new(|_| {
        Err(LaunchError::Failed("no servers here".to_owned()))
    })));
    coordinator.add_place(GAME, PLACE, 10);
    let key = GuestKey::from_seed(&[1; 32]);
    let mut link = DeskLink::new(Box::new(coordinator), Box::new(identity), key);
    let ask = |link: &mut DeskLink, ask: LoginAsk| {
        link.ask_login(ask);
        loop {
            if let Some(answer) = link.poll_login() {
                return answer;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    let join = |link: &mut DeskLink| {
        link.ask_join(GAME, PLACE);
        link.poll_join().unwrap().unwrap_err()
    };
    let wrong = LoginAsk::SignIn(GAME, email("ada@example.com", "correct horse"));
    let why = ask(&mut link, wrong).unwrap_err();
    assert_eq!(why, "The email or the password is wrong.");
    let made = register("ada@example.com", "Ada", "correct horse");
    let made = ask(&mut link, LoginAsk::SignIn(GAME, made)).unwrap();
    let LoginReply::SignedIn(SignedIn { token, .. }) = made else {
        panic!("{made:?}");
    };
    link.enter_as(EnterAs::Session(token.clone()));
    assert!(join(&mut link).contains("no servers here"));
    assert!(!link.session_ended());
    let ended = ask(&mut link, LoginAsk::SignOff(token)).unwrap();
    assert_eq!(ended, LoginReply::SignedOff);
    assert!(join(&mut link).contains("has ended"));
    assert!(link.session_ended());
    link.enter_as(EnterAs::Guest);
    assert!(join(&mut link).contains("no servers here"));
    assert!(!link.session_ended());
    let deleted = ask(&mut link, LoginAsk::Delete(GAME, EnterAs::Guest));
    assert_eq!(deleted, Ok(LoginReply::Deleted));
    let other = EnterAs::Session(SessionToken([0; 32]));
    let why = ask(&mut link, LoginAsk::Delete(GAME, other)).unwrap_err();
    assert!(why.starts_with("Log in again first"), "{why}");
}
