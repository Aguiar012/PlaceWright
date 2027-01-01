//! What a game server and its coordinator ask and answer each other when they are in
//! two processes: a [`ServerAsk`] and a [`ServerReply`], and what a server is ordered to do
//! and says of it and of itself: a [`ServerOrder`], its answer and a [`ServerLoad`]. Each
//! is one word of text that a line between two programs or a JSON body carries as it is.
//! The word is the message's frame in hexadecimal, so nothing a player or a host wrote can
//! end a line or a word. Words for people longer than an order may have do not read.

use placewright_roles::{
    hex, Destination, JoinAnswer, PlaceId, PlayerLoad, Refused, Reservation, ServerAddress,
    ServerAsk, ServerId, ServerLoad, ServerOrder, ServerReply, Teleport, TeleportError, Teleported,
    Ticket, UserId, UserRecord, LONGEST_WORDS, MOST_SEATED,
};
use placewright_transport::{decode, encode, FrameError, Message, Reader, Writer};

/// A [`ServerAsk`] as a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask(pub ServerAsk);

/// A [`ServerReply`] as a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply(pub ServerReply);

/// A [`ServerOrder`] as a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order(pub ServerOrder);

/// What came of an order as a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done(pub Result<(), String>);

/// A [`ServerLoad`] as a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Load(pub ServerLoad);

const KICK: u8 = 1;
const ANNOUNCE: u8 = 2;
const DRAIN: u8 = 3;
const CLOSE: u8 = 4;

const DONE: u8 = 1;
const NOT_DONE: u8 = 2;

const LOAD: u8 = 1;

const TELEPORT: u8 = 1;
const RESERVE: u8 = 2;
const FIND: u8 = 3;

const TELEPORTED: u8 = 1;
const RESERVED: u8 = 2;
const FOUND: u8 = 3;
const REFUSED: u8 = 4;

/// The refusals, each written as its place here.
const REFUSALS: [Refused; 5] = [
    Refused::Failure,
    Refused::NotFound,
    Refused::Ended,
    Refused::Full,
    Refused::Unauthorized,
];

/// One word for a message.
fn word(message: &impl Message) -> String {
    hex::encode(&encode(message).unwrap_or_default())
}

/// The word that says what a game server asks.
pub fn ask_word(ask: &ServerAsk) -> String {
    word(&Ask(ask.clone()))
}

/// The word that says what the coordinator answers.
pub fn reply_word(reply: &ServerReply) -> String {
    word(&Reply(reply.clone()))
}

/// Reads [`ask_word`].
pub fn read_ask(word: &str) -> Option<ServerAsk> {
    let Ask(ask) = decode(&hex::decode(word)?).ok()?;
    Some(ask)
}

/// Reads [`reply_word`].
pub fn read_reply(word: &str) -> Option<ServerReply> {
    let Reply(reply) = decode(&hex::decode(word)?).ok()?;
    Some(reply)
}

/// The word that says what a game server is ordered to do.
pub fn order_word(order: &ServerOrder) -> String {
    word(&Order(order.clone()))
}

/// Reads [`order_word`].
pub fn read_order(word: &str) -> Option<ServerOrder> {
    let Order(order) = decode(&hex::decode(word)?).ok()?;
    Some(order)
}

/// The word that says what came of an order. Why it was not done is cut to what reads.
pub fn done_word(done: &Result<(), String>) -> String {
    let cut = |why: &String| why.chars().take(LONGEST_WORDS).collect();
    word(&Done(done.as_ref().copied().map_err(cut)))
}

/// Reads [`done_word`].
pub fn read_done(word: &str) -> Option<Result<(), String>> {
    let Done(done) = decode(&hex::decode(word)?).ok()?;
    Some(done)
}

/// The word that says how a game server is doing.
pub fn load_word(load: &ServerLoad) -> String {
    word(&Load(load.clone()))
}

/// Reads [`load_word`].
pub fn read_load(word: &str) -> Option<ServerLoad> {
    let Load(load) = decode(&hex::decode(word)?).ok()?;
    Some(load)
}

/// Words for people, which are no longer than an order may have.
fn read_words(input: &mut Reader<'_>) -> Result<String, FrameError> {
    let words = input.str()?;
    if words.chars().count() > LONGEST_WORDS {
        return Err(FrameError::Payload("words too long".to_owned()));
    }
    Ok(words.to_owned())
}

fn read_user_id(input: &mut Reader<'_>) -> Result<UserId, FrameError> {
    Ok(UserId(input.u64()? as i64))
}

fn unknown(what: &str, number: u8) -> FrameError {
    FrameError::Payload(format!("{what} of kind {number}"))
}

fn write_destination(out: &mut Writer, to: &Destination) {
    let (kind, name) = match to {
        Destination::Public => (0, ""),
        Destination::Server(job) => (1, job.as_str()),
        Destination::Reserved(id) => (2, id.as_str()),
        Destination::Code(code) => (3, code.as_str()),
        Destination::NewReserved => (4, ""),
    };
    out.u8(kind);
    out.str(name);
}

fn read_destination(input: &mut Reader<'_>) -> Result<Destination, FrameError> {
    let kind = input.u8()?;
    let name = input.str()?.to_owned();
    Ok(match kind {
        0 => Destination::Public,
        1 => Destination::Server(name),
        2 => Destination::Reserved(name),
        3 => Destination::Code(name),
        4 => Destination::NewReserved,
        other => return Err(unknown("a destination", other)),
    })
}

fn write_user(out: &mut Writer, user: &UserRecord) {
    out.u64(user.user.0 as u64);
    out.str(&user.name);
    out.str(&user.display_name);
}

fn read_user(input: &mut Reader<'_>) -> Result<UserRecord, FrameError> {
    Ok(UserRecord {
        user: UserId(input.u64()? as i64),
        name: input.str()?.to_owned(),
        display_name: input.str()?.to_owned(),
    })
}

fn read_list<T>(
    input: &mut Reader<'_>,
    one: impl Fn(&mut Reader<'_>) -> Result<T, FrameError>,
) -> Result<Vec<T>, FrameError> {
    let count = input.u32()?;
    if count as usize > MOST_SEATED {
        return Err(FrameError::Payload(format!("a list of {count}")));
    }
    (0..count).map(|_| one(input)).collect()
}

impl Message for Ask {
    fn kind(&self) -> u8 {
        match &self.0 {
            ServerAsk::Teleport(_) => TELEPORT,
            ServerAsk::Reserve { .. } => RESERVE,
            ServerAsk::Find { .. } => FIND,
            _ => 0,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match &self.0 {
            ServerAsk::Teleport(teleport) => {
                out.u64(teleport.place.0);
                write_destination(out, &teleport.to);
                out.u32(teleport.players.len() as u32);
                for player in &teleport.players {
                    write_user(out, player);
                }
                out.str(&teleport.spawn);
                out.bytes(teleport.data.as_ref().map_or(&[], |hash| &hash[..]));
                out.u8(u8::from(teleport.by_server));
            }
            ServerAsk::Reserve { place } => out.u64(place.0),
            ServerAsk::Find { user } => out.u64(user.0 as u64),
            _ => {}
        }
    }

    fn decode_payload(kind: u8, input: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(Ask(match kind {
            TELEPORT => {
                ServerAsk::Teleport(Teleport {
                    place: PlaceId(input.u64()?),
                    to: read_destination(input)?,
                    players: read_list(input, read_user)?,
                    spawn: input.str()?.to_owned(),
                    data: match input.bytes()? {
                        [] => None,
                        hash => Some(hash.try_into().map_err(|_| {
                            FrameError::Payload("a hash of another length".to_owned())
                        })?),
                    },
                    by_server: input.u8()? != 0,
                })
            }
            RESERVE => ServerAsk::Reserve {
                place: PlaceId(input.u64()?),
            },
            FIND => ServerAsk::Find {
                user: UserId(input.u64()? as i64),
            },
            other => return Err(FrameError::UnknownKind(other)),
        }))
    }
}

impl Message for Reply {
    fn kind(&self) -> u8 {
        match &self.0 {
            ServerReply::Teleported(_) => TELEPORTED,
            ServerReply::Reserved(_) => RESERVED,
            ServerReply::Found { .. } => FOUND,
            ServerReply::Refused(_) => REFUSED,
            _ => 0,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match &self.0 {
            ServerReply::Teleported(went) => {
                out.u64(went.place.0);
                out.str(&went.job);
                out.str(&went.private_server);
                out.str(&went.access_code);
                out.u32(went.seats.len() as u32);
                for (user, answer) in &went.seats {
                    out.u64(user.0 as u64);
                    out.u64(answer.server.0);
                    out.str(&answer.address.0);
                    out.bytes(&answer.ticket.0);
                }
            }
            ServerReply::Reserved(reserved) => {
                out.str(&reserved.access_code);
                out.str(&reserved.private_server);
            }
            ServerReply::Found { place, job } => {
                out.u64(place.0);
                out.str(job);
            }
            ServerReply::Refused(error) => {
                let number = REFUSALS.iter().position(|why| *why == error.why);
                out.u8(number.unwrap_or(0) as u8);
                out.str(&error.message);
            }
            _ => {}
        }
    }

    fn decode_payload(kind: u8, input: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(Reply(match kind {
            TELEPORTED => ServerReply::Teleported(Teleported {
                place: PlaceId(input.u64()?),
                job: input.str()?.to_owned(),
                private_server: input.str()?.to_owned(),
                access_code: input.str()?.to_owned(),
                seats: read_list(input, |input| {
                    let user = UserId(input.u64()? as i64);
                    let answer = JoinAnswer {
                        server: ServerId(input.u64()?),
                        address: ServerAddress(input.str()?.to_owned()),
                        ticket: Ticket(input.bytes()?.to_vec()),
                    };
                    Ok((user, answer))
                })?,
            }),
            RESERVED => ServerReply::Reserved(Reservation {
                access_code: input.str()?.to_owned(),
                private_server: input.str()?.to_owned(),
            }),
            FOUND => ServerReply::Found {
                place: PlaceId(input.u64()?),
                job: input.str()?.to_owned(),
            },
            REFUSED => {
                let number = input.u8()?;
                let why = REFUSALS.get(usize::from(number)).copied();
                ServerReply::Refused(TeleportError {
                    why: why.ok_or_else(|| unknown("a refusal", number))?,
                    message: input.str()?.to_owned(),
                })
            }
            other => return Err(FrameError::UnknownKind(other)),
        }))
    }
}

impl Message for Order {
    fn kind(&self) -> u8 {
        match &self.0 {
            ServerOrder::Kick { .. } => KICK,
            ServerOrder::Announce { .. } => ANNOUNCE,
            ServerOrder::Drain { .. } => DRAIN,
            ServerOrder::Close { .. } => CLOSE,
            _ => 0,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match &self.0 {
            ServerOrder::Kick { user, message } => {
                out.u64(user.0 as u64);
                out.str(message);
            }
            ServerOrder::Announce { text } => out.str(text),
            ServerOrder::Drain { seated } => {
                out.u32(seated.len() as u32);
                seated.iter().for_each(|user| out.u64(user.0 as u64));
            }
            ServerOrder::Close { message } => out.str(message),
            _ => {}
        }
    }

    fn decode_payload(kind: u8, input: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(Order(match kind {
            KICK => ServerOrder::Kick {
                user: read_user_id(input)?,
                message: read_words(input)?,
            },
            ANNOUNCE => ServerOrder::Announce {
                text: read_words(input)?,
            },
            DRAIN => ServerOrder::Drain {
                seated: read_list(input, read_user_id)?,
            },
            CLOSE => ServerOrder::Close {
                message: read_words(input)?,
            },
            other => return Err(FrameError::UnknownKind(other)),
        }))
    }
}

impl Message for Done {
    fn kind(&self) -> u8 {
        match &self.0 {
            Ok(()) => DONE,
            Err(_) => NOT_DONE,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        if let Err(why) = &self.0 {
            out.str(why);
        }
    }

    fn decode_payload(kind: u8, input: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(Done(match kind {
            DONE => Ok(()),
            NOT_DONE => Err(read_words(input)?),
            other => return Err(FrameError::UnknownKind(other)),
        }))
    }
}

/// What stands for a ping that was not measured.
const NO_PING: u32 = u32::MAX;

fn read_player(input: &mut Reader<'_>) -> Result<PlayerLoad, FrameError> {
    Ok(PlayerLoad {
        user: read_user_id(input)?,
        ping_ms: Some(input.u32()?).filter(|ping| *ping != NO_PING),
        seconds_in: input.u64()?,
        relayed: input.u8()? != 0,
    })
}

impl Message for Load {
    fn kind(&self) -> u8 {
        LOAD
    }

    fn encode_payload(&self, out: &mut Writer) {
        let load = &self.0;
        out.f32(load.steps_per_second);
        out.f32(load.slowest_step_ms);
        out.u64(load.memory);
        out.f32(load.processor);
        out.u64(load.received_per_second);
        out.u64(load.sent_per_second);
        out.u32(load.players.len() as u32);
        for player in &load.players {
            out.u64(player.user.0 as u64);
            out.u32(player.ping_ms.unwrap_or(NO_PING));
            out.u64(player.seconds_in);
            out.u8(u8::from(player.relayed));
        }
    }

    fn decode_payload(kind: u8, input: &mut Reader<'_>) -> Result<Self, FrameError> {
        if kind != LOAD {
            return Err(FrameError::UnknownKind(kind));
        }
        Ok(Load(ServerLoad {
            steps_per_second: input.f32()?,
            slowest_step_ms: input.f32()?,
            memory: input.u64()?,
            processor: input.f32()?,
            received_per_second: input.u64()?,
            sent_per_second: input.u64()?,
            players: read_list(input, read_player)?,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What somebody might write to break out of a line or a word.
    const HOSTILE: &str = "stop\nstop\r\ndo 1 00 \u{2028}\0 \"<b>' \u{1f600}\u{202e}";

    #[test]
    fn orders_answers_and_reports_read_back_whatever_is_in_them() {
        let text = HOSTILE.to_owned();
        for order in [
            ServerOrder::Kick {
                user: UserId(-4),
                message: text.clone(),
            },
            ServerOrder::Announce { text: text.clone() },
            ServerOrder::Drain {
                seated: vec![UserId(1), UserId(-2)],
            },
            ServerOrder::Close {
                message: String::new(),
            },
        ] {
            let word = order_word(&order);
            assert!(word.bytes().all(|b| b.is_ascii_hexdigit()), "{word}");
            assert_eq!(read_order(&word), Some(order));
        }
        for done in [Ok(()), Err(text)] {
            let word = done_word(&done);
            assert!(word.bytes().all(|b| b.is_ascii_hexdigit()), "{word}");
            assert_eq!(read_done(&word), Some(done));
        }
        let player = PlayerLoad {
            user: UserId(-4),
            ping_ms: None,
            seconds_in: 90_000,
            relayed: true,
        };
        let load = ServerLoad {
            steps_per_second: 59.5,
            slowest_step_ms: 3.25,
            memory: 5_000_000_000,
            processor: 0.25,
            received_per_second: 1,
            sent_per_second: 6_000_000_000,
            players: vec![
                PlayerLoad {
                    ping_ms: Some(31),
                    relayed: false,
                    ..player.clone()
                },
                player,
            ],
        };
        assert_eq!(read_load(&load_word(&load)), Some(load));
    }

    #[test]
    fn words_too_long_and_words_of_nonsense_do_not_read() {
        let text = "\u{1f600}".repeat(LONGEST_WORDS);
        let order = ServerOrder::Announce { text: text.clone() };
        assert_eq!(read_order(&order_word(&order)), Some(order));
        let order = ServerOrder::Announce { text: text + "!" };
        assert_eq!(read_order(&order_word(&order)), None);
        // Why something was not done is cut.
        let done = read_done(&done_word(&Err("x".repeat(9_000)))).unwrap();
        assert_eq!(done.unwrap_err().len(), LONGEST_WORDS);
        let whole = load_word(&ServerLoad::default());
        for word in ["", "zz", "00", "stop", &whole[..whole.len() - 2]] {
            assert_eq!(read_order(word), None, "{word}");
            assert_eq!(read_done(word), None, "{word}");
            assert_eq!(read_load(word), None, "{word}");
        }
    }

    #[test]
    fn what_is_asked_and_answered_reads_back() {
        let teleport = |to| {
            ServerAsk::Teleport(Teleport {
                place: PlaceId(9_876_543_210_123),
                to,
                players: vec![UserRecord {
                    user: UserId(-4),
                    name: "Ada".to_owned(),
                    display_name: "Ada L".to_owned(),
                }],
                spawn: "North gate".to_owned(),
                data: Some([7; 32]),
                by_server: true,
            })
        };
        for ask in [
            teleport(Destination::Public),
            teleport(Destination::Server("job".to_owned())),
            teleport(Destination::Reserved("id".to_owned())),
            teleport(Destination::Code("code".to_owned())),
            teleport(Destination::NewReserved),
            ServerAsk::Reserve { place: PlaceId(3) },
            ServerAsk::Find { user: UserId(-9) },
        ] {
            let word = ask_word(&ask);
            assert!(!word.contains(' '), "{word}");
            assert_eq!(read_ask(&word), Some(ask));
        }
        let answer = JoinAnswer {
            server: ServerId(3),
            address: ServerAddress("quic://127.0.0.1:1/sha256:00".to_owned()),
            ticket: Ticket(vec![4, 5]),
        };
        let mut replies = vec![
            ServerReply::Teleported(Teleported {
                place: PlaceId(3),
                job: "job".to_owned(),
                private_server: "id".to_owned(),
                access_code: "code".to_owned(),
                seats: vec![(UserId(-4), answer)],
            }),
            ServerReply::Reserved(Reservation {
                access_code: "code".to_owned(),
                private_server: "id".to_owned(),
            }),
            ServerReply::Found {
                place: PlaceId(3),
                job: "job".to_owned(),
            },
        ];
        replies.extend(
            REFUSALS.map(|why| ServerReply::Refused(TeleportError::new(why, "no such place"))),
        );
        for reply in replies {
            assert_eq!(read_reply(&reply_word(&reply)), Some(reply));
        }
        assert_eq!(read_ask("zz"), None);
        assert_eq!(read_reply(""), None);
    }
}
