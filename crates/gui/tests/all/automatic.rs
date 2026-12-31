//! `AutomaticSize`, with layouts, limits and flexible lists. Each number is what Studio
//! made of the same objects in a frame of 1000 by 500, on a display at 175%.

use crate::support::{dim, dim2, px, World};
use placewright_core::{InstanceId, Value};

const X: u32 = 1;
const Y: u32 = 2;
const XY: u32 = 3;
const FILL: u32 = 1;

const LONG: &str = "Build a settlement worth keeping and then some more words so that this is a \
                    very long line that has to wrap at the width it is given, whatever that is, \
                    all right then";

type Made = (&'static str, Vec<(&'static str, Value)>, Vec<Piece>);

struct Piece(Made);

fn piece(class: &'static str, props: Vec<(&'static str, Value)>, inside: Vec<Piece>) -> Piece {
    Piece((class, props, inside))
}

fn frame(size: Value, automatic: u32, inside: Vec<Piece>) -> Piece {
    piece(
        "Frame",
        vec![("Size", size), automatic_size(automatic)],
        inside,
    )
}

fn automatic_size(axes: u32) -> (&'static str, Value) {
    ("AutomaticSize", Value::enum_item("AutomaticSize", axes))
}

fn auto(inside: Vec<Piece>) -> Piece {
    frame(px(0, 0), XY, inside)
}

/// A box of one size.
fn plain(size: Value) -> Piece {
    frame(size, 0, Vec::new())
}

fn words(text: &str, size: Value, automatic: u32, inside: Vec<Piece>) -> Piece {
    let props = vec![
        ("Size", size),
        automatic_size(automatic),
        ("Text", Value::string(text)),
        ("TextSize", Value::Number(20.0)),
        ("TextWrapped", Value::Bool(true)),
        ("Font", Value::enum_item("Font", 1)),
    ];
    piece("TextLabel", props, inside)
}

fn most(x: f32, y: f32) -> Piece {
    let limit = Value::Vector2([x, y]);
    piece("UISizeConstraint", vec![("MaxSize", limit)], Vec::new())
}

const NONE: f32 = f32::INFINITY;

/// A list down, or across, with its two flex alignments.
fn list(across: bool, flex: [u32; 2]) -> Piece {
    let item = |of: &str, number| Value::enum_item(of, number);
    let props = vec![
        ("FillDirection", item("FillDirection", u32::from(!across))),
        ("HorizontalFlex", item("UIFlexAlignment", flex[0])),
        ("VerticalFlex", item("UIFlexAlignment", flex[1])),
    ];
    piece("UIListLayout", props, Vec::new())
}

fn down() -> Piece {
    list(false, [0, 0])
}

fn flexible() -> Piece {
    let mode = Value::enum_item("UIFlexMode", 3);
    piece("UIFlexItem", vec![("FlexMode", mode)], Vec::new())
}

fn at(piece: Piece, position: Value, anchor: [f32; 2]) -> Piece {
    let Piece((class, mut props, inside)) = piece;
    props.push(("Position", position));
    props.push(("AnchorPoint", Value::Vector2(anchor)));
    Piece((class, props, inside))
}

fn put(w: &mut World, parent: InstanceId, Piece((class, props, inside)): Piece) -> InstanceId {
    let id = w.put(parent, class, &props);
    for piece in inside {
        put(w, id, piece);
    }
    id
}

/// Every object's corner in the frame and its size, in the order of the tree.
fn lay(piece: Piece) -> Vec<[f32; 4]> {
    let mut w = World::new();
    w.gui.scale = 1.75;
    let host = w.put(w.screen, "Frame", &[("Size", px(1000, 500))]);
    let top = put(&mut w, host, piece);
    let mut found = Vec::new();
    let mut left = vec![top];
    while let Some(id) = left.pop() {
        if w.model.is_a(id, "GuiObject") == Ok(true) {
            found.push(w.lies(id));
            let mut inside = w.model.children(id).unwrap();
            inside.reverse();
            left.extend(inside);
        }
    }
    found
}

/// Checks where a piece and what is in it lie.
#[track_caller]
fn check(piece: Piece, wanted: &[[f32; 4]]) {
    check_within(piece, wanted, 0.06);
}

/// The same for wrapped words, which may be a pixel off.
#[track_caller]
fn check_words(piece: Piece, wanted: &[[f32; 4]]) {
    check_within(piece, wanted, 1.01);
}

#[track_caller]
fn check_within(piece: Piece, wanted: &[[f32; 4]], off: f32) {
    let found = lay(piece);
    let near = |(a, b): (&[f32; 4], &[f32; 4])| a.iter().zip(b).all(|(a, b)| (a - b).abs() < off);
    let same = found.len() == wanted.len() && found.iter().zip(wanted).all(near);
    assert!(same, "lies {found:?}, and in Studio {wanted:?}");
}

#[test]
fn a_share_of_an_automatic_parent_is_of_what_else_is_in_it() {
    let row = || plain(dim2(1.0, 0, 0.0, 50));
    check(auto(vec![row()]), &[[0.0, 0.0, 0.0, 50.0]; 2]);
    // The limit alone offers nothing.
    check(
        auto(vec![most(300.0, NONE), row()]),
        &[[0.0, 0.0, 0.0, 50.0]; 2],
    );
    check(
        auto(vec![plain(px(100, 50)), row()]),
        &[[0.0, 0.0, 100.0, 50.0]; 3],
    );
    // Twice round and no more.
    check(
        auto(vec![
            plain(px(100, 50)),
            plain(dim2(0.5, 0, 0.0, 20)),
            plain(dim2(2.0, 0, 0.0, 20)),
        ]),
        &[
            [0.0, 0.0, 200.0, 50.0],
            [0.0, 0.0, 100.0, 50.0],
            [0.0, 0.0, 50.0, 20.0],
            [0.0, 0.0, 200.0, 20.0],
        ],
    );
    let middle = at(plain(px(100, 100)), dim2(0.5, 0, 0.5, 0), [0.5; 2]);
    check(
        auto(vec![middle]),
        &[[0.0, 0.0, 75.0, 75.0], [-25.0, -25.0, 100.0, 100.0]],
    );
}

#[test]
fn a_list_offers_its_items_all_the_room_there_is() {
    let row = |share| plain(dim2(share, 0, 0.0, 50));
    check(auto(vec![down(), row(1.0)]), &[[0.0, 0.0, 1000.0, 50.0]; 2]);
    check(
        auto(vec![down(), row(0.5)]),
        &[[0.0, 0.0, 500.0, 50.0], [0.0, 0.0, 250.0, 50.0]],
    );
    check(
        auto(vec![most(300.0, NONE), down(), row(1.0)]),
        &[[0.0, 0.0, 300.0, 50.0]; 2],
    );
    // What is in it may take it past its limit, and is then a share of the limit.
    check(
        auto(vec![most(300.0, NONE), down(), row(1.5)]),
        &[[0.0, 0.0, 450.0, 50.0]; 2],
    );
    check(
        auto(vec![list(true, [0, 0]), row(1.0), plain(px(100, 50))]),
        &[
            [0.0, 0.0, 1200.0, 50.0],
            [0.0, 0.0, 1100.0, 50.0],
            [1100.0, 0.0, 100.0, 50.0],
        ],
    );
    // Lists in lists, and an automatic object between, which offers it on.
    let nested = |outer: Vec<Piece>| {
        let mut inside = outer;
        inside.push(auto(vec![down(), plain(dim2(1.0, 0, 0.0, 50))]));
        auto(inside)
    };
    check(nested(vec![down()]), &[[0.0, 0.0, 1000.0, 50.0]; 3]);
    check(nested(vec![]), &[[0.0, 0.0, 1000.0, 50.0]; 3]);
    check(
        nested(vec![most(300.0, NONE)]),
        &[[0.0, 0.0, 300.0, 50.0]; 3],
    );
    check(
        at(nested(vec![]), px(400, 0), [0.0; 2]),
        &[[400.0, 0.0, 600.0, 50.0]; 3],
    );
}

#[test]
fn what_is_in_a_box_counts_unless_a_list_placed_the_box() {
    let holder = |size, automatic| frame(size, automatic, vec![plain(px(100, 20))]);
    check(
        auto(vec![holder(px(50, 50), 0)]),
        &[
            [0.0, 0.0, 100.0, 50.0],
            [0.0, 0.0, 50.0, 50.0],
            [0.0, 0.0, 100.0, 20.0],
        ],
    );
    check(
        auto(vec![holder(dim2(1.0, 0, 0.0, 0), Y)]),
        &[[0.0, 0.0, 100.0, 20.0]; 3],
    );
    check(
        auto(vec![
            most(80.0, NONE),
            down(),
            holder(dim2(1.0, 0, 0.0, 0), Y),
        ]),
        &[
            [0.0, 0.0, 80.0, 20.0],
            [0.0, 0.0, 80.0, 20.0],
            [0.0, 0.0, 100.0, 20.0],
        ],
    );
    // A list in a box as wide as its parent will be has all the room there is.
    let row = frame(
        dim2(1.0, 0, 0.0, 0),
        Y,
        vec![down(), plain(dim2(1.0, 0, 0.0, 30))],
    );
    check(auto(vec![row]), &[[0.0, 0.0, 1000.0, 30.0]; 3]);
}

#[test]
fn a_list_that_fills_keeps_to_the_limits_of_its_items() {
    let fill = || list(false, [FILL, 0]);
    // The lobby's menu: a banner as wide as its limit, and a card with a lesser one.
    let banner = piece(
        "Frame",
        vec![
            ("Size", dim2(1.0, 0, 0.0947, 0)),
            ("SizeConstraint", Value::enum_item("SizeConstraint", 1)),
        ],
        vec![],
    );
    let menu = auto(vec![
        list(false, [FILL, 0]),
        auto(vec![most(680.0, NONE), fill(), banner]),
        auto(vec![
            most(520.0, NONE),
            frame(dim2(1.0, 0, 0.0, 0), Y, vec![plain(px(100, 40))]),
        ]),
    ]);
    check(
        menu,
        &[
            [0.0, 0.0, 680.0, 104.4],
            [0.0, 0.0, 680.0, 64.4],
            [0.0, 0.0, 680.0, 64.4],
            [0.0, 64.4, 520.0, 40.0],
            [0.0, 64.4, 520.0, 40.0],
            [0.0, 64.4, 100.0, 40.0],
        ],
    );
    // One that is wider than the room is narrowed to it.
    let limited = frame(px(50, 20), 0, vec![most(200.0, NONE)]);
    check(
        frame(px(400, 100), 0, vec![fill(), limited, plain(px(600, 20))]),
        &[
            [0.0, 0.0, 400.0, 100.0],
            [0.0, 0.0, 200.0, 20.0],
            [0.0, 20.0, 400.0, 20.0],
        ],
    );
}

#[test]
fn what_an_item_cannot_take_goes_to_the_others() {
    let row = |first: Piece| {
        let inside = vec![list(true, [FILL, 0]), first, plain(px(40, 10))];
        frame(px(200, 20), 0, inside)
    };
    let host = [0.0, 0.0, 200.0, 20.0];
    check(
        row(plain(px(20, 10))),
        &[host, [0.0, 0.0, 90.0, 10.0], [90.0, 0.0, 110.0, 10.0]],
    );
    check(
        row(frame(px(20, 10), 0, vec![most(50.0, NONE)])),
        &[host, [0.0, 0.0, 50.0, 10.0], [50.0, 0.0, 150.0, 10.0]],
    );
    let least = piece(
        "UISizeConstraint",
        vec![("MinSize", Value::Vector2([180.0, 0.0]))],
        vec![],
    );
    check(
        row(frame(px(300, 10), 0, vec![least])),
        &[host, [0.0, 0.0, 180.0, 10.0], [180.0, 0.0, 20.0, 10.0]],
    );
    // An automatic list shrinks its items to its limit and does not make them grow.
    let grown = |first| {
        auto(vec![
            most(300.0, NONE),
            list(true, [FILL, 0]),
            plain(first),
            plain(px(100, 50)),
        ])
    };
    check(
        grown(dim2(1.0, 0, 0.0, 50)),
        &[
            [0.0, 0.0, 300.0, 50.0],
            [0.0, 0.0, 225.0, 50.0],
            [225.0, 0.0, 75.0, 50.0],
        ],
    );
    check(
        grown(px(50, 50)),
        &[
            [0.0, 0.0, 150.0, 50.0],
            [0.0, 0.0, 50.0, 50.0],
            [50.0, 0.0, 100.0, 50.0],
        ],
    );
}

#[test]
fn lists_and_grids_break_at_the_room_there_is() {
    let wraps = piece(
        "UIListLayout",
        vec![
            ("FillDirection", Value::enum_item("FillDirection", 0)),
            ("Wraps", Value::Bool(true)),
        ],
        vec![],
    );
    let item = |x| plain(px(x, 50));
    check(
        auto(vec![
            most(300.0, NONE),
            wraps,
            item(200),
            item(200),
            item(50),
        ]),
        &[
            [0.0, 0.0, 250.0, 100.0],
            [0.0, 0.0, 200.0, 50.0],
            [0.0, 50.0, 200.0, 50.0],
            [200.0, 50.0, 50.0, 50.0],
        ],
    );
    let cells = vec![("CellSize", px(100, 40)), ("CellPadding", px(5, 5))];
    let mut inside = vec![piece("UIGridLayout", cells, vec![])];
    inside.extend((0..12).map(|_| plain(px(0, 0))));
    assert_eq!(lay(auto(inside))[0], [0.0, 0.0, 940.0, 85.0]);
}

#[test]
fn words_wrap_at_the_room_there_is_and_not_at_what_they_asked_for() {
    let none = || px(0, 0);
    check_words(words(LONG, none(), XY, vec![]), &[[0.0, 0.0, 976.0, 40.0]]);
    check_words(
        words(LONG, none(), XY, vec![most(300.0, NONE)]),
        &[[0.0, 0.0, 294.0, 100.0]],
    );
    check_words(
        auto(vec![most(300.0, NONE), words(LONG, none(), XY, vec![])]),
        &[[0.0, 0.0, 294.0, 100.0]; 2],
    );
    check_words(
        at(
            words(LONG, none(), XY, vec![]),
            dim2(0.5, 0, 0.0, 0),
            [0.5, 0.0],
        ),
        &[[254.5, 0.0, 491.0, 60.0]],
    );
    // Words as wide as a parent that is to be as wide as they are.
    check_words(
        auto(vec![words("hello", dim2(1.0, 0, 0.0, 0), Y, vec![])]),
        &[[0.0, 0.0, 38.0, 20.0]; 2],
    );
    check_words(
        auto(vec![
            down(),
            words("hello", dim2(1.0, 0, 0.0, 0), Y, vec![]),
        ]),
        &[[0.0, 0.0, 1000.0, 20.0]; 2],
    );
    let tall = lay(frame(
        none(),
        X,
        vec![words("hello", none(), XY, vec![plain(px(100, 50))])],
    ));
    assert_eq!(tall[1], [0.0, 0.0, 100.0, 50.0]);
}

#[test]
fn words_a_flexible_list_narrows_are_as_tall_as_they_then_need() {
    let some = &LONG[..60];
    let row = |label| {
        let inside = vec![list(true, [0, 0]), plain(px(50, 50)), label];
        frame(px(200, 0), Y, inside)
    };
    for automatic in [Y, XY] {
        check_words(
            row(words(some, px(0, 0), automatic, vec![flexible()])),
            &[
                [0.0, 0.0, 200.0, 80.0],
                [0.0, 0.0, 50.0, 50.0],
                [50.0, 0.0, 150.0, 80.0],
            ],
        );
    }
    check_words(
        row(auto(vec![
            flexible(),
            down(),
            words(some, px(0, 0), XY, vec![]),
        ])),
        &[
            [0.0, 0.0, 200.0, 80.0],
            [0.0, 0.0, 50.0, 50.0],
            [50.0, 0.0, 150.0, 80.0],
            [50.0, 0.0, 146.0, 80.0],
        ],
    );
}

#[test]
fn a_scale_makes_the_room_larger_too() {
    let twice = || piece("UIScale", vec![("Scale", Value::Number(2.0))], vec![]);
    check(
        auto(vec![twice(), down(), plain(dim2(1.0, 0, 0.0, 50))]),
        &[[0.0, 0.0, 2000.0, 100.0]; 2],
    );
    check(
        auto(vec![
            twice(),
            most(200.0, NONE),
            down(),
            plain(dim2(1.0, 0, 0.0, 50)),
        ]),
        &[[0.0, 0.0, 400.0, 100.0]; 2],
    );
}

#[test]
fn padding_is_round_what_is_inside() {
    let padded = |more: Vec<Piece>| {
        let sides = vec![
            ("PaddingLeft", dim(0.0, 10)),
            ("PaddingRight", dim(0.0, 20)),
            ("PaddingTop", dim(0.0, 3)),
            ("PaddingBottom", dim(0.0, 4)),
        ];
        let mut inside = vec![piece("UIPadding", sides, vec![])];
        inside.extend(more);
        inside.push(plain(dim2(1.0, 0, 0.0, 50)));
        auto(inside)
    };
    check(
        padded(vec![most(300.0, NONE), down()]),
        &[[0.0, 0.0, 300.0, 57.0], [10.0, 3.0, 270.0, 50.0]],
    );
    check(
        padded(vec![plain(px(100, 50))]),
        &[
            [0.0, 0.0, 130.0, 57.0],
            [10.0, 3.0, 100.0, 50.0],
            [10.0, 3.0, 100.0, 50.0],
        ],
    );
}

#[test]
fn a_cell_of_a_table_is_as_wide_as_the_widest_line_in_it() {
    let line = |text| words(text, px(0, 0), XY, vec![]);
    let lines = vec![
        list(false, [FILL, 0]),
        line("Rowanvik"),
        line("Community - seed 465449"),
    ];
    let side = |name| (name, dim(0.0, 12));
    let sides = ["PaddingLeft", "PaddingRight", "PaddingTop", "PaddingBottom"].map(side);
    let padded = auto(vec![
        piece("UIPadding", sides.to_vec(), vec![]),
        auto(lines),
    ]);
    check(
        frame(dim2(0.309, 0, 0.0, 0), Y, vec![list(true, [0, 0]), padded]),
        &[
            [0.0, 0.0, 309.0, 64.0],
            [0.0, 0.0, 234.0, 64.0],
            [12.0, 12.0, 210.0, 40.0],
            [12.0, 12.0, 210.0, 20.0],
            [12.0, 32.0, 210.0, 20.0],
        ],
    );
}

#[test]
fn an_automatic_side_is_not_negative() {
    let spot = |piece| at(piece, px(100, 50), [0.0, 0.0]);
    let back = |automatic, inside| spot(frame(px(-40, -20), automatic, inside));
    check(back(XY, vec![]), &[[100.0, 50.0, 0.0, 0.0]]);
    check(
        back(XY, vec![plain(px(30, 10)), plain(dim2(0.5, 0, 0.5, 0))]),
        &[
            [100.0, 50.0, 30.0, 10.0],
            [100.0, 50.0, 30.0, 10.0],
            [100.0, 50.0, 15.0, 5.0],
        ],
    );
    check(
        back(X, vec![plain(px(30, 10))]),
        &[[100.0, 50.0, 30.0, -20.0], [100.0, 30.0, 30.0, 10.0]],
    );
}

#[test]
fn an_automatic_parent_reaches_to_the_corner_of_a_negative_size() {
    let back = |inside| at(frame(px(-20, -10), 0, inside), px(50, 40), [0.0, 0.0]);
    check(
        auto(vec![back(vec![])]),
        &[[0.0, 0.0, 50.0, 40.0], [50.0, 40.0, -20.0, -10.0]],
    );
    check(
        auto(vec![back(vec![plain(px(60, 60))])]),
        &[
            [0.0, 0.0, 110.0, 100.0],
            [50.0, 40.0, -20.0, -10.0],
            [30.0, 30.0, 60.0, 60.0],
        ],
    );
}
