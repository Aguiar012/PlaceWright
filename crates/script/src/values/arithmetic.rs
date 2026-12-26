//! Arithmetic between values. Two vectors, and a vector and a number, never come here:
//! Luau works those out itself.

use mlua::Value as LuaValue;
use placewright_core::value::CFrame;
use placewright_core::Value;

use crate::runtime::call::{fail, Args};
use crate::values::{script_type_name, small_types, value_types};

/// A script value as one side of a sum.
pub(crate) enum Operand {
    Number(f32),
    Vector2([f32; 2]),
    Vector3([f32; 3]),
    CFrame(CFrame),
    Other,
}

pub(crate) fn operand(value: &LuaValue) -> Operand {
    match value {
        LuaValue::Integer(n) => Operand::Number(*n as f32),
        LuaValue::Number(n) => Operand::Number(*n as f32),
        LuaValue::Vector(v) => Operand::Vector3([v.x(), v.y(), v.z()]),
        LuaValue::UserData(data) => {
            crate::direct::value_of(data).map_or(Operand::Other, |value| Operand::of(&value))
        }
        _ => Operand::Other,
    }
}

impl Operand {
    /// A value that has no Luau type of its own.
    pub(crate) fn of(value: &Value) -> Operand {
        match value {
            Value::Vector2(v) => Operand::Vector2(*v),
            Value::CFrame(frame) => Operand::CFrame(*frame),
            _ => Operand::Other,
        }
    }
}

/// What a sum does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sum {
    Add,
    Sub,
    Mul,
    Div,
    /// `//`, which rounds down.
    WholeDiv,
    /// Unary minus: only the left side counts.
    Minus,
}

/// The sum of vectors, frames and numbers, or `None` for sides that have none: `+` and
/// `-` between two vectors of a kind, `*`, `/` and `//` between two of a kind or with a
/// number, unary minus of a vector, `*` of a frame with a frame or a vector, and `+` and
/// `-` of a frame with a vector.
pub(crate) fn sum(how: Sum, left: &Operand, right: &Operand) -> Option<Value> {
    use Operand::{CFrame, Number, Vector2, Vector3};
    let op: fn(f32, f32) -> f32 = match how {
        Sum::Add => |a, b| a + b,
        Sum::Sub | Sum::Minus => |a, b| a - b,
        Sum::Mul => |a, b| a * b,
        Sum::Div => |a, b| a / b,
        Sum::WholeDiv => |a, b| (a / b).floor(),
    };
    let scales = matches!(how, Sum::Mul | Sum::Div | Sum::WholeDiv);
    Some(match (left, right) {
        (Vector3(a), _) if how == Sum::Minus => Value::Vector3(zip([0.0; 3], *a, op)),
        (Vector2(a), _) if how == Sum::Minus => Value::Vector2(zip([0.0; 2], *a, op)),
        (CFrame(a), CFrame(b)) if how == Sum::Mul => Value::CFrame(a.times(b)),
        (CFrame(a), Vector3(b)) => match how {
            Sum::Mul => Value::Vector3(a.point_to_world(*b)),
            Sum::Add | Sum::Sub => Value::CFrame(a.with_position(zip(a.position, *b, op))),
            _ => return None,
        },
        (Vector3(a), Vector3(b)) => Value::Vector3(zip(*a, *b, op)),
        (Vector2(a), Vector2(b)) => Value::Vector2(zip(*a, *b, op)),
        (Vector3(a), Number(n)) if scales => Value::Vector3(zip(*a, [*n; 3], op)),
        (Number(n), Vector3(b)) if scales => Value::Vector3(zip([*n; 3], *b, op)),
        (Vector2(a), Number(n)) if scales => Value::Vector2(zip(*a, [*n; 2], op)),
        (Number(n), Vector2(b)) if scales => Value::Vector2(zip([*n; 2], *b, op)),
        _ => return None,
    })
}

fn zip<const N: usize>(a: [f32; N], b: [f32; N], op: fn(f32, f32) -> f32) -> [f32; N] {
    let mut out = a;
    for (x, y) in out.iter_mut().zip(b) {
        *x = op(*x, y);
    }
    out
}

/// Arithmetic between any two values: a [`sum`], or that of the types that have their
/// own, or the error for sides that have none.
pub(crate) fn arithmetic(args: &Args) -> mlua::Result<Value> {
    let name = args.string(0)?;
    let how = match name.as_str() {
        "add" => Sum::Add,
        "sub" => Sum::Sub,
        "mul" => Sum::Mul,
        "idiv" => Sum::WholeDiv,
        "unm" => Sum::Minus,
        _ => Sum::Div,
    };
    let (left, right) = (operand(args.get(1)), operand(args.get(2)));
    if let Some(sum) = sum(how, &left, &right) {
        return Ok(sum);
    }
    if let Some(sum) = value_types::arithmetic(&name, args.get(1), args.get(2)) {
        return Ok(sum);
    }
    if let Some(sum) = small_types::arithmetic(&name, args.get(1), args.get(2))? {
        return Ok(sum);
    }
    if matches!(left, Operand::CFrame(_)) {
        if matches!(how, Sum::Mul | Sum::Add | Sum::Sub) {
            return fail(format!(
                "invalid argument #2 (Vector3 expected, got {})",
                script_type_name(args.get(2))
            ));
        }
        return fail(format!("attempt to perform arithmetic ({name}) on CFrame"));
    }
    if matches!(right, Operand::CFrame(_)) {
        return fail(format!(
            "invalid argument #1 (CFrame expected, got {})",
            script_type_name(args.get(1))
        ));
    }
    if how == Sum::Minus {
        return fail(format!(
            "attempt to perform arithmetic (unm) on {}",
            script_type_name(args.get(1))
        ));
    }
    fail(format!(
        "attempt to perform arithmetic ({name}) on {} and {}",
        script_type_name(args.get(1)),
        script_type_name(args.get(2))
    ))
}
