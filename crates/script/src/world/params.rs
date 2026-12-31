//! `RaycastParams`, `OverlapParams` and `RaycastResult`: what a query is told and what
//! it gives, as script values.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use mlua::Value as LuaValue;
use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, UserDataMethods};
use placewright_core::value::OtherValue;
use placewright_core::world::Filter;
use placewright_core::{DataModel, EnumKey, InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, guard, instance_of, key_text, Args};
use crate::runtime::collecting::Keep;
use crate::runtime::Shared;
use crate::values::{from_lua, glue_meta, join, library, script_type_name, value_text};

const FILTER_ENUM: &str = "RaycastFilterType";
/// The number of `RaycastFilterType.Include`, once named `Whitelist`.
const INCLUDE: u32 = 1;

/// The most `OverlapParams.Tolerance` may be, in studs.
const MOST_TOLERANCE: f32 = 0.05;

/// Which of the two a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Raycast,
    Overlap,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Raycast => "RaycastParams",
            Kind::Overlap => "OverlapParams",
        }
    }
}

/// What a query is told.
#[derive(Clone, Debug)]
pub(crate) struct Params {
    kind: Kind,
    listed: Vec<InstanceId>,
    include: bool,
    /// The newer pair of lists, each nil until it is set.
    excluded: Option<Vec<InstanceId>>,
    included: Option<Vec<InstanceId>>,
    group: Rc<str>,
    by_can_collide: bool,
    /// Kept for the script that set it: every query here looks at what it must.
    brute: bool,
    ignore_water: bool,
    pub(crate) margin: f32,
    pub(crate) gradient: f32,
    most: usize,
    pub(crate) tolerance: f32,
}

impl Params {
    pub(crate) fn new(kind: Kind) -> Params {
        Params {
            kind,
            listed: Vec::new(),
            include: false,
            excluded: None,
            included: None,
            group: placewright_core::collision::DEFAULT.into(),
            by_can_collide: false,
            brute: false,
            ignore_water: false,
            margin: 0.0,
            gradient: 0.0,
            most: 0,
            tolerance: 0.0,
        }
    }

    /// Those of the older calls, which pass by a list or see only it.
    pub(crate) fn older(listed: Vec<InstanceId>, include: bool, ignore_water: bool) -> Params {
        Params {
            listed,
            include,
            ignore_water,
            ..Params::new(Kind::Raycast)
        }
    }

    /// The ones an argument gives, or the usual ones for nil.
    pub(crate) fn of(given: &LuaValue, kind: Kind) -> mlua::Result<Params> {
        if given.is_nil() {
            return Ok(Params::new(kind));
        }
        if let LuaValue::UserData(data) = given {
            if let Ok(params) = data.borrow::<ParamsRef>() {
                let params = params.params.borrow();
                if params.kind == kind {
                    return Ok(params.clone());
                }
            }
        }
        cannot_cast(given, kind.name())
    }

    /// Passes by one more part, whatever the lists say.
    pub(crate) fn pass_by(&mut self, part: InstanceId) {
        self.excluded.get_or_insert_default().push(part);
    }

    /// How many parts a query may give.
    pub(crate) fn most(&self) -> usize {
        if self.most == 0 {
            usize::MAX
        } else {
            self.most
        }
    }

    /// Asks something with these as the filter.
    pub(crate) fn filtered<R>(
        &self,
        model: &DataModel,
        root: InstanceId,
        ask: impl FnOnce(&Filter) -> R,
    ) -> R {
        let set = |list: &[InstanceId]| list.iter().copied().collect::<BTreeSet<_>>();
        let listed = set(&self.listed);
        let excluded = self.excluded.as_deref().map(set).unwrap_or_default();
        let included = self.included.as_deref().map(set);
        let under = |part: InstanceId, all: &BTreeSet<InstanceId>| {
            let mut at = Some(part);
            while let Some(id) = at.filter(|_| !all.is_empty()) {
                if all.contains(&id) {
                    return true;
                }
                at = model.parent(id).ok().flatten();
            }
            false
        };
        let skip = |part: InstanceId| {
            under(part, &listed) != self.include
                || under(part, &excluded)
                || included.as_ref().is_some_and(|all| !under(part, all))
        };
        ask(&Filter {
            world: (model.is_a(root, "WorldModel") == Ok(true)).then_some(root),
            skip: &skip,
            group: Some(&self.group),
            by_can_collide: self.by_can_collide,
            ignore_water: self.ignore_water,
        })
    }

    fn field(&self, lua: &Lua, shared: &Shared, key: &str) -> mlua::Result<Option<LuaValue>> {
        let flag = |b: bool| Ok(Some(LuaValue::Boolean(b)));
        let number = |n: f64| Ok(Some(LuaValue::Number(n)));
        let list = |ids: &[InstanceId]| {
            let all = crate::instance::instances(lua, shared, ids)?;
            Ok(Some(LuaValue::Table(all)))
        };
        let maybe = |ids: &Option<Vec<InstanceId>>| match ids {
            Some(ids) => list(ids),
            None => Ok(Some(LuaValue::Nil)),
        };
        match (self.kind, key) {
            (_, "FilterDescendantsInstances") => list(&self.listed),
            (_, "FilterType") => {
                let item = Value::enum_item(FILTER_ENUM, u32::from(self.include));
                shared.to_lua(lua, &item).map(Some)
            }
            (_, "ExcludeInstances") => maybe(&self.excluded),
            (_, "IncludeInstances") => maybe(&self.included),
            (_, "CollisionGroup") => Ok(Some(LuaValue::String(lua.create_string(&*self.group)?))),
            (_, "RespectCanCollide") => flag(self.by_can_collide),
            (_, "BruteForceAllSlow") => flag(self.brute),
            (Kind::Raycast, "IgnoreWater") => flag(self.ignore_water),
            (Kind::Raycast, "Margin") => number(self.margin.into()),
            (Kind::Raycast, "SizeGradient") => number(self.gradient.into()),
            (Kind::Overlap, "MaxParts") => number(self.most as f64),
            (Kind::Overlap, "Tolerance") => number(self.tolerance.into()),
            _ => Ok(None),
        }
    }

    fn set(&mut self, shared: &Shared, key: &str, value: &LuaValue) -> mlua::Result<()> {
        let flag = || match value {
            LuaValue::Boolean(b) => Ok(*b),
            _ => wrong(key, "boolean", value),
        };
        let number = |least: f32, most: f32| {
            let n = match value {
                LuaValue::Integer(n) => *n as f64,
                LuaValue::Number(n) => *n,
                _ => return wrong(key, "number", value),
            } as f32;
            if n.is_finite() && (least..=most).contains(&n) {
                Ok(n)
            } else {
                fail(format!("{key} is out of range"))
            }
        };
        let list = || match value {
            LuaValue::Table(_) => listed(value),
            _ => wrong(key, "Array", value),
        };
        let maybe = || {
            if value.is_nil() {
                Ok(None)
            } else {
                list().map(Some)
            }
        };
        match (self.kind, key) {
            (_, "FilterDescendantsInstances") => self.listed = list()?,
            (_, "FilterType") => {
                let model = shared.model.borrow();
                let classes = model.class_db();
                let item = match from_lua(value) {
                    Ok(Value::Enum(item)) if &*item.enum_name == FILTER_ENUM => Some(item.value),
                    Ok(Value::String(name)) => classes
                        .enum_item(FILTER_ENUM, EnumKey::Name(&name))
                        .map(|item| item.value),
                    Ok(Value::Number(n)) if n == 0.0 || n == 1.0 => Some(n as u32),
                    _ => None,
                };
                match item {
                    Some(item) => self.include = item == INCLUDE,
                    None => return wrong(key, FILTER_ENUM, value),
                }
            }
            (_, "ExcludeInstances") => self.excluded = maybe()?,
            (_, "IncludeInstances") => self.included = maybe()?,
            (_, "CollisionGroup") => match value {
                LuaValue::String(name) => self.group = name.to_string_lossy().into(),
                _ => return wrong(key, "string", value),
            },
            (_, "RespectCanCollide") => self.by_can_collide = flag()?,
            (_, "BruteForceAllSlow") => self.brute = flag()?,
            (Kind::Raycast, "IgnoreWater") => self.ignore_water = flag()?,
            (Kind::Raycast, "Margin") => self.margin = number(0.0, f32::MAX)?,
            (Kind::Raycast, "SizeGradient") => self.gradient = number(-1.0, f32::MAX)?,
            (Kind::Overlap, "MaxParts") => self.most = number(0.0, f32::MAX)? as usize,
            (Kind::Overlap, "Tolerance") => self.tolerance = number(0.0, MOST_TOLERANCE)?,
            _ => {
                let kind = self.kind.name();
                return fail(format!("{key} is not a valid member of {kind}"));
            }
        }
        Ok(())
    }

    /// `AddToFilter`: one instance, or an array of them, more in the list.
    fn add(&mut self, given: &LuaValue) -> mlua::Result<()> {
        match instance_of(given) {
            Some(id) => self.listed.push(id),
            None => self.listed.extend(listed(given)?),
        }
        Ok(())
    }

    fn text(&self) -> String {
        let shared = format!(
            "BruteForceAllSlow={}, RespectCanCollide={}, CollisionGroup={}, FilterDescendantsInstances={{{}}}",
            self.brute,
            self.by_can_collide,
            self.group,
            self.listed.len(),
        );
        match self.kind {
            Kind::Raycast => format!(
                "RaycastParams{{IgnoreWater={}, Margin={}, SizeGradient={}, {shared}}}",
                self.ignore_water, self.margin, self.gradient
            ),
            Kind::Overlap => format!(
                "OverlapParams{{MaxParts={}, Tolerance={}, {shared}}}",
                self.most, self.tolerance
            ),
        }
    }
}

/// Fails because a field cannot be given a value of that kind.
fn wrong<T>(key: &str, expected: &str, given: &LuaValue) -> mlua::Result<T> {
    let given = script_type_name(given);
    fail(format!(
        "Unable to assign property {key}. {expected} expected, got {given}"
    ))
}

/// The instances of an array.
pub(crate) fn listed(given: &LuaValue) -> mlua::Result<Vec<InstanceId>> {
    let LuaValue::Table(table) = given else {
        return cannot_cast(given, "Objects");
    };
    let mut all = Vec::new();
    for value in table.sequence_values::<LuaValue>() {
        let value = value?;
        match instance_of(&value) {
            Some(id) => all.push(id),
            None => return cannot_cast(&value, "Object"),
        }
    }
    Ok(all)
}

/// The params as a script holds them.
pub(crate) struct ParamsRef {
    params: RefCell<Params>,
    /// A script may read the lists again.
    kept: RefCell<Vec<Keep>>,
}

impl ParamsRef {
    fn set(&self, shared: &Shared, key: &str, value: &LuaValue) -> mlua::Result<()> {
        let mut params = self.params.borrow_mut();
        params.set(shared, key, value)?;
        if key.ends_with("Instances") {
            let newer = [&params.excluded, &params.included];
            let all = newer
                .into_iter()
                .flatten()
                .chain([&params.listed])
                .flatten();
            self.kept.replace(all.map(|id| shared.keep(*id)).collect());
        }
        Ok(())
    }

    fn add(&self, shared: &Shared, given: &LuaValue) -> mlua::Result<()> {
        let mut params = self.params.borrow_mut();
        let before = params.listed.len();
        params.add(given)?;
        let more = params.listed.iter().skip(before);
        self.kept
            .borrow_mut()
            .extend(more.map(|id| shared.keep(*id)));
        Ok(())
    }
}

/// New ones, as a script's `new` gives them.
pub(crate) fn blank(lua: &Lua, kind: Kind) -> mlua::Result<AnyUserData> {
    let params = RefCell::new(Params::new(kind));
    lua.create_userdata(ParamsRef {
        params,
        kept: RefCell::default(),
    })
}

/// What a cast hit, as a script holds it.
pub(crate) struct ResultRef {
    pub(crate) instance: Keep,
    pub(crate) distance: f32,
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    pub(crate) material: Option<Value>,
}

/// Each is its own and like no other.
impl PartialEq for ResultRef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

const RESULT: &str = "RaycastResult";

thread_local! {
    /// The type's name, which every result holds.
    static RESULT_NAME: Rc<str> = RESULT.into();
}

impl ResultRef {
    pub(crate) fn into_value(self) -> Value {
        Value::Other(OtherValue::new(RESULT_NAME.with(Rc::clone), self))
    }

    pub(crate) fn of(value: &Value) -> Option<&Self> {
        match value {
            Value::Other(other) => other.payload(),
            _ => None,
        }
    }

    pub(crate) fn field(&self, key: &str) -> Option<Value> {
        Some(match key {
            "Instance" => Value::Instance(Some(self.instance.id)),
            "Distance" => Value::Number(self.distance.into()),
            "Position" => Value::Vector3(self.position),
            "Normal" => Value::Vector3(self.normal),
            "Material" => self.material.clone().unwrap_or(Value::Nil),
            _ => return None,
        })
    }

    /// What `tostring` gives.
    pub(crate) fn text(&self, shared: Option<&Shared>) -> String {
        let instance = shared.and_then(|shared| {
            let model = shared.model.try_borrow().ok()?;
            model.name(self.instance.id).ok()
        });
        let material = match &self.material {
            Some(material) => value_text(shared, material),
            None => "nil".to_owned(),
        };
        format!(
            "{RESULT}{{Distance = {}, Instance = {}, Material = {material}, Position = {}, Normal = {}}}",
            f64::from(self.distance),
            instance.as_deref().unwrap_or("nil"),
            join(&self.position),
            join(&self.normal),
        )
    }
}

impl UserData for ParamsRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "object", "userdata", &["__index", "__newindex"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method("__tostring", |_, this, ()| Ok(this.params.borrow().text()));
    }
}

/// What `typeof` gives for one of these.
pub(crate) fn type_name(data: &AnyUserData) -> Option<&'static str> {
    let params = data.borrow::<ParamsRef>().ok()?;
    let kind = params.params.borrow().kind;
    Some(kind.name())
}

/// Adds `RaycastParams.new`, `OverlapParams.new`, and what the glue indexes them with.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    for kind in [Kind::Raycast, Kind::Overlap] {
        let new = guard(lua, "new", move |lua, _| blank(lua, kind))?;
        libraries.raw_set(kind.name(), library(lua, vec![("new", new)])?)?;
    }

    let s = shared.clone();
    raw.raw_set(
        "object_index",
        guard(lua, "index", move |lua, args| {
            let key = key_text(args.get(1));
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value of another type");
            };
            let found = if let Ok(params) = data.borrow::<ParamsRef>() {
                if key == "AddToFilter" {
                    return Ok((LuaValue::Nil, true));
                }
                params.params.borrow().field(lua, &s, &key)?
            } else {
                None
            };
            match found {
                Some(value) => Ok((value, false)),
                None => {
                    let kind = type_name(data).unwrap_or("userdata");
                    fail(format!("{key} is not a valid member of {kind}"))
                }
            }
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "object_newindex",
        guard(lua, "newindex", move |_, args| {
            let key = key_text(args.get(1));
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value of another type");
            };
            match data.borrow::<ParamsRef>() {
                Ok(params) => params.set(&s, &key, args.get(2)),
                Err(_) => fail(format!("{key} cannot be assigned to")),
            }
        })?,
    )?;

    let methods = lua.create_table()?;
    let s = shared.clone();
    methods.raw_set(
        "AddToFilter",
        guard(lua, "AddToFilter", move |_, args: Args| {
            if let LuaValue::UserData(data) = args.get(0) {
                if let Ok(params) = data.borrow::<ParamsRef>() {
                    return params.add(&s, args.get(1));
                }
            }
            crate::runtime::call::not_its_method("AddToFilter")
        })?,
    )?;
    raw.raw_set("object_methods", methods)
}
