//! The place in `fixtures/places/19-car-driving`: two players drive a car each, and one
//! wins the round.

use placewright_script::Key;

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
