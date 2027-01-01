//! A provider's sign-in page: it is opened in the player's own browser, which sends the
//! player back to an address of this machine that is listened on meanwhile. Only this program
//! can listen there, on a phone too, where an address of the app's own could be another app's
//! as well.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use placewright_login::pages::read_query;

/// Whether a player may be sent to a page to pay on. An app for Android may sell through Google
/// Play alone, whatever the server says.
pub const PAYS_ON_PAGES: bool = !cfg!(target_os = "android");

/// What a page sent back, field by field.
pub type Fields = Vec<(String, String)>;

/// The way to a provider's page and back.
pub trait Pages {
    /// Listens for a page's answer from now on, instead of what was listened for before.
    /// Returns the address the page is to send the player back to.
    fn listen(&mut self) -> Result<String, String>;
    /// Opens a page for the player.
    fn open(&mut self, address: &str) -> Result<(), String>;
    /// The next answer that came, from a page or from anything else on this machine.
    fn poll(&mut self) -> Option<Fields>;
    /// Listens no longer.
    fn stop(&mut self);
    /// Has the game in front of the player again, over the browser.
    fn come_back(&mut self);
}

/// The path a page sends the player back to.
const PATH: &str = "/signed-in";

/// The most bytes of a request's head: Steam's answer is some 2 KB.
const MOST_HEAD: usize = 32 * 1024;

/// How long a browser has to send its request.
const PATIENCE: Duration = Duration::from_secs(5);

/// How often the listener looks whether it is still wanted.
const TURN: Duration = Duration::from_millis(50);

/// The system's own browser, and a port of this machine that the system chooses.
#[derive(Default)]
pub struct SystemPages {
    waiting: Option<Waiting>,
}

struct Waiting {
    stop: Arc<AtomicBool>,
    answers: mpsc::Receiver<Fields>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Pages for SystemPages {
    fn listen(&mut self) -> Result<String, String> {
        let wrong = |error: std::io::Error| format!("The browser cannot send you back: {error}");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(wrong)?;
        listener.set_nonblocking(true).map_err(wrong)?;
        let address = listener.local_addr().map_err(wrong)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (answer, answers) = mpsc::channel();
        let wanted = Arc::clone(&stop);
        let page: Arc<str> = BACK.replace("{}", &system::link_back()).into();
        std::thread::Builder::new()
            .name("sign-in page".to_owned())
            .spawn(move || {
                while !wanted.load(Ordering::Relaxed) {
                    let Ok((stream, _)) = listener.accept() else {
                        std::thread::sleep(TURN);
                        continue;
                    };
                    // A browser opens connections it sends nothing on: each has a thread
                    // of its own, so that none holds up the one that matters.
                    let (answer, page) = (answer.clone(), Arc::clone(&page));
                    let _ = std::thread::Builder::new()
                        .name("sign-in answer".to_owned())
                        .spawn(move || serve(stream, &answer, &page));
                }
            })
            .map_err(wrong)?;
        self.waiting = Some(Waiting { stop, answers });
        Ok(format!("http://{address}{PATH}"))
    }

    fn open(&mut self, address: &str) -> Result<(), String> {
        system::stay_awake(true);
        system::open(address)
    }

    fn poll(&mut self) -> Option<Fields> {
        self.waiting.as_ref()?.answers.try_recv().ok()
    }

    fn stop(&mut self) {
        if self.waiting.take().is_some() {
            system::stay_awake(false);
        }
    }

    fn come_back(&mut self) {
        system::come_back();
    }
}

#[cfg(not(target_os = "android"))]
mod system {
    use std::process::{Command, Stdio};

    pub fn open(address: &str) -> Result<(), String> {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("rundll32");
            command.arg("url.dll,FileProtocolHandler");
            command
        } else if cfg!(target_os = "macos") {
            Command::new("open")
        } else {
            Command::new("xdg-open")
        };
        let quiet = command.arg(address).stdin(Stdio::null());
        let mut opened = quiet
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Your browser cannot be opened: {error}"))?;
        // Waited for, so that it does not stay behind as a finished process.
        let _ = std::thread::Builder::new()
            .name("browser".to_owned())
            .spawn(move || opened.wait());
        Ok(())
    }

    /// The window comes before the browser by itself once the player is logged in.
    pub fn come_back() {}

    /// A program behind another runs on.
    pub fn stay_awake(_: bool) {}

    pub fn link_back() -> String {
        String::new()
    }
}

/// The browser is over the app, or beside it, and the app is away meanwhile. `Pages.java` says
/// how.
#[cfg(target_os = "android")]
mod system {
    use jni::objects::JString;
    use jni::{jni_sig, jni_str};

    use crate::machine::{hand, log};

    pub fn open(address: &str) -> Result<(), String> {
        let opened = hand::with_activity(|env, activity| {
            let address = env.new_string(address)?;
            let of = jni_sig!((java.lang.String) -> boolean);
            let opened = env.call_method(activity, jni_str!("openPage"), of, &[(&address).into()]);
            opened?.z()
        });
        match opened {
            Some(Ok(true)) => Ok(()),
            _ => Err("This device has no browser to open the page in.".to_owned()),
        }
    }

    pub fn come_back() {
        let asked = hand::with_activity(|env, activity| {
            env.call_method(activity, jni_str!("comeBack"), jni_sig!(() -> void), &[])
                .map(drop)
        });
        if !matches!(asked, Some(Ok(()))) {
            log::say("the app cannot come before the browser");
        }
    }

    /// Has the system let the app run on behind the browser, or no longer. It would freeze it
    /// in about a minute, and the page's answer would reach nobody.
    pub fn stay_awake(awake: bool) {
        let asked = hand::with_activity(|env, activity| {
            let of = jni_sig!((boolean) -> void);
            env.call_method(activity, jni_str!("stayAwake"), of, &[awake.into()])
                .map(drop)
        });
        if !matches!(asked, Some(Ok(()))) {
            log::say("the app cannot be kept running behind the browser");
        }
    }

    /// A link to this app and no other, by its id, which carries nothing. A system that does
    /// not let the app come back by itself does for this.
    pub fn link_back() -> String {
        let id = hand::with_activity(|env, activity| {
            let of = jni_sig!(() -> java.lang.String);
            let id = env
                .call_method(activity, jni_str!("getPackageName"), of, &[])?
                .l()?;
            env.cast_local::<JString>(id)?.try_to_string(env)
        });
        match id {
            Some(Ok(id)) => format!(
                "<p><a href=\"intent://back#Intent;scheme=placewright-back;package={id};end\">\
                 Back to the game</a></p>"
            ),
            _ => String::new(),
        }
    }
}

/// Answers one request of a browser, and tells what it brought.
fn serve(mut stream: TcpStream, answer: &mpsc::Sender<Fields>, back: &str) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(PATIENCE));
    let _ = stream.set_write_timeout(Some(PATIENCE));
    let mut head = Vec::new();
    let mut part = [0; 4096];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut part) {
            Ok(read) if read > 0 && head.len() + read <= MOST_HEAD => {
                head.extend_from_slice(&part[..read]);
            }
            _ => return,
        }
    }
    let fields = brought(&String::from_utf8_lossy(&head));
    let (status, page) = match &fields {
        Some(_) => ("200 OK", back),
        None => ("404 Not Found", ""),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    if let Some(fields) = fields {
        let _ = answer.send(fields);
    }
}

/// The fields a request brought to our path; `None` for any other request.
fn brought(head: &str) -> Option<Fields> {
    let target = head.strip_prefix("GET ")?.split(' ').next()?;
    let query = target.strip_prefix(PATH)?.strip_prefix('?')?;
    Some(read_query(query))
}

/// What the browser shows once the player is back, with the system's own way to the game.
const BACK: &str = "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>Back to the game</title><style>body{background:#14171c;color:#e8eaee;\
font:18px system-ui,sans-serif;display:grid;place-content:center;height:100vh;margin:0;\
text-align:center}p{color:#aab2bf;font-size:16px}a{display:inline-block;padding:14px 28px;\
border-radius:8px;background:#2f6fed;color:#fff;text-decoration:none}</style></head><body><div>\
<h1>Go back to the game</h1>{}<p>You can close this page.</p></div></body></html>";

/// For a run no one sees: it opens no browser.
pub struct NoPages;

impl Pages for NoPages {
    fn listen(&mut self) -> Result<String, String> {
        Err("A hidden run opens no browser.".to_owned())
    }

    fn open(&mut self, _: &str) -> Result<(), String> {
        self.listen().map(drop)
    }

    fn poll(&mut self) -> Option<Fields> {
        None
    }

    fn stop(&mut self) {}

    fn come_back(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(address: &str, target: &str) -> String {
        let host = address.strip_prefix("http://").unwrap();
        let host = host.split('/').next().unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn a_page_sends_the_player_back_with_its_answer() {
        let mut pages = SystemPages::default();
        assert_eq!(pages.poll(), None);
        let address = pages.listen().unwrap();
        assert!(address.starts_with("http://127.0.0.1:") && address.ends_with(PATH));
        // One a browser opened to be quick, and never used, holds up nothing.
        let host = address.strip_prefix("http://").unwrap();
        let idle = TcpStream::connect(host.split('/').next().unwrap()).unwrap();
        assert!(ask(&address, "/favicon.ico").starts_with("HTTP/1.1 404"));
        let answer = ask(&address, "/signed-in?state=ab&code=4%2F0");
        assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("Go back to the game"));
        // It is told of once it is answered.
        let came = (0..200).find_map(|_| {
            std::thread::sleep(Duration::from_millis(5));
            pages.poll()
        });
        let wanted = [("state", "ab"), ("code", "4/0")];
        let wanted = wanted.map(|(name, value)| (name.to_owned(), value.to_owned()));
        assert_eq!(came.as_deref(), Some(&wanted[..]));
        assert_eq!(pages.poll(), None);
        drop(idle);
        pages.stop();
        assert_eq!(pages.poll(), None);
    }

    #[test]
    fn a_hidden_run_opens_nothing() {
        assert!(NoPages.listen().is_err() && NoPages.open("https://example.com").is_err());
    }
}
