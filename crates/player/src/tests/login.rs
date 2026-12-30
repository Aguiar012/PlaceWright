//! The login screen's turns with no window: a trip to a provider's page and back through
//! the identity role, with stand-ins for the browser and for the provider.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use placewright_identity::{AccountIdentity, Outside};
use placewright_login::pages::{field, read_query};
use placewright_login::{DeskLink, GuestKey, LoginStore, MemoryLoginStore};
use placewright_pack::Logins;
use placewright_roles::{EnterAs, InProcessCoordinator, MemoryUserRecords, SessionToken};
use placewright_ticket::{wall_clock, TicketSigner};

use crate::machine::pages::{Fields, Pages};
use crate::screens::login::{Choice, Shown};
use crate::session::login::{LogIn, Ways};
use crate::session::roles::GAME;

const BACK_TO: &str = "http://127.0.0.1:5000/signed-in";

/// A browser that is told what to send back, and the pages it was sent to.
#[derive(Default)]
struct Browser {
    opened: Vec<String>,
    answers: VecDeque<Fields>,
    listening: bool,
}

struct StandIn(Rc<RefCell<Browser>>);

impl Pages for StandIn {
    fn listen(&mut self) -> Result<String, String> {
        self.0.borrow_mut().listening = true;
        Ok(BACK_TO.to_owned())
    }

    fn open(&mut self, address: &str) -> Result<(), String> {
        self.0.borrow_mut().opened.push(address.to_owned());
        Ok(())
    }

    fn poll(&mut self) -> Option<Fields> {
        self.0.borrow_mut().answers.pop_front()
    }

    fn stop(&mut self) {
        self.0.borrow_mut().listening = false;
    }
}

/// Steam, which confirms whatever it is asked.
struct Steam;

impl Outside for Steam {
    fn get(&self, _: &str) -> Result<String, String> {
        Ok("<steamID><![CDATA[Ada]]></steamID>".to_owned())
    }

    fn post(&self, _: &str, _: &str) -> Result<String, String> {
        Ok("is_valid:true\n".to_owned())
    }
}

struct Setup {
    browser: Rc<RefCell<Browser>>,
    ways: Ways,
    link: DeskLink,
    log_in: LogIn,
}

fn setup() -> Setup {
    let logins = Logins {
        steam: true,
        email: true,
        ..Logins::default()
    };
    let identity = AccountIdentity::new(
        logins.clone(),
        Vec::new(),
        Box::new(MemoryUserRecords::new()),
        wall_clock(),
        Arc::new(Steam),
    );
    let signer = TicketSigner::generate(wall_clock()).unwrap();
    let coordinator = InProcessCoordinator::new(Box::new(signer));
    let key = GuestKey::from_seed(&[1; 32]);
    let browser = Rc::new(RefCell::new(Browser::default()));
    let pages = Box::new(StandIn(Rc::clone(&browser)));
    let mut ways = Ways::new(Box::new(MemoryLoginStore::default()), pages);
    ways.logins = logins;
    Setup {
        browser,
        ways,
        link: DeskLink::new(Box::new(coordinator), Box::new(identity), key),
        log_in: LogIn::new(""),
    }
}

impl Setup {
    fn choose(&mut self, choice: Choice) -> Option<EnterAs> {
        let Setup {
            ways, link, log_in, ..
        } = self;
        log_in.chosen(choice, ways, link, GAME)
    }

    /// Turns until it waits for the player, or has a login.
    fn turns(&mut self, now: f64) -> Option<EnterAs> {
        let Setup {
            ways, link, log_in, ..
        } = self;
        for _ in 0..5000 {
            let entry = log_in.turn(ways, link, GAME, now);
            if entry.is_some() || log_in.waits_for_player() {
                return entry;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("no answer came");
    }

    fn notice(&mut self) -> String {
        match self.log_in.shown().0 {
            Shown::Choosing(notice) => notice.to_owned(),
            Shown::Busy => panic!("busy"),
            Shown::Away(provider) => panic!("away at {provider}"),
        }
    }

    /// What Steam sends back for the page last opened.
    fn assertion(&self) -> Fields {
        let browser = self.browser.borrow();
        let opened = browser.opened.last().unwrap();
        let asked = read_query(opened.split_once('?').unwrap().1);
        let back = field(&asked, "openid.return_to").unwrap();
        let id = "https://steamcommunity.com/openid/id/76561190000000001";
        let mut fields = read_query(back.split_once('?').unwrap().1);
        let sent = [
            ("openid.ns", "http://specs.openid.net/auth/2.0"),
            ("openid.mode", "id_res"),
            (
                "openid.op_endpoint",
                "https://steamcommunity.com/openid/login",
            ),
            ("openid.claimed_id", id),
            ("openid.identity", id),
            ("openid.return_to", back),
            ("openid.response_nonce", "2026-01-01T00:00:00Zabc"),
            ("openid.assoc_handle", "1"),
            (
                "openid.signed",
                "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,assoc_handle",
            ),
            ("openid.sig", "c2ln"),
        ];
        fields.extend(sent.map(|(name, value)| (name.to_owned(), value.to_owned())));
        fields
    }
}

#[test]
fn a_player_goes_to_steams_page_and_comes_back_with_a_session() {
    let mut s = setup();
    assert_eq!(s.choose(Choice::Steam), None);
    assert_eq!(s.turns(0.0), None);
    assert!(matches!(s.log_in.shown().0, Shown::Away("Steam")));
    // Anything on the machine may ask for the address; it is not taken for the answer.
    let answer = s.assertion();
    let stray = vec![("state".to_owned(), "00".to_owned())];
    s.browser.borrow_mut().answers.extend([stray, answer]);
    let entry = s.turns(1.0);
    assert!(matches!(entry, None | Some(EnterAs::Session(_))));
    let entry = entry.or_else(|| s.turns(1.0));
    assert!(matches!(entry, Some(EnterAs::Session(_))), "{entry:?}");
    assert!(!s.browser.borrow().listening);
}

#[test]
fn a_trip_that_is_given_up_or_forgotten_comes_back_to_the_screen() {
    let mut s = setup();
    s.choose(Choice::Steam);
    s.turns(0.0);
    s.choose(Choice::Cancel);
    assert_eq!(s.notice(), "");
    assert!(!s.browser.borrow().listening);
    s.choose(Choice::Steam);
    s.turns(10.0);
    s.turns(309.0);
    assert!(matches!(s.log_in.shown().0, Shown::Away("Steam")));
    s.turns(311.0);
    assert_eq!(s.notice(), "The sign-in was not finished.");
}

#[test]
fn a_refused_login_says_why_and_a_guest_needs_no_answer() {
    let mut s = setup();
    s.choose(Choice::Email);
    assert_eq!(s.notice(), "Enter your email and your password.");
    s.log_in.form.email = "ada@example.com".to_owned();
    s.log_in.form.password = "correct horse".to_owned();
    s.choose(Choice::Email);
    assert_eq!(s.turns(0.0), None);
    assert_eq!(s.notice(), "The email or the password is wrong.");
    assert_eq!(s.choose(Choice::Guest), Some(EnterAs::Guest));
}

#[test]
fn a_login_is_kept_until_it_is_forgotten() {
    let kept = |entry: EnterAs, guest: bool| {
        let logins = Logins {
            guest,
            email: true,
            ..Logins::default()
        };
        let mut store = MemoryLoginStore::default();
        store.keep(&entry).unwrap();
        let pages = Box::new(StandIn(Rc::default()));
        let mut ways = Ways::new(Box::new(store), pages);
        ways.logins = logins;
        ways
    };
    let session = EnterAs::Session(SessionToken([3; 32]));
    let mut ways = kept(session.clone(), false);
    assert_eq!(ways.entry(), Some(session.clone()));
    assert_eq!(ways.forget(), Some(session));
    assert_eq!(ways.entry(), None);
    // A guest of a game that has guests no longer must log in.
    assert_eq!(kept(EnterAs::Guest, true).entry(), Some(EnterAs::Guest));
    assert_eq!(kept(EnterAs::Guest, false).entry(), None);
}
