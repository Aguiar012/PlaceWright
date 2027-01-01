//! What a launcher and a game server it started say to each other, over the child's
//! standard input and output, a line each.
//!
//! The child writes, on standard output and nothing else there:
//!
//! - `address <address>` when it listens: where clients reach it. It says it again
//!   whenever that changes, as a QUIC server's does with each new certificate.
//! - `taken <address>` in its place, when another program holds the address it was
//!   told to listen on; it then exits, and its launcher may try another port.
//! - `joined <game> <server> <user>` when it has let a user in:
//!   [`ServerNotice::Joined`].
//! - `left <game> <server> <user>` when a user's connection has closed, the
//!   coordinator's [`ServerNotice::Left`].
//! - `done <number> <answer>` when it has done what it was ordered to under that number,
//!   or cannot, as [`done_word`] writes it: [`ServerNotice::Done`].
//! - `report <report>` every two seconds, with how it is doing as [`load_word`] writes it:
//!   [`ServerNotice::Load`].
//! - `asked <game> <server> <number> <question>` when it asks something of the
//!   coordinator, such as to teleport players: [`ServerNotice::Asked`], the question as
//!   [`ask_word`] writes it.
//!
//! The launcher writes, on the child's standard input, `answer <number> <answer>` with
//! what the coordinator answers the question of that number, as [`reply_word`] writes
//! it, `do <number> <order>` with what the server is to do for whoever hosts the game, as
//! [`order_word`] writes it, and `stop` to ask it to stop;
//! the child stops too when its input ends, so a launcher that dies takes its
//! servers with it. The pipes are the two processes' own, so nothing else can speak
//! on them.

use placewright_login::servers::{
    ask_word, done_word, load_word, order_word, read_ask, read_done, read_load, read_order,
    read_reply, reply_word,
};
use placewright_roles::{
    GameId, ServerId, ServerLoad, ServerNotice, ServerOrder, ServerReply, UserId,
};

/// The words of each line.
pub const ADDRESS: &str = "address";
pub const TAKEN: &str = "taken";
pub const JOINED: &str = "joined";
pub const LEFT: &str = "left";
pub const ASKED: &str = "asked";
pub const ANSWER: &str = "answer";
pub const DO: &str = "do";
pub const DONE: &str = "done";
pub const REPORT: &str = "report";
pub const STOP: &str = "stop";

/// A line a launched server writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Address(String),
    /// Another program holds the address it was told to listen on.
    Taken(String),
    Notice(ServerNotice),
    /// What came of the order of that number.
    Done(u64, Result<(), String>),
    Report(ServerLoad),
}

/// The line that tells a notice, or `None` for one this protocol does not carry.
pub fn notice_line(notice: &ServerNotice) -> Option<String> {
    match notice {
        ServerNotice::Joined { game, server, user } => {
            Some(format!("{JOINED} {game} {server} {user}"))
        }
        ServerNotice::Left { game, server, user } => Some(format!("{LEFT} {game} {server} {user}")),
        ServerNotice::Asked {
            game,
            server,
            number,
            ask,
        } => Some(format!(
            "{ASKED} {game} {server} {number} {}",
            ask_word(ask)
        )),
        ServerNotice::Done { number, done, .. } => {
            Some(format!("{DONE} {number} {}", done_word(done)))
        }
        ServerNotice::Load { load, .. } => Some(format!("{REPORT} {}", load_word(load))),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

/// The line that hands a server the coordinator's answer.
pub fn answer_line(number: u64, reply: &ServerReply) -> String {
    format!("{ANSWER} {number} {}", reply_word(reply))
}

/// The line that hands a server something to do.
pub fn order_line(number: u64, order: &ServerOrder) -> String {
    format!("{DO} {number} {}", order_word(order))
}

/// Reads a line `<word> <number> <text>`, whose text `read` reads.
fn numbered<T>(line: &str, word: &str, read: fn(&str) -> Option<T>) -> Option<(u64, T)> {
    let mut words = line.trim_end_matches(['\r', '\n']).split(' ');
    if words.next()? != word {
        return None;
    }
    let number = words.next()?.parse().ok()?;
    let text = read(words.next()?)?;
    words.next().is_none().then_some((number, text))
}

/// Reads [`answer_line`], as the server does.
pub fn parse_answer(line: &str) -> Option<(u64, ServerReply)> {
    numbered(line, ANSWER, read_reply)
}

/// Reads [`order_line`], as the server does.
pub fn parse_order(line: &str) -> Option<(u64, ServerOrder)> {
    numbered(line, DO, read_order)
}

/// Reads a line a launched server wrote.
pub fn parse(line: &str) -> Option<Said> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (word, rest) = line.split_once(' ')?;
    match word {
        ADDRESS if !rest.is_empty() && !rest.contains(' ') => Some(Said::Address(rest.to_owned())),
        TAKEN if !rest.is_empty() && !rest.contains(' ') => Some(Said::Taken(rest.to_owned())),
        JOINED | LEFT => {
            let mut parts = rest.split(' ');
            let game = GameId(parts.next()?.parse().ok()?);
            let server = ServerId(parts.next()?.parse().ok()?);
            let user = UserId(parts.next()?.parse().ok()?);
            if parts.next().is_some() {
                return None;
            }
            Some(Said::Notice(match word {
                JOINED => ServerNotice::Joined { game, server, user },
                _ => ServerNotice::Left { game, server, user },
            }))
        }
        DONE => numbered(line, DONE, read_done).map(|(number, done)| Said::Done(number, done)),
        REPORT => read_load(rest).map(Said::Report),
        ASKED => {
            let mut parts = rest.split(' ');
            let game = parts.next()?.parse().ok()?;
            let server = parts.next()?.parse().ok()?;
            let number = parts.next()?.parse().ok()?;
            let ask = read_ask(parts.next()?)?;
            if parts.next().is_some() {
                return None;
            }
            Some(Said::Notice(ServerNotice::Asked {
                game: GameId(game),
                server: ServerId(server),
                number,
                ask,
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_roles::{PlaceId, ServerAsk};

    #[test]
    fn lines_read_back() {
        let notice = ServerNotice::Left {
            game: GameId(1),
            server: ServerId(2),
            user: UserId(-3),
        };
        let line = notice_line(&notice).unwrap();
        assert_eq!(line, "left 1 2 -3");
        assert_eq!(parse(&format!("{line}\r\n")), Some(Said::Notice(notice)));
        assert_eq!(
            parse("address quic://127.0.0.1:5/sha256:ab"),
            Some(Said::Address("quic://127.0.0.1:5/sha256:ab".to_owned()))
        );
        let notice = ServerNotice::Joined {
            game: GameId(1),
            server: ServerId(2),
            user: UserId(3),
        };
        assert_eq!(notice_line(&notice).as_deref(), Some("joined 1 2 3"));
        assert_eq!(parse("joined 1 2 3"), Some(Said::Notice(notice)));
        assert_eq!(parse("left 1 2"), None);
        assert_eq!(parse("left 1 2 3 4"), None);
        assert_eq!(parse("address "), None);
        assert_eq!(
            parse("taken 127.0.0.1:5"),
            Some(Said::Taken("127.0.0.1:5".to_owned()))
        );
        assert_eq!(parse("taken "), None);
        assert_eq!(parse("hello world"), None);
    }

    #[test]
    fn an_order_its_answer_and_a_report_read_back() {
        let order = ServerOrder::Kick {
            user: UserId(-3),
            message: "out\nstop\r\n do 9 00".to_owned(),
        };
        let line = order_line(7, &order);
        assert!(line.starts_with("do 7 ") && !line.contains(['\r', '\n']));
        assert_eq!(line.split(' ').count(), 3);
        assert_eq!(parse_order(&format!("{line}\r\n")), Some((7, order)));
        for other in ["do 7", "do x 00", "do 7 zz", "stop", "done 7 00", ""] {
            assert_eq!(parse_order(other), None, "{other}");
        }
        assert_eq!(parse_order(&format!("{line} 1")), None);

        let (game, server) = (GameId(1), ServerId(2));
        let done = Err("no\nstop".to_owned());
        let notice = ServerNotice::Done {
            game,
            server,
            number: 7,
            done: done.clone(),
        };
        let line = notice_line(&notice).unwrap();
        assert!(line.starts_with("done 7 ") && !line.contains('\n'));
        assert_eq!(parse(&line), Some(Said::Done(7, done)));
        let load = ServerLoad {
            steps_per_second: 60.0,
            memory: 9,
            ..ServerLoad::default()
        };
        let notice = ServerNotice::Load {
            game,
            server,
            load: load.clone(),
        };
        let line = notice_line(&notice).unwrap();
        assert!(line.starts_with("report "));
        assert_eq!(parse(&line), Some(Said::Report(load)));
        assert_eq!(parse("report zz"), None);
        assert_eq!(parse("done 7"), None);
    }

    #[test]
    fn a_question_and_its_answer_read_back() {
        let notice = ServerNotice::Asked {
            game: GameId(1),
            server: ServerId(2),
            number: 3,
            ask: ServerAsk::Find { user: UserId(4) },
        };
        let line = notice_line(&notice).unwrap();
        assert!(line.starts_with("asked 1 2 3 "), "{line}");
        assert_eq!(parse(&line), Some(Said::Notice(notice)));
        assert_eq!(parse("asked 1 2 3 zz"), None);

        let reply = ServerReply::Found {
            place: PlaceId(5),
            job: "a job".to_owned(),
        };
        let line = answer_line(3, &reply);
        assert_eq!(parse_answer(&format!("{line}\r\n")), Some((3, reply)));
        assert_eq!(parse_answer("answer 3"), None);
        assert_eq!(parse_answer("stop"), None);
    }
}
