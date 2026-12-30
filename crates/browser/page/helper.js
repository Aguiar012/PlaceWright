// A worker beside the page: an instance of the game's module with a memory of its own, that
// decodes images, reads meshes and fits garments (`crates/browser/src/helpers.rs`), so the
// page's own thread draws on meanwhile. Tasks and answers are bytes.
let engine;
onmessage = ({ data }) => {
  if (data instanceof WebAssembly.Module) {
    // What it does calls nothing outside itself, but a module is not made without its
    // imports.
    const imports = {};
    for (const { module: from, name, kind } of WebAssembly.Module.imports(data)) {
      // The one that is not a function is the tag of the exceptions script throws.
      (imports[from] ??= {})[name] = kind === "tag" ? WebAssembly.JSTag : () => 0;
    }
    // Made at once, so the tasks sent meanwhile are done after.
    engine = new WebAssembly.Instance(data, imports).exports;
    return;
  }
  const { number, task } = data;
  // Its memory moves as it grows, so a view is made for each use.
  const to = engine.helper_task_at(task.length) >>> 0;
  new Uint8Array(engine.memory.buffer, to, task.length).set(task);
  const length = engine.helper_work() >>> 0;
  const from = engine.helper_answer_at() >>> 0;
  const answer = new Uint8Array(engine.memory.buffer, from, length).slice();
  postMessage({ number, answer }, [answer.buffer]);
};
