//! The place in `fixtures/places/19-car-driving`: two players drive a car each, and one
//! wins the round.

use std::cell::Cell;

use placewright_script::Key;
use placewright_testkit::links::{Bunched, CountReceived, Lossy, Narrow};

use super::*;

const PLACE_FILE: &str = "19-car-driving/CarDriving.rbxlx";

/// The place with these players in it, each at the wheel of the car beside its name.
fn driving(seats: &[(&str, &str)]) -> Game {
    let mut game = Game::new(places::load(PLACE_FILE));
    for (name, _) in seats {
        game.join(name);
    }
    game.frames(60);
    for (name, car) in seats {
        game.server.run_source(
            "sit",
            &format!("workspace.Cars['{car}'].DriverSeat:Sit(workspace.{name}.Humanoid)"),
        );
    }
    game.frames(30);
    game
}

/// Where a tree has the car's chassis.
fn chassis(model: &DataModel, car: &str) -> [f32; 3] {
    let part = find(model, &format!("Workspace.Cars.{car}.Chassis")).unwrap();
    model.read(part).cframe("CFrame").unwrap().position
}

fn ask_server(game: &Game, source: &str) -> String {
    let before = game.server_output.borrow().len();
    game.server.run_source("ask", source);
    game.server_printed().split_off(before).join(" ")
}

#[test]
fn two_players_drive_a_car_each() {
    let seats = [("Ada", "Red Car"), ("Bob", "Blue Car")];
    let mut game = driving(&seats);
    let starts = seats.map(|(_, car)| chassis(&game.model(0), car));
    for index in 0..seats.len() {
        game.push_input(index, InputEvent::KeyDown(Key::W));
    }
    game.frames(120);
    for ((name, car), start) in seats.into_iter().zip(starts) {
        let driver = format!(
            "local rider = workspace.Cars['{car}'].DriverSeat.Occupant
            print(rider and rider.Parent.Name)"
        );
        assert_eq!(ask_server(&game, &driver), name);
        // Its driver, the other player and the server all have it well on its way.
        let server = game.server.runtime().model().borrow();
        for model in [&*game.model(0), &*game.model(1), &*server] {
            let gone = across(chassis(model, car), start);
            assert!(gone > 40.0, "{car} went {gone}");
        }
    }
}

#[test]
fn the_tenth_coin_wins_and_the_round_starts_again() {
    let mut game = driving(&[("Ada", "Red Car")]);
    let start = chassis(&game.model(0), "Red Car");
    // Ten coins in a row before the car.
    game.server.run_source(
        "row",
        "local ahead = workspace.Cars['Red Car']:GetPivot()
        for index, coin in workspace.Coins:GetChildren() do
            if index <= 10 then
                coin.CFrame = ahead * CFrame.new(0, 3, -10 - index * 7)
            else
                coin.Position += Vector3.new(0, 200, 0)
            end
        end",
    );
    game.push_input(0, InputEvent::KeyDown(Key::W));
    let shown = |game: &Game, path: &str, property: &str| {
        let model = game.model(0);
        let label = find(&model, &format!("Players.Ada.PlayerGui.Hud.{path}")).unwrap();
        model.get(label, property).unwrap()
    };
    let mut frames = 0;
    while shown(&game, "Win", "Visible") != Value::Bool(true) {
        game.frames(1);
        frames += 1;
        assert!(frames < 300, "nobody won");
    }
    game.push_input(0, InputEvent::KeyUp(Key::W));
    game.frames(5);
    let text = |words: &str| Value::String(words.into());
    assert_eq!(shown(&game, "Win", "Text"), text("You win"));
    assert_eq!(shown(&game, "Coins.Count", "Text"), text("10 / 10"));

    game.frames(400);
    assert_eq!(shown(&game, "Win", "Visible"), Value::Bool(false));
    assert_eq!(shown(&game, "Coins.Count", "Text"), text("0 / 10"));
    let gone = across(chassis(&game.model(0), "Red Car"), start);
    assert!(gone < 1.0, "the car is {gone} from its place on the grid");
    let left = "print(workspace.Cars['Red Car'].DriverSeat.Occupant, workspace.Ada.Humanoid.Sit)";
    assert_eq!(ask_server(&game, left), "nil false");
}

/// How the red car rode, as its driver's client has it.
#[derive(Debug)]
struct Ride {
    /// The least its up vector pointed up.
    upright: f32,
    /// How fast it ever rose or fell, in studs a second.
    bounce: f32,
    gone: f32,
    /// How fast it moves at the end.
    speed: f32,
}

/// The red car with its driver in it, driven for a second, which keeps it off the barriers,
/// and let go for five, or never driven, on a client whose frames owe the steps `owed` gives
/// in turn. The server keeps its own pace.
fn ride(owed: &[u32], driven: bool) -> Ride {
    let mut game = driving(&[("Ada", "Red Car")]);
    let start = chassis(&game.model(0), "Red Car");
    let mut ride = Ride {
        upright: 1.0,
        bounce: 0.0,
        gone: 0.0,
        speed: 0.0,
    };
    let mut owed = owed.iter().copied().cycle();
    if driven {
        game.push_input(0, InputEvent::KeyDown(Key::W));
    }
    let mut ran = 0;
    while ran < 360 {
        if ran >= 60 {
            game.push_input(0, InputEvent::KeyUp(Key::W));
        }
        let passed = owed.next().unwrap();
        for _ in 0..passed {
            game.server.pump_steps(1);
        }
        // As `Pace` has it: a client goes on from a long stall and does not catch up.
        let steps = passed.min(15);
        let client = &mut game.clients[0].client;
        client.frame(steps, f64::from(steps) / 60.0).unwrap();
        ran += steps;
        let model = game.model(0);
        let part = model.read(find(&model, "Workspace.Cars.Red Car.Chassis").unwrap());
        let velocity = part.vector("AssemblyLinearVelocity").unwrap();
        ride.upright = (ride.upright).min(part.cframe("CFrame").unwrap().rotation[1][1]);
        ride.bounce = ride.bounce.max(velocity[1].abs());
        ride.speed = velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
    }
    ride.gone = across(chassis(&game.model(0), "Red Car"), start);
    ride
}

#[test]
fn a_car_stays_on_its_wheels_at_any_frame_rate() {
    for driven in [false, true] {
        let smooth = ride(&[1], driven);
        // 15 and 4 frames a second, uneven ones, and stalls of a second and a half.
        for owed in [&[4][..], &[15], &[6, 30, 9, 14, 7, 11], &[8, 6, 90, 12]] {
            let slow = ride(owed, driven);
            let what = format!("driven {driven}, {owed:?}: {slow:?}, and at 60: {smooth:?}");
            assert!(slow.upright > 0.99, "{what}");
            assert!(slow.bounce < 1.0, "{what}");
            assert!(slow.speed < 1.0, "{what}");
            // The pedal is held for whole frames, so not for quite as long.
            assert!((slow.gone - smooth.gone).abs() < 40.0, "{what}");
        }
    }
}

/// The place with Ada in the red car, over a link `wrap` puts round theirs.
fn driving_over(wrap: impl FnOnce(LoopbackConnection) -> Box<dyn Connection>) -> Game {
    let mut game = Game::new(places::load(PLACE_FILE));
    game.join_with("Ada", wrap);
    game.frames(60);
    game.server.run_source(
        "sit",
        "workspace.Cars['Red Car'].DriverSeat:Sit(workspace.Ada.Humanoid)",
    );
    game.frames(30);
    game
}

/// How many of nine coins in a row the red car takes, over a link `wrap` puts round its
/// driver's, on a client whose frames run so many steps each.
fn taken(steps: u32, wrap: impl FnOnce(LoopbackConnection) -> Box<dyn Connection>) -> String {
    let mut game = driving_over(wrap);
    game.server.run_source(
        "row",
        "local ahead = workspace.Cars['Red Car']:GetPivot()
        for index, coin in workspace.Coins:GetChildren() do
            if index <= 9 then
                coin.CFrame = ahead * CFrame.new(0, 3, -20 - index * 11)
            else
                coin.Position += Vector3.new(0, 200, 0)
            end
        end",
    );
    game.push_input(0, InputEvent::KeyDown(Key::W));
    for _ in 0..240 / steps {
        for _ in 0..steps {
            game.server.pump_steps(1);
        }
        let client = &mut game.clients[0].client;
        client.frame(steps, f64::from(steps) / 60.0).unwrap();
    }
    game.frames(5);
    ask_server(&game, "print(game.Players.Ada.leaderstats.Coins.Value)")
}

#[test]
fn a_car_takes_the_coins_it_drives_through_at_any_frame_rate_and_over_any_link() {
    // How many of the client's words the link lets go together, in turn.
    const BUNCHES: [usize; 4] = [1, 6, 2, 9];
    for steps in [1, 8] {
        assert_eq!(taken(steps, |link| Box::new(link)), "9", "{steps} steps");
        let poor = taken(steps, |link| {
            Box::new(Lossy::new(Bunched::new(link, &BUNCHES)))
        });
        assert_eq!(poor, "9", "{steps} steps, over a poor link");
    }
}

/// What the server says to Bob in a second, in bytes, while Ada stands about, or sits in a
/// car, or drives past him.
fn told_in_a_second(seats: &[(&str, &str)], driven: bool) -> u64 {
    let mut game = driving(seats);
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let kept = Rc::clone(&counts);
    if seats.is_empty() {
        game.join("Ada");
    }
    game.join_with("Bob", |inner| {
        Box::new(CountReceived {
            inner,
            counts: kept,
        })
    });
    if driven {
        game.push_input(0, InputEvent::KeyDown(Key::W));
    }
    game.frames(120);
    *counts.borrow_mut() = (0, 0, 0);
    game.frames(60);
    let (_, datagrams, reliable) = *counts.borrow();
    datagrams + reliable
}

#[test]
fn a_car_is_told_of_as_one_body_and_one_that_stands_hardly_at_all() {
    let seats = [("Ada", "Red Car")];
    let stands = told_in_a_second(&[], false);
    let taken = told_in_a_second(&seats, false);
    let driven = told_in_a_second(&seats, true);
    println!("{stands} bytes a second while the cars stand, {taken} with a player in one, {driven} while it is driven");
    assert!(stands < 300, "{stands} bytes a second");
    assert!(taken < 300, "{taken} bytes a second");
    assert!(driven < 10_000, "{driven} bytes a second");
}

#[test]
fn every_part_of_a_car_goes_with_it_on_another_players_screen() {
    let mut game = driving(&[("Ada", "Red Car"), ("Bob", "Blue Car")]);
    let offsets = |model: &DataModel| -> Vec<(String, CFrame)> {
        let car = find(model, "Workspace.Cars.Red Car").unwrap();
        let place = |part| model.read(part).cframe("CFrame").unwrap();
        let chassis = place(find(model, "Workspace.Cars.Red Car.Chassis").unwrap());
        let parts = model.descendants(car).unwrap().into_iter();
        parts
            .filter(|part| model.read(*part).is("BasePart"))
            .map(|part| {
                let name = model.name(part).unwrap().to_string();
                (name, chassis.inverse().times(&place(part)))
            })
            .collect()
    };
    let near = |a: &CFrame, b: &CFrame| across(a.position, b.position) < 0.05;
    let start = chassis(&game.model(1), "Red Car");
    game.push_input(0, InputEvent::KeyDown(Key::W));
    for _ in 0..6 {
        game.frames(20);
        let server = offsets(&game.server.runtime().model().borrow());
        let seen = offsets(&game.model(1));
        assert_eq!(server.len(), seen.len());
        for ((name, has), (_, sees)) in server.iter().zip(&seen) {
            // The wheels are turned by each player's own script, and stay where they are.
            assert!(near(has, sees), "{name}: {has:?}, and Bob sees {sees:?}");
        }
    }
    assert!(across(chassis(&game.model(1), "Red Car"), start) > 40.0);
}

#[test]
fn a_car_that_nobody_drives_stands_where_it_is() {
    let mut game = driving(&[]);
    game.join("Ada");
    game.frames(120);
    let cars = ["Red Car", "Blue Car"];
    let at = |game: &Game| cars.map(|car| chassis(&game.server.runtime().model().borrow(), car));
    let before = at(&game);
    game.frames(600);
    for (before, after) in before.into_iter().zip(at(&game)) {
        let gone = across(before, after);
        assert!(gone < 0.01, "{gone} studs in ten seconds");
    }
}

/// The server says nothing of where a player in a seat is, as the seat has them: one who
/// gets out far from where they got in is there at once, and does not slide there.
#[test]
fn a_player_who_gets_out_of_a_car_is_beside_it_on_another_players_screen() {
    let mut game = driving(&[("Ada", "Red Car"), ("Bob", "Blue Car")]);
    let root = |model: &DataModel| {
        let part = find(model, "Workspace.Ada.HumanoidRootPart").unwrap();
        model.read(part).cframe("CFrame").unwrap().position
    };
    let start = root(&game.model(1));
    game.push_input(0, InputEvent::KeyDown(Key::W));
    game.frames(150);
    game.push_input(0, InputEvent::KeyUp(Key::W));
    game.frames(200);
    game.server
        .run_source("out", "workspace.Ada.Humanoid.Sit = false");
    for frame in 0..60 {
        game.frames(1);
        let (is, seen) = (
            root(&game.server.runtime().model().borrow()),
            root(&game.model(1)),
        );
        assert!(across(is, start) > 40.0);
        // They are put beside the car and drop to the ground first, seen a moment later.
        let off = across(is, seen);
        assert!(off < if frame < 30 { 8.0 } else { 0.5 }, "{frame}: {off}");
    }
}

/// A phone's browser draws 15 frames a second and is sent 200,000 bytes a second. Its player
/// gets into a car and drives: the server and the other player have the car where the phone
/// does, and it takes the coins.
#[test]
fn a_car_driven_from_a_slow_phone_is_where_the_phone_has_it() {
    const STEPS: u32 = 4;
    let mut game = Game::new(places::load(PLACE_FILE));
    let bytes = Rc::new(Cell::new(usize::MAX));
    let link = Rc::clone(&bytes);
    game.join_with("Ada", |inner| Box::new(Narrow::new(inner, link)));
    game.join("Bob");
    game.frames(60);
    bytes.set(200_000 / 15);
    let frames = |game: &mut Game, count: u32| {
        for _ in 0..count {
            for _ in 0..STEPS {
                game.server.pump_steps(1);
                game.clients[1].client.frame(1, 1.0 / 60.0).unwrap();
            }
            let phone = &mut game.clients[0].client;
            phone.frame(STEPS, f64::from(STEPS) / 60.0).unwrap();
        }
    };
    // They stand about first, as people do.
    frames(&mut game, 75);
    game.server.run_source(
        "sit",
        "workspace.Cars['Red Car'].DriverSeat:Sit(workspace.Ada.Humanoid)
        local ahead = workspace.Cars['Red Car']:GetPivot()
        for index, coin in workspace.Coins:GetChildren() do
            if index <= 9 then
                coin.CFrame = ahead * CFrame.new(0, 3, -20 - index * 11)
            else
                coin.Position += Vector3.new(0, 200, 0)
            end
        end",
    );
    frames(&mut game, 15);
    let start = chassis(&game.model(0), "Red Car");
    game.push_input(0, InputEvent::KeyDown(Key::W));
    frames(&mut game, 60);
    game.push_input(0, InputEvent::KeyUp(Key::W));
    frames(&mut game, 45);
    let phone = chassis(&game.model(0), "Red Car");
    assert!(across(phone, start) > 100.0, "{phone:?} from {start:?}");
    let server = chassis(&game.server.runtime().model().borrow(), "Red Car");
    let other = chassis(&game.model(1), "Red Car");
    for (who, has) in [("the server", server), ("the other player", other)] {
        assert!(
            across(has, phone) < 5.0,
            "{who} has {has:?}, and the phone {phone:?}"
        );
    }
    let coins = ask_server(&game, "print(game.Players.Ada.leaderstats.Coins.Value)");
    assert_eq!(coins, "9");
}
