//! Fields, methods, sums and constructors of values.

use std::ffi::c_int;

use mlua::ffi::lua_State;
use mlua::Table;
use placewright_core::value::vector::{between, cross, dot};
use placewright_core::value::{CFrame, UDim, UDim2};
use placewright_core::Value;

use super::stack::{try_out, Call, LEFT, VALUE_METHODS};
use super::{Host, Quick};
use crate::values::value_methods::{frame_of_axes, frame_of_numbers, is_method};
use crate::values::{plain_field, sum, Operand, Sum};

unsafe extern "C-unwind" fn index(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let mut call = unsafe { Call::new(state) };
    let found = {
        let Some(key) = call.text(2) else {
            return LEFT;
        };
        match (call.vector(1), call.value(1)) {
            (Some(v), _) => plain_field(&Value::Vector3(v), key.text),
            (None, Some(value)) => plain_field(value, key.text),
            (None, None) => return LEFT,
        }
    };
    if found.is_some() {
        return call.give(found);
    }
    // The glue keeps the function of a name once it made it, whatever values have it.
    let has = call.text(2).is_some_and(|key| match call.value(1) {
        Some(Value::Other(_)) => false,
        Some(value) => is_method(value, key.text),
        None => is_method(&Value::Vector3([0.0; 3]), key.text),
    });
    if has && call.push_kept(VALUE_METHODS, 2) {
        return call.done();
    }
    LEFT
}

const SUMS: [(&str, Sum); 6] = [
    ("add", Sum::Add),
    ("sub", Sum::Sub),
    ("mul", Sum::Mul),
    ("div", Sum::Div),
    ("idiv", Sum::WholeDiv),
    ("unm", Sum::Minus),
];

unsafe extern "C-unwind" fn add_up(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let call = unsafe { Call::new(state) };
    let Some((_, how)) = SUMS.get(call.extra()) else {
        return LEFT;
    };
    let made = sum(*how, &call.operand(1), &call.operand(2));
    call.give(made)
}

/// Works out a value from the arguments, or gives `None` if they are not plain.
type Make = fn(&Call) -> Option<Value>;

/// The frame a method is called on, given no more than `most` arguments.
fn frame(call: &Call, most: usize) -> Option<CFrame> {
    match call.value(1)? {
        Value::CFrame(frame) if call.count() <= most + 1 => Some(*frame),
        _ => None,
    }
}

fn frame_at(call: &Call, index: usize) -> Option<CFrame> {
    match call.value(index)? {
        Value::CFrame(frame) => Some(*frame),
        _ => None,
    }
}

/// A method of a frame that takes one vector and gives one.
fn turned(call: &Call, how: fn(&CFrame, [f32; 3]) -> [f32; 3]) -> Option<Value> {
    Some(Value::Vector3(how(&frame(call, 1)?, call.vector(2)?)))
}

const METHODS: [(&str, Make); 10] = [
    ("Dot", |call| {
        let product = match (call.operand(1), call.operand(2)) {
            (Operand::Vector3(a), Operand::Vector3(b)) => dot(a, b),
            (Operand::Vector2(a), Operand::Vector2(b)) => dot(a, b),
            _ => return None,
        };
        Some(Value::Number(f64::from(product)))
    }),
    ("Cross", |call| {
        Some(Value::Vector3(cross(call.vector(1)?, call.vector(2)?)))
    }),
    ("Lerp", |call| {
        let share = call.number(3)?;
        Some(match (call.operand(1), call.operand(2)) {
            (Operand::Vector3(a), Operand::Vector3(b)) => {
                Value::Vector3(between(a, b, share as f32))
            }
            (Operand::Vector2(a), Operand::Vector2(b)) => {
                Value::Vector2(between(a, b, share as f32))
            }
            (Operand::CFrame(a), Operand::CFrame(b)) => Value::CFrame(a.lerp(&b, share)),
            (Operand::Other, Operand::Other) => match (call.value(1)?, call.value(2)?) {
                (Value::Color3(a), Value::Color3(b)) => {
                    Value::Color3(between(*a, *b, share as f32))
                }
                _ => return None,
            },
            _ => return None,
        })
    }),
    ("Inverse", |call| {
        Some(Value::CFrame(frame(call, usize::MAX - 1)?.inverse()))
    }),
    ("ToWorldSpace", |call| {
        Some(Value::CFrame(frame(call, 1)?.times(&frame_at(call, 2)?)))
    }),
    ("ToObjectSpace", |call| {
        let own = frame(call, 1)?.inverse();
        Some(Value::CFrame(own.times(&frame_at(call, 2)?)))
    }),
    ("PointToWorldSpace", |call| {
        turned(call, CFrame::point_to_world)
    }),
    ("PointToObjectSpace", |call| {
        turned(call, CFrame::point_to_object)
    }),
    ("VectorToWorldSpace", |call| {
        turned(call, CFrame::vector_to_world)
    }),
    ("VectorToObjectSpace", |call| {
        turned(call, CFrame::vector_to_object)
    }),
];

/// The number at a place, zero for one left out.
fn number(call: &Call, index: usize) -> Option<f64> {
    match call.number(index) {
        None if call.is_nil(index) => Some(0.0),
        given => given,
    }
}

fn float(call: &Call, index: usize) -> Option<f32> {
    Some(number(call, index)? as f32)
}

fn floats<const N: usize>(call: &Call) -> Option<[f32; N]> {
    let mut all = [0.0; N];
    for (index, n) in all.iter_mut().enumerate() {
        *n = float(call, index + 1)?;
    }
    Some(all)
}

fn angles(call: &Call) -> Option<[f64; 3]> {
    Some([number(call, 1)?, number(call, 2)?, number(call, 3)?])
}

fn udim(call: &Call, scale: Option<usize>, offset: Option<usize>) -> Option<UDim> {
    Some(UDim {
        scale: scale.map_or(Some(0.0), |index| float(call, index))?,
        offset: offset.map_or(Some(0.0), |index| number(call, index))? as i32,
    })
}

/// `CFrame.Angles` and the function of the older name.
fn from_xyz(call: &Call) -> Option<Value> {
    Some(Value::CFrame(CFrame::from_euler_xyz_radians(angles(call)?)))
}

fn from_yxz(call: &Call) -> Option<Value> {
    Some(Value::CFrame(CFrame::from_euler_yxz_radians(angles(call)?)))
}

/// `CFrame.new` of a position, of a position and a point to look at, or of numbers.
fn new_frame(call: &Call) -> Option<Value> {
    if let Some(position) = call.vector(1) {
        return Some(Value::CFrame(if call.count() < 2 {
            CFrame::from_position(position)
        } else {
            CFrame::look_at(position, call.vector(2)?, [0.0, 1.0, 0.0])
        }));
    }
    let mut numbers = [0.0; 12];
    for (index, n) in numbers.iter_mut().enumerate().take(call.count()) {
        *n = number(call, index + 1)?;
    }
    // Of seven, the last four are a rotation and none of them may be left out.
    if call.count() == 7 && (4..=7).any(|index| call.is_nil(index)) {
        return None;
    }
    frame_of_numbers(&numbers, call.count()).map(Value::CFrame)
}

/// `CFrame.lookAt` and `CFrame.lookAlong`.
fn looking(call: &Call, how: fn([f32; 3], [f32; 3], [f32; 3]) -> CFrame) -> Option<Value> {
    let up = if call.is_nil(3) {
        [0.0, 1.0, 0.0]
    } else {
        call.vector(3)?
    };
    Some(Value::CFrame(how(call.vector(1)?, call.vector(2)?, up)))
}

/// The constructors, by library and name.
const MAKERS: [(&str, &str, Make); 16] = [
    ("Vector2", "new", |call| Some(Value::Vector2(floats(call)?))),
    ("Color3", "new", |call| Some(Value::Color3(floats(call)?))),
    ("Color3", "fromRGB", |call| {
        Some(Value::Color3(floats(call)?.map(|n: f32| n / 255.0)))
    }),
    ("UDim", "new", |call| {
        Some(Value::UDim(udim(call, Some(1), Some(2))?))
    }),
    ("UDim2", "new", |call| {
        Some(Value::UDim2(UDim2 {
            x: udim(call, Some(1), Some(2))?,
            y: udim(call, Some(3), Some(4))?,
        }))
    }),
    ("UDim2", "fromScale", |call| {
        Some(Value::UDim2(UDim2 {
            x: udim(call, Some(1), None)?,
            y: udim(call, Some(2), None)?,
        }))
    }),
    ("UDim2", "fromOffset", |call| {
        Some(Value::UDim2(UDim2 {
            x: udim(call, None, Some(1))?,
            y: udim(call, None, Some(2))?,
        }))
    }),
    ("CFrame", "new", new_frame),
    ("CFrame", "Angles", from_xyz),
    ("CFrame", "fromEulerAnglesXYZ", from_xyz),
    ("CFrame", "fromEulerAnglesYXZ", from_yxz),
    ("CFrame", "fromOrientation", from_yxz),
    ("CFrame", "lookAt", |call| looking(call, CFrame::look_at)),
    ("CFrame", "lookAlong", |call| {
        looking(call, CFrame::look_along)
    }),
    ("CFrame", "fromAxisAngle", |call| {
        let (axis, angle) = (call.vector(1)?, call.number(2)?);
        Some(Value::CFrame(CFrame::from_axis_angle(axis, angle)))
    }),
    ("CFrame", "fromMatrix", |call| {
        let z = if call.is_nil(4) {
            None
        } else {
            Some(call.vector(4)?)
        };
        let (position, x, y) = (call.vector(1)?, call.vector(2)?, call.vector(3)?);
        Some(Value::CFrame(frame_of_axes(position, x, y, z)))
    }),
];

fn run(call: Call, work: Option<Make>) -> c_int {
    let made = work.and_then(|work| try_out(|| work(&call)));
    call.give(made)
}

unsafe extern "C-unwind" fn method(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let call = unsafe { Call::new(state) };
    let work = METHODS.get(call.extra()).map(|(_, work)| *work);
    run(call, work)
}

unsafe extern "C-unwind" fn make(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let call = unsafe { Call::new(state) };
    let work = MAKERS.get(call.extra()).map(|(_, _, work)| *work);
    run(call, work)
}

/// Whether two values are one and the same to scripts, for `==`.
unsafe extern "C-unwind" fn equals(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let call = unsafe { Call::new(state) };
    let same = match (call.value(1), call.value(2)) {
        (Some(a), Some(b)) => try_out(|| Some(a == b)).unwrap_or(false),
        _ => false,
    };
    call.answer(Value::Bool(same))
}

/// Adds what the glue makes values' metatable, methods and libraries with.
pub(super) fn add(host: &Host, made: &Table) -> mlua::Result<()> {
    made.raw_set("value_index", host.function(c"index", index as Quick, 0)?)?;
    made.raw_set(
        "value_equals",
        host.function(c"equals", equals as Quick, 0)?,
    )?;
    let sums = host.lua.create_table()?;
    for (at, (name, _)) in SUMS.iter().enumerate() {
        sums.raw_set(*name, host.function(c"arithmetic", add_up as Quick, at)?)?;
    }
    made.raw_set("sums", sums)?;
    let methods = host.lua.create_table()?;
    for (at, (name, _)) in METHODS.iter().enumerate() {
        methods.raw_set(*name, host.function(c"method", method as Quick, at)?)?;
    }
    made.raw_set("value_calls", methods)?;
    let libraries = host.lua.create_table()?;
    for (at, (library, name, _)) in MAKERS.iter().enumerate() {
        let of = match libraries.raw_get::<Option<Table>>(*library)? {
            Some(of) => of,
            None => {
                let of = host.lua.create_table()?;
                libraries.raw_set(*library, &of)?;
                of
            }
        };
        of.raw_set(*name, host.function(c"new", make as Quick, at)?)?;
    }
    made.raw_set("libraries", libraries)
}
