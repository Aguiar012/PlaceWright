# The instance tree, signals and event order

Part of the [headless core design](../core-design.md): the tree, its signals, and the order in which they fire.

## The instance tree

`DataModel` owns every instance in an arena. `InstanceId` is an index plus a generation, so a stale id is detected and never aliases a new instance. Ids are meaningful only inside one `DataModel`.

An instance holds its class name, its `Name`, its parent, its children in insertion order, and only the properties that were explicitly set. Reading an unset property returns the class default. A [view](values-and-class-data.md#linked-properties) is never held: reading one reads the stored property, and setting one sets it.

The root is the `DataModel` instance itself (`game`). It cannot be destroyed or reparented and is left out of full names. Services are its children and are found by class.

| Operation | Behaviour |
|---|---|
| `create(class)` | Fails for an unknown class or one that is not creatable. The new instance has no parent. `create_unchecked` skips the creatable check, for the loader |
| `create_service(class)` | For the loader and `GetService`: creates a service under the root, or returns the existing one |
| `get(id, property)` | Fails with "`X` is not a valid member of `Class` \"`Full.Name`\"" for an unknown property. An unset property with no known default reads as nil |
| `set(id, property, value)` | Same failure for unknown; fails for read-only ("Unable to assign property `X`. Property is read only") and for a wrong type ("Unable to assign property `X`. `Vector3` expected, got `number`"). An integer is accepted where a number is wanted, a number where an integer or a string is wanted, nil for an instance reference, and a string for content; the binding accepts [more](scheduler-and-luau.md#setting-a-property-from-a-script). Equal value: no change, no event. `set_unchecked` stores any value under any name, for the loader |
| `set_parent(id, parent)` | Fails if the parent is the instance itself, if it would create a cycle, or if the instance is destroyed (its parent is locked) |
| `destroy(id)` | Fires `Destroying`, sets the parent to nothing and locks it, then destroys each child the same way. Only the parent is locked: the other properties of a destroyed instance can still be read and set. Listeners still receive the events of the destruction itself; after those are queued, every connection in the destroyed subtree is disconnected. The id stays valid until `release(id)` frees it, which happens [some seconds later](#letting-go-of-what-was-destroyed) |
| `children`, `descendants`, `find_first_child`, `find_first_child_of_class`, `full_name`, `is_a`, `is_descendant_of`, `service` | As the script API of the same name |

`Name` and `Parent` are handled as properties by `get` and `set` too, so the binding has one path.

**Reading as a kind.** `read(id)` gives a `Reader`, for code that wants a property as one kind of value: `number(name, otherwise)`, `flag`, `vector`, `cframe`, `instance` and so on. A property that is missing or of another kind gives the fallback or `None`, never an error. `number` also takes the fallback for a number that is not finite; `number_or_infinite` is for a property where infinity means no limit.

**Kept with an instance.** `attached::<T>(id)` gives the one `T` kept with an instance, made from `T::default()` when first asked for and dropped when the instance is released. It is for state made from an instance's properties that everything reading the tree must share, and the tree never reads it. [A terrain's voxels](terrain.md#the-live-grid) are its one use.

**The journal.** After `record_changes()` the tree keeps a list of what changed, in order, until `take_changes()` empties it: `Property { id, property }` for each stored property that took another value, `Name` among them, and `Parent { id, from }`, with the parent it had, for each instance that went under another parent or under none. Destroying records every instance of the subtree. An entry says what changed and not what to; whoever takes the journal reads the tree as it is by then. It is below signals: a change is recorded however it was made, [quietly](physics.md#keeping-it-in-step-with-the-tree) too, and no listener runs. A tree that was never asked keeps none. [Replication](client-and-server.md#what-a-client-is-told) uses it. `follow()` opens another list that is read and let go on its own, so one reader does not empty the next one's; [the parts index](physics.md#the-parts-index) has one, and so have [collections](#tags) while there are any. A change of `CFrame` or `Transform` is written once in each list until that list is read, since a part that moves is written several times a frame and an entry does not say where to: each instance keeps a mark for every list that has it (`journal.rs`). `set_value(id, property)` reads a stored value by the name the journal gives.

**What moved, and from where.** From `record_places()` to `take_places()` the tree notes the first `CFrame` each instance had before it changed, and the `Transform` of each `Bone`, however it was changed. What came into `Workspace` meanwhile is left out. A client has [the last step](client-and-server.md#one-frame-of-both-sides) noted, to show it.

## Letting go of what was destroyed

A destroyed instance is freed once nothing can come to it any more, on every side alike. A script sees none of it: one that holds a destroyed instance finds it as it was for as long as it holds it. So is one that was never destroyed and has no parent, as what a script made and dropped, or took out of the game with `Parent = nil`: see [below](#left-with-no-parent).

**In the tree.** Each instance counts the properties of others that name it, which is every reference the tree itself holds. A `Collector` (`tree/datamodel/collect.rs`) is told of each instance that is destroyed and looks at it 5 seconds later (**Proposed**). One that no property names and that the host has no use for is freed. From one that is named it goes on to all that it names, that is under it and that it is under: what is named only from among those, and used by nobody, goes as a whole, so a circle goes too. One that cannot go waits as long again, or until the last property that named it lets go.

**What the runtime has a use for** (`runtime/collecting.rs` in the script crate). An instance stays while:

- a script holds it, in a variable, a table or a thread that waits: the runtime's cache of userdata is weak and has it until Luau has collected it;
- something a script holds would give it again: an event taken from it, a connection to a constraint, `RaycastParams` and `OverlapParams` that list it, a `RaycastResult`. Each holds a `Keep`, a count that falls when it is dropped, as does each message of a remote that waits for a listener;
- it has a listener other than the runtime's own, or is a script that runs;
- the runtime gives it again by itself, as it does the stores, the `PlayerMouse` and the settings, or goes by it: the sound's listener, a teleport's interface, the button of an action, the module that was required by an asset id, the `Player` of a client that has not left.

Nothing is freed while an event, a deferred thread or a message to an actor waits, since those name instances by their ids: the turn is then put off to where the next step begins. A client that lets go of what [streamed out](streaming.md) asks the same question, with `Runtime::is_unused`.

**What it costs.** With nothing destroyed or dropped, a step looks at a few empty lists. Else it looks at a 240th of all that wait, and at 100 at least and 1000 at most, each with what is named with it, at most 1024 (**Proposed**, all four). A larger circle is never freed.

**Luau's part.** Luau collects its own heap only once that has about doubled, and there an instance is far smaller than in the tree. So once 64 destroyed instances seem to be held, and after that twice as many as really were, Luau is made to go through its heap twice, a little in each of 600 steps (**Proposed**). It is made to again 30 seconds after what it found was looked at, if 64 or more are still held (**Proposed**): a game that falls quiet may never come to hold twice as many, and Luau's heap does not grow by itself. It is never made to do so at once.

**What is kept by an instance's id.** What the runtime keeps so is dropped as the instance is freed. A reader of the journal hears of the destruction long before, and drops its own then. One that comes later finds a stale id, which reads as an instance that is gone and never as another, since no id is used twice. `Shared::instance` gives a script nil for one. The server and a client free their copies each in its own time: the server takes back an instance's name on the wire as it is destroyed and never gives the name again, so a late message about it names nothing.

**What stays.** A required `ModuleScript` that is destroyed stays while the value it gave is there, as that names it through `script`. So do an instance whose own callback, as `OnInvoke` of a `BindableFunction`, holds it, a remote whose waiting messages name it, an `EditableImage` or `EditableMesh` a `Content` was made from, without its pixels or its mesh, and whatever a thread that is never resumed holds.

### Left with no parent

An instance that has no parent and was not destroyed may be put back, and its parent and children are found from it. So what is under one topmost instance is freed as a whole, or stays as a whole while any of it is in use. The same `Collector` looks at the topmost one, 5 seconds after it was left and in the same share for each step, by the same questions.

- **Only what was left to scripts.** The host may hold an instance with no parent by its id, so one is looked at only after `leave_to_scripts(id)`: for what `Instance.new`, `Clone` and the other calls that make instances gave a script, and what a script took out with `Parent = nil` or `Remove`. Code that makes an instance for a script calls `Shared::give`, which does it; code that makes one and keeps its id does not. One that has a parent again is no longer looked at.
- **Nothing is heard of it.** No `Destroying`, `AncestryChanged` or removed signal fires: whoever could listen would have kept it. Only the host's own listeners to its destruction are told.
- **A connection keeps it**, whether or not its function names the instance. Roblox's documentation says that the engine never collects what is connected to an instance, and that `Destroy` or `Disconnect` ends it.
- **What the engine goes on with keeps it**, where destroying would end it: what an active tween moves, which its `Tween` names, a haptic effect that plays, the event of the reset button, the `Animator` of a track that is held, a player's `ReplicationFocus`, a remote that waits for an answer. So does an instance under it of a class that scripts cannot make, unless it is listed in `NOT_LOOKED_AFTER`: the engine looks after those by their ids.
- **On a client, what the server told it of stays** until the server says that it is gone, though a script of the client took it out: `hold(id)` marks it. When the server takes one out, the client destroys its copy, and makes another if it comes back.
- **A tree of over 8192 instances is never freed** (**Proposed**), since it would have to be gone through in one step.

## Signals

The core never calls a listener. A change **queues** events; the host takes them out and calls the listeners while holding no borrow of the `DataModel`. That is what lets a listener written in Luau read and change the tree.

- `connect(id, signal, listener) -> ConnectionId`, `disconnect(connection)`, `is_connected(connection)`.
- `Listener` is `Rc<dyn Fn(&[Value])>`.
- `Signal` is one of: `Changed`, `PropertyChanged(name)`, `ChildAdded`, `ChildRemoved`, `DescendantAdded`, `DescendantRemoving`, `AncestryChanged`, `Destroying`, or `Named(name)` for signals a service fires itself, such as the scheduler's per-step signal. The tree itself also fires a named signal on the parent of a child that is renamed, which `WaitForChild` listens to.
- `fire(id, signal, args)` queues one call per listener connected **at that moment**, in connection order.
- `take_pending() -> Vec<PendingCall>` empties the queue. A `PendingCall` carries the connection, the listener and the arguments. The host skips a call whose connection has since been disconnected.
- `flush(&Rc<RefCell<DataModel>>)` is the helper that does this in a loop until the queue is empty. After 80 rounds it drops what is left and returns an error, so two listeners cannot ping-pong for ever.

### Deferred and immediate

Both modes are supported. Which one applies is read from `Workspace.SignalBehavior`: Immediate and Default mean immediate; Deferred and AncestryDeferred mean deferred. A place that does not set the property has Default, which Roblox documents as equivalent to Immediate. The Baseplate is Deferred.

- **Deferred:** the queue is flushed at the scheduler's resumption points, never in the middle of the code that caused the event.
- **Immediate:** the binding flushes after every script call that caused an event, so listeners run before that call returns to the script; every host function made with `guard` does. A client does so after each change its server sent.

In immediate mode some events are heard before the change they tell of, with everything still where it was, as Roblox's reference says of them: `DescendantRemoving` before an instance changes parent, and `Destroying`, on the instance and on all that is under it, before it is destroyed. `CharacterRemoving` too runs while the character is there. The host queues them with `foretell_move` or `foretell_destroy`, flushes, makes the change, which does not queue them again, and ends with `foretold`; `signal::change_foretold` in the script crate does all of it. A script's own listener of `Destroying` is called in immediate mode and not in deferred mode, by when the script has stopped. **Proposed:** the order among these is `Destroying` from the top down and then `DescendantRemoving`; and what the engine itself destroys or moves, apart from a player's character and what a client is told of, is heard of after.

The core is the same in both. Only when the host flushes differs.

## Observed event order

It is the order Studio 0.751 produced, measured by connecting to every signal on a small tree and recording the calls.

Setting `C.Parent` from nothing to `B`, where `C` has a child `D` and `B` is under `A`:

1. `DescendantAdded` for each added instance, parents before children (`C`, then `D`); for each, on every new ancestor from the nearest outward (`B`, then `A`).
2. `ChildAdded(C)` on `B`.
3. `AncestryChanged(C, B)` on the descendants first, deepest first (`D`), then on `C`.
4. `Changed("Parent")` on `C`, then its `PropertyChanged("Parent")`.

Removing (`C.Parent = nil`) mirrors it: `DescendantRemoving` in the same order as step 1, `ChildRemoved(C)` on the old parent, `AncestryChanged(C, nil)`, then the two property signals.

Moving between two parents: `DescendantRemoving` only on ancestors that are lost, `ChildRemoved` on the old parent, `DescendantAdded` on ancestors that are gained, `ChildAdded` on the new parent, then `AncestryChanged` and the property signals. An ancestor common to both sees neither a removing nor an added.

`Destroy`: `Destroying` on the instance, then the removal sequence above, then each child in turn: its `Destroying`, its removal from its parent, its property signals.

A property set: `Changed(name)` then `PropertyChanged(name)`. Setting the same value fires nothing.

A [linked property](values-and-class-data.md#linked-properties) set: the same pair for each property the link fires, in the link's order, whichever of them was set. Setting `Position` fires for `CFrame`, `Position`, `Orientation`, then `Rotation`; setting `ClockTime` fires for `TimeOfDay`, then `ClockTime`; setting `Texture` fires for `TextureContent`, then `Texture`. Studio also fires `AssemblyCenterOfMass` between `Position` and `Orientation`; that belongs to physics and is not fired here.

## Tags

An instance's tags are its `Tags` property, a `tags::Tags`: a list of distinct names in the order they were added. The tree keeps an index from each tag to the instances under the root that have it, brought up to date wherever a property is stored or an instance moves, so `tagged(tag)` walks nothing. An instance that gains a tag, or comes into the tree with one, fires the tag's added signal on `CollectionService`; one that loses it or leaves fires the removed signal. `Changed` does not fire for tags. They load from place files and [replicate](client-and-server.md#the-messages) as any property.

`below_revision(id)` is a number that grows whenever anything under an instance changes, but for what a simulation or an animation writes at every step; it is counted from the first time it is asked for. What was found by a walk below an instance is kept with it, as the parts of a [character](character.md) and of a [rig](rig-and-animation.md) are, and looked for again when it is another.

Two more things are read without a walk, for what is asked every step or every frame. The tree keeps an index from each class to the instances of exactly that class, in the tree or not: `instances_of(class)` gives them in the order they were made, and `under(ancestor, class)` those of the class, or of one derived from it, that are below one instance. And a cache follows the tree's journal: `DataModel::follow` gives it a place in the list of what has changed, from which it reads again only those instances. [The physics sync](physics.md#keeping-it-in-step-with-the-tree) and [the picture's blocks](rendering.md) are kept so. A follower that is dropped or unfollows gives its place to the next.

What moves a great many things at every step or frame, the physics, the rig, `PivotTo` and what is [shown between steps](client-and-server.md), reads and writes their places with `place(id, property)` and `place_quietly(id, property, to)`. They do what `read` and `set_quietly` do for `CFrame` and `Transform`, without making a `Value` or looking the property up again.

A `Collection`, from `CollectionService:CreateCollection(selector)`, keeps a journal of the tree of its own (`DataModel::follow`) and at the end of each round of signals looks again only at the instances a change can have brought in or put out. A selector with `:in-radius` is looked for afresh once a step.

## Pivots and scale

`placewright_core::model` works on the tree alone, so scripts, tests and other crates share it.

- A part's pivot is its `CFrame` times `PivotOffset`. A model's is its `PrimaryPart`'s, or else its `WorldPivot`, which is the middle of its bounding box until something sets it.
- `pivot_to` remembers where each part is from the pivot for as long as nothing else moves the part, so moving a model many times adds up no rounding. Where something does, as an animation moves a rig's limbs between one move and the next, the places are worked out afresh, and the turn of the pivot, of each place and of the target is put right first: what is wrong with a rotation doubles in each move worked out from it, and tens of moves later the rig has no rotation left.
- `scale::scale_to` multiplies the lengths under a model, and what follows from them, by the change of its `Scale`, and remembers each value at scale 1 so that scaling back is exact. **Proposed:** forces go by the fourth power, torques by the fifth and spring stiffness and damping by the third, which moves a scaled model as the first moved.

## The end of a game

A host that stops calls `Runtime::begin_close()`, which fires `Close` and runs each function given to `game:BindToClose`, each in its own thread, with a `CloseReason`: `ServerEmpty` if there are no players and `DeveloperShutdown` otherwise. It then goes on giving the server its turns until `Runtime::is_closed()`, for 30 seconds at most, as documented for Roblox. `BindToClose` raises on a client.
