//! What takes too long to do between two frames, done beside the page: workers that each
//! run a second instance of this module (`page/helper.js`) with a [`Bench`] in it. They
//! share no memory with the page, so tasks and answers are sent as bytes.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Reflect, Uint8Array};
use placewright_scene::helpers::{Bench, Helpers};
use wasm_bindgen::prelude::*;
use web_sys::{MessageEvent, Worker, WorkerOptions, WorkerType};

const SCRIPT: &str = "./helper.js";

/// The most helpers. Each holds a memory of its own. **Proposed.**
const MOST: usize = 3;

struct Running {
    worker: Worker,
    /// Held for as long as answers and faults come.
    _heard: Closure<dyn FnMut(MessageEvent)>,
    _failed: Closure<dyn FnMut(web_sys::Event)>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.worker.terminate();
    }
}

#[derive(Default)]
struct Heard {
    answers: Vec<(u64, Vec<u8>)>,
    failed: Option<String>,
}

#[derive(Default)]
struct Workers {
    running: Vec<Running>,
    heard: Rc<RefCell<Heard>>,
    sent: u64,
}

/// The page's workers. Its clones are the same ones: each world's feed is given one.
#[derive(Clone, Default)]
pub struct PageHelpers(Rc<RefCell<Workers>>);

fn start_one(heard: &Rc<RefCell<Heard>>) -> Result<Running, JsValue> {
    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    let worker = Worker::new_with_options(SCRIPT, &options)?;
    let to = Rc::clone(heard);
    let on_answer = Closure::<dyn FnMut(MessageEvent)>::new(move |message: MessageEvent| {
        let data = message.data();
        let field = |name: &str| Reflect::get(&data, &name.into());
        let (Ok(number), Ok(answer)) = (field("number"), field("answer")) else {
            return;
        };
        let answer: Uint8Array = answer.unchecked_into();
        let number = number.as_f64().unwrap_or_default() as u64;
        to.borrow_mut().answers.push((number, answer.to_vec()));
    });
    let to = Rc::clone(heard);
    let on_fault = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
        let why = event.dyn_ref::<web_sys::ErrorEvent>();
        let why = why.map_or_else(|| "it did not start".to_owned(), |why| why.message());
        to.borrow_mut().failed = Some(format!("a worker of the page stopped: {why}"));
    });
    worker.set_onmessage(Some(on_answer.as_ref().unchecked_ref()));
    worker.set_onerror(Some(on_fault.as_ref().unchecked_ref()));
    worker.post_message(&wasm_bindgen::module())?;
    Ok(Running {
        worker,
        _heard: on_answer,
        _failed: on_fault,
    })
}

impl PageHelpers {
    /// Starts as many as the player's device has room for beside the page. With none, the
    /// page does the work itself.
    pub fn start() -> PageHelpers {
        let navigator = web_sys::window().map(|window| window.navigator());
        let cores = navigator.map_or(0.0, |navigator| navigator.hardware_concurrency());
        let count = (cores as usize / 2).min(MOST);
        let mut workers = Workers::default();
        for _ in 0..count {
            match start_one(&workers.heard) {
                Ok(one) => workers.running.push(one),
                Err(error) => {
                    let words =
                        format!("placewright-browser: no worker beside the page: {error:?}");
                    web_sys::console::warn_1(&words.into());
                    break;
                }
            }
        }
        PageHelpers(Rc::new(RefCell::new(workers)))
    }
}

impl Helpers for PageHelpers {
    fn count(&self) -> usize {
        self.0.borrow().running.len()
    }

    fn send(&mut self, which: usize, task: Vec<u8>) -> u64 {
        let workers = &mut *self.0.borrow_mut();
        workers.sent += 1;
        let number = workers.sent;
        let task = Uint8Array::from(task.as_slice());
        let memory = Array::of1(&task.buffer());
        let message = js_sys::Object::new();
        let sent = Reflect::set(&message, &"number".into(), &(number as f64).into())
            .and_then(|_| Reflect::set(&message, &"task".into(), &task))
            .and_then(|_| {
                let to = workers.running.get(which).ok_or(JsValue::NULL)?;
                to.worker.post_message_with_transfer(&message, &memory)
            });
        if let Err(error) = sent {
            let why = format!("a worker of the page is not reached: {error:?}");
            workers.heard.borrow_mut().failed = Some(why);
        }
        number
    }

    fn answers(&mut self) -> Result<Vec<(u64, Vec<u8>)>, String> {
        let workers = &mut *self.0.borrow_mut();
        let mut heard = workers.heard.borrow_mut();
        if let Some(why) = heard.failed.take() {
            workers.running.clear();
            return Err(why);
        }
        Ok(std::mem::take(&mut heard.answers))
    }
}

/// The worker's side: its bench, and the task and the answer on their way.
#[derive(Default)]
struct Side {
    bench: Bench,
    task: Vec<u8>,
    answer: Vec<u8>,
}

thread_local! {
    static SIDE: RefCell<Side> = RefCell::default();
}

/// Where a task of so many bytes is to be written.
#[wasm_bindgen]
pub fn helper_task_at(count: usize) -> *mut u8 {
    SIDE.with_borrow_mut(|side| {
        side.task = vec![0; count];
        side.task.as_mut_ptr()
    })
}

/// Does the task written, and says how many bytes the answer has.
#[wasm_bindgen]
pub fn helper_work() -> usize {
    SIDE.with_borrow_mut(|side| {
        let task = std::mem::take(&mut side.task);
        side.answer = side.bench.work(&task);
        side.answer.len()
    })
}

#[wasm_bindgen]
pub fn helper_answer_at() -> *const u8 {
    SIDE.with_borrow(|side| side.answer.as_ptr())
}
