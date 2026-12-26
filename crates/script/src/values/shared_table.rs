//! `SharedTable`, and the registry that names them. Unlike a Luau table one is reached from
//! every actor, and is handed from one to another without a copy.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::rc::Rc;

use mlua::{AnyUserData, IntoLuaMulti, Lua, MultiValue, Table, UserData, UserDataFields};
use mlua::{Buffer, UserDataMethods, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, guard, Args};
use crate::runtime::services::{nothing, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::{from_lua, glue_meta, library, script_type_name};

pub(crate) const TYPE: &str = "SharedTable";
const REGISTRY: &str = "SharedTableRegistry";

pub(crate) const METHODS: [ServiceMethod; 2] = [
    (REGISTRY, "GetSharedTable", Does::Answers(get_named)),
    (REGISTRY, "SetSharedTable", Does::Answers(set_named)),
];

/// How deep the Luau tables a shared one is made from may nest.
const MOST_DEPTH: usize = 100;

const FROZEN: &str = "Cannot modify a frozen SharedTable";

/// A key. The numbers come before the texts, each in order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Number(u32),
    Text(Rc<[u8]>),
}

/// What an element holds.
#[derive(Clone)]
enum Element {
    Plain(Value),
    Buffer(Rc<[u8]>),
    Table(Rc<Data>),
}

impl Element {
    /// Whether nothing was written between two readings. A number that is not one is the
    /// same as itself here.
    fn is_same(&self, other: &Element) -> bool {
        let is_odd = |value: &Value| *value != value.clone();
        match (self, other) {
            (Element::Plain(a), Element::Plain(b)) => a == b || (is_odd(a) && is_odd(b)),
            (Element::Buffer(a), Element::Buffer(b)) => a == b,
            (Element::Table(a), Element::Table(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

type Elements = BTreeMap<Key, Element>;

/// One shared table. Its elements are shared with its clones until one of them is written.
#[derive(Default)]
struct Data {
    elements: RefCell<Rc<Elements>>,
    frozen: Cell<bool>,
}

impl Data {
    fn of(elements: Elements) -> Rc<Data> {
        Rc::new(Data {
            elements: RefCell::new(Rc::new(elements)),
            frozen: Cell::new(false),
        })
    }

    fn get(&self, key: &Key) -> Option<Element> {
        self.elements.borrow().get(key).cloned()
    }

    fn check_writable(&self) -> mlua::Result<()> {
        if self.frozen.get() {
            return fail(FROZEN);
        }
        Ok(())
    }

    fn set(&self, key: Key, element: Option<Element>) {
        let mut elements = self.elements.borrow_mut();
        let elements = Rc::make_mut(&mut elements);
        match element {
            Some(element) => elements.insert(key, element),
            None => elements.remove(&key),
        };
    }

    fn after(&self, key: Option<Key>) -> Option<(Key, Element)> {
        let from = key.map_or(Bound::Unbounded, Bound::Excluded);
        let elements = self.elements.borrow();
        let next = elements.range((from, Bound::Unbounded)).next();
        next.map(|(key, element)| (key.clone(), element.clone()))
    }
}

/// A clone of a table. `made` has the clone of each table a deep one has come to, so that
/// tables that hold each other are cloned once.
fn cloned(data: &Rc<Data>, freeze: bool, made: Option<&mut HashMap<usize, Rc<Data>>>) -> Rc<Data> {
    let clone = Rc::new(Data {
        elements: RefCell::new(data.elements.borrow().clone()),
        frozen: Cell::new(freeze),
    });
    let Some(made) = made else {
        return clone;
    };
    made.insert(Rc::as_ptr(data) as usize, clone.clone());
    let within: Vec<(Key, Rc<Data>)> = {
        let elements = data.elements.borrow();
        let tables = elements.iter().filter_map(|(key, element)| match element {
            Element::Table(inner) => Some((key.clone(), inner.clone())),
            _ => None,
        });
        tables.collect()
    };
    for (key, inner) in within {
        let known = made.get(&(Rc::as_ptr(&inner) as usize)).cloned();
        let inner = known.unwrap_or_else(|| cloned(&inner, freeze, Some(&mut *made)));
        clone.set(key, Some(Element::Table(inner)));
    }
    clone
}

/// A shared table as a script holds it.
pub(crate) struct SharedTableRef(Rc<Data>);

impl UserData for SharedTableRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        let names = ["__index", "__newindex", "__iter"];
        glue_meta(fields, "shared_table", TYPE, &names);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function("__eq", |_, (a, b): (AnyUserData, AnyUserData)| {
            Ok(
                match (a.borrow::<SharedTableRef>(), b.borrow::<SharedTableRef>()) {
                    (Ok(a), Ok(b)) => Rc::ptr_eq(&a.0, &b.0),
                    _ => false,
                },
            )
        });
        methods.add_meta_method("__tostring", |_, _, ()| Ok(TYPE));
    }
}

pub(crate) struct SharedTables {
    named: RefCell<HashMap<String, Rc<Data>>>,
    /// What scripts hold of each, by its address and weakly, so that one table is one key.
    held: Table,
}

impl SharedTables {
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Self> {
        let held = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.raw_set("__mode", "v")?;
        held.set_metatable(Some(meta))?;
        Ok(SharedTables {
            named: RefCell::default(),
            held,
        })
    }

    fn to_lua(&self, lua: &Lua, data: &Rc<Data>) -> mlua::Result<LuaValue> {
        // A text, as an address need not fit the numbers Luau keeps whole.
        let address = format!("{:p}", Rc::as_ptr(data));
        if let LuaValue::UserData(held) = self.held.raw_get(&*address)? {
            return Ok(LuaValue::UserData(held));
        }
        let made = lua.create_userdata(SharedTableRef(data.clone()))?;
        self.held.raw_set(address, &made)?;
        Ok(LuaValue::UserData(made))
    }
}

fn data_of(value: &LuaValue) -> Option<Rc<Data>> {
    let LuaValue::UserData(data) = value else {
        return None;
    };
    data.borrow::<SharedTableRef>().ok().map(|of| of.0.clone())
}

fn data_at(args: &Args, index: usize) -> mlua::Result<Rc<Data>> {
    match data_of(args.get(index)) {
        Some(data) => Ok(data),
        None => args.bad(index, TYPE),
    }
}

fn key_of(value: &LuaValue) -> mlua::Result<Key> {
    let number = match value {
        LuaValue::String(text) => return Ok(Key::Text(Rc::from(&*text.as_bytes()))),
        LuaValue::Integer(n) => *n as f64,
        LuaValue::Number(n) => *n,
        _ => f64::NAN,
    };
    if number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number) {
        return Ok(Key::Number(number as u32));
    }
    let given = match value {
        LuaValue::Integer(_) | LuaValue::Number(_) => number.to_string(),
        other => script_type_name(other),
    };
    fail(format!(
        "{given} is not a valid SharedTable key: a key is a string or a nonnegative integer \
         less than 2^32"
    ))
}

fn key_to_lua(lua: &Lua, key: &Key) -> mlua::Result<LuaValue> {
    Ok(match key {
        Key::Number(n) => LuaValue::Number(f64::from(*n)),
        Key::Text(text) => LuaValue::String(lua.create_string(text)?),
    })
}

/// What an element is to hold for a script value, or `None` for nil. A Luau table becomes a
/// shared one. `inside` has the tables around it.
fn element_of(value: &LuaValue, inside: &mut Vec<usize>) -> mlua::Result<Option<Element>> {
    if let Some(data) = data_of(value) {
        return Ok(Some(Element::Table(data)));
    }
    match value {
        LuaValue::Table(table) => {
            let made = Data::of(elements_of(table, inside)?);
            return Ok(Some(Element::Table(made)));
        }
        LuaValue::Buffer(bytes) => return Ok(Some(Element::Buffer(bytes.to_vec().into()))),
        _ => {}
    }
    match from_lua(value) {
        Ok(Value::Nil) => Ok(None),
        Ok(Value::Instance(_)) | Err(_) => fail(format!(
            "{} cannot be stored in a SharedTable",
            script_type_name(value)
        )),
        Ok(value) => Ok(Some(Element::Plain(value))),
    }
}

fn elements_of(table: &Table, inside: &mut Vec<usize>) -> mlua::Result<Elements> {
    let address = table.to_pointer() as usize;
    if inside.contains(&address) {
        return fail("a table that holds itself cannot be stored in a SharedTable");
    }
    if inside.len() >= MOST_DEPTH {
        return fail(format!("tables cannot nest deeper than {MOST_DEPTH}"));
    }
    inside.push(address);
    let mut elements = Elements::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        if let Some(element) = element_of(&value, inside)? {
            elements.insert(key_of(&key)?, element);
        }
    }
    inside.pop();
    Ok(elements)
}

fn element_to_lua(shared: &Shared, lua: &Lua, element: Option<&Element>) -> mlua::Result<LuaValue> {
    match element {
        None => Ok(LuaValue::Nil),
        Some(Element::Plain(value)) => shared.to_lua(lua, value),
        Some(Element::Buffer(bytes)) => {
            let copy: Buffer = lua.create_buffer(bytes)?;
            Ok(LuaValue::Buffer(copy))
        }
        Some(Element::Table(data)) => shared.shared_tables.to_lua(lua, data),
    }
}

fn is_deep(args: &Args) -> mlua::Result<bool> {
    match args.get(1) {
        LuaValue::Nil => Ok(false),
        LuaValue::Boolean(deep) => Ok(*deep),
        _ => args.bad(1, "boolean"),
    }
}

fn name_of(args: &Args) -> mlua::Result<String> {
    args.cast_string(1)
}

fn get_named(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = name_of(args)?;
    let data = {
        let mut named = s.shared_tables.named.borrow_mut();
        named.entry(name).or_default().clone()
    };
    s.shared_tables.to_lua(lua, &data)?.into_lua_multi(lua)
}

fn set_named(_: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = name_of(args)?;
    let mut named = s.shared_tables.named.borrow_mut();
    match (data_of(args.get(2)), args.get(2)) {
        (Some(data), _) => named.insert(name, data),
        (None, LuaValue::Nil) => named.remove(&name),
        (None, other) => return cannot_cast(other, TYPE),
    };
    nothing()
}

/// Adds the `SharedTable` library, whose `update` is the glue's, and what the glue indexes
/// a shared table with.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    let s = shared.clone();
    let new = guard(lua, "new", move |lua, args| {
        let elements = match args.get(0) {
            LuaValue::Nil => Elements::new(),
            LuaValue::Table(table) => elements_of(table, &mut Vec::new())?,
            _ => return args.bad(0, "table"),
        };
        s.shared_tables.to_lua(lua, &Data::of(elements))
    })?;
    let clone = |name, freeze| {
        let s = shared.clone();
        guard(lua, name, move |lua, args| {
            let data = data_at(&args, 0)?;
            let mut made = HashMap::new();
            let made = is_deep(&args)?.then_some(&mut made);
            s.shared_tables.to_lua(lua, &cloned(&data, freeze, made))
        })
    };
    let s = shared.clone();
    let increment = guard(lua, "increment", move |lua, args| {
        let data = data_at(&args, 0)?;
        let key = key_of(args.get(1))?;
        let delta = args.number(2)?;
        data.check_writable()?;
        let before = data.get(&key);
        let Some(Element::Plain(Value::Number(number))) = &before else {
            return fail("SharedTable.increment needs an element that is a number");
        };
        let after = Element::Plain(Value::Number(number + delta));
        data.set(key, Some(after));
        element_to_lua(&s, lua, before.as_ref())
    })?;
    let functions = vec![
        ("new", new),
        ("clone", clone("clone", false)?),
        ("cloneAndFreeze", clone("cloneAndFreeze", true)?),
        ("increment", increment),
        (
            "clear",
            guard(lua, "clear", |_, args| {
                let data = data_at(&args, 0)?;
                data.check_writable()?;
                data.elements.replace(Rc::default());
                Ok(())
            })?,
        ),
        (
            "isFrozen",
            guard(lua, "isFrozen", |_, args| {
                Ok(data_at(&args, 0)?.frozen.get())
            })?,
        ),
        (
            "size",
            guard(lua, "size", |_, args| {
                Ok(data_at(&args, 0)?.elements.borrow().len() as f64)
            })?,
        ),
    ];
    libraries.raw_set(TYPE, library(lua, functions)?)?;

    let s = shared.clone();
    raw.raw_set(
        "st_get",
        guard(lua, "index", move |lua, args| {
            let found = data_at(&args, 0)?.get(&key_of(args.get(1))?);
            element_to_lua(&s, lua, found.as_ref())
        })?,
    )?;
    raw.raw_set(
        "st_set",
        guard(lua, "newindex", |_, args| {
            let data = data_at(&args, 0)?;
            let key = key_of(args.get(1))?;
            data.check_writable()?;
            data.set(key, element_of(args.get(2), &mut Vec::new())?);
            Ok(())
        })?,
    )?;
    let s = shared.clone();
    raw.raw_set(
        "st_next",
        guard(lua, "next", move |lua, args| {
            let data = data_at(&args, 0)?;
            let last = match args.get(1) {
                LuaValue::Nil => None,
                key => Some(key_of(key)?),
            };
            match data.after(last) {
                Some((key, element)) => (
                    key_to_lua(lua, &key)?,
                    element_to_lua(&s, lua, Some(&element))?,
                )
                    .into_lua_multi(lua),
                None => LuaValue::Nil.into_lua_multi(lua),
            }
        })?,
    )?;
    // Writes an element unless it is no longer what it was read as.
    raw.raw_set(
        "st_swap",
        guard(lua, "update", |_, args| {
            let data = data_at(&args, 0)?;
            let key = key_of(args.get(1))?;
            data.check_writable()?;
            let before = element_of(args.get(2), &mut Vec::new())?;
            let is_same = match (&before, &data.get(&key)) {
                (None, None) => true,
                (Some(before), Some(now)) => before.is_same(now),
                _ => false,
            };
            if is_same {
                data.set(key, element_of(args.get(3), &mut Vec::new())?);
            }
            Ok(is_same)
        })?,
    )
}
