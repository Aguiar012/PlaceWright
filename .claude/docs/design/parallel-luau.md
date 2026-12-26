# Parallel Luau

Part of the [headless core design](../core-design.md): actors, the parallel phases of a step, what may be used in them, messages and shared tables. The code is `runtime/actors.rs`, `runtime/parallel.rs` and `values/shared_table.rs` in the script crate.

## No real threads

The parallel phase runs its threads one after another, in the order they came to it. Roblox promises nothing about which actors run at the same moment, so a script sees what it would there; what it does not get is the speed of more than one core.

The tree, the runtime and every Luau value are `Rc`, bound to one thread, and all scripts share one Luau state. **Proposed**, as a later step: a Luau state for each of a few worker threads, with actors spread over them, and a tree that can be read from any of them during a phase. The rules below already forbid what would be unsafe then. A browser may have to stay with one thread.

## Actors

- A script belongs to the closest `Actor` above it when it starts, and stays that actor's until it stops. **Proposed:** moving it to another actor changes nothing until it starts again.
- The scripts of one actor share globals of their own, `_G` and `shared` among them, and run their own copy of each module they require, with its own state. So do all the scripts outside every actor. On Roblox several actors may share a Luau state, and then `_G` with it; no game can count on that.
- A module is of the actor whose script required it, wherever in the tree it is. `GetActor` goes by the tree alone, so for a module outside the actor it gives nil.
- The separation is of environments inside one Luau state: a script reads its globals through its actor's own table. What goes from one actor to another through a bindable or a message is copied, and **Proposed:** a function or a thread in it becomes nil. A `BindableFunction`'s callback of another actor runs in a thread of that actor, and the invoker waits for its answer.
- What is kept for an actor goes when it is destroyed.

## Phases

Code is serial until it asks to be parallel:

| Way in | What happens |
|---|---|
| `task.desynchronize()` | Yields until the next parallel phase. In one already, it returns at once |
| `signal:ConnectParallel(f)` | `f` is called in the next parallel phase after the event is delivered; not if it was disconnected by then |
| `Actor:BindToMessageParallel(topic, f)` | The same for a message |
| `RunService:BindToAnimationParallel`, `BindToSimulationParallel` | In a parallel phase right after the serial functions of that moment, by priority. Threads that go to serial and back are finished before the step goes on |

`task.synchronize()` yields until the serial code after the phase; in serial it returns at once. Both raise `task.desynchronize() should only be called from a script that is a descendant of an Actor`, by their own name, outside an actor. The others that need an actor raise too.

A [resumption point](scheduler-and-luau.md#the-task-scheduler) runs, in turn and until nothing is left: deferred threads, threads that called `task.synchronize`, events, messages, and then one parallel phase. **Proposed:** at most 16 phases or deliveries of messages in one resumption point, and 1,000 turns within one of `RunService`'s moments; what is left waits for the next.

- `task.wait`, `task.defer`, `task.delay` and their older kinds resume in the phase kind they were called in; `task.spawn` runs at once, in the one that is. **Proposed:** so does a `Wait` on a signal.
- An error ends its thread alone and is reported as any other.
- An event fired in a parallel phase is heard in the serial code after it, in immediate mode too.

## What a parallel phase may use

Each member has a level of thread safety in the public API dump. `api.txt` carries it, and `classdata`'s `api::member` answers for a class and a name.

| Level | Properties | Methods |
|---|---|---|
| `Safe` | Read; none that is `Safe` can be written | Called |
| `ReadSafe` | Read, not written | |
| `Unsafe`, or none | Neither | Not called |

The dump has no `LocalSafe` member. Every event and callback is `Unsafe`: a script connects to an event in serial, or keeps the signal from before. `GetService`, `WaitForChild` and `require` are not safe either; `Instance.new` without a parent is.

The errors are those developers report seeing in Studio:

- `Property BasePart.CFrame is not safe to write in parallel`
- `Event BasePart.Touched is not safe to access in parallel`
- `Function PVInstance.PivotTo is not safe to call in parallel`

The class is the one that declares the member. **Proposed:** the words for reading a property, for a callback and for `require`, on the same pattern.

The glue checks a method when it is called, by a flag it reads in Luau, so a serial call costs one table read more. Values, libraries, `RaycastParams` and shared tables are free to use.

## Messages

`SendMessage` copies its arguments as a bindable does and returns. Messages are delivered in the order they were sent, once the resumption point's events are, so a script that an event has just started hears what was sent to its actor in the same step. **Proposed:** a message whose topic nothing is bound to is dropped.

A script binds only to an actor it is within, which may be one further up than its own.

## SharedTable

- **Keys** are strings and whole numbers from 0 to 2^32 - 1. **Values** are booleans, numbers, strings, vectors, other shared tables and every [data type](../features/data-types.md), and a buffer, which is copied each way. An instance, a function or a thread is refused.
- A Luau table that is stored becomes a new shared table. One that holds itself is refused; shared tables may hold each other. **Proposed:** those that do are not freed until the game ends.
- A shared table crosses to another actor as itself. It does not cross a remote, and is nil there.
- A clone shares its elements with the original until either is written.
- Iteration goes through the table as it is at each turn: numbers first, in order, and then strings by their bytes (**Proposed**).
- `update` calls its function again if the element changed while it ran.
- `SharedTableRegistry` is of one side: a server's and a client's are apart, in single player as well.

**Proposed:** the words of the errors.
