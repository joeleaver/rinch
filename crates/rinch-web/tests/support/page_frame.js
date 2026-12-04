// The browser half of `it/support/page_frame.rs`: one module's page, in an iframe.
//
// The test program's page (the one wasm-bindgen-test-runner opened) loads this
// file once; each frame loads its own copy, with its own copy of the wasm.

const PAGE = "/tests/support/page.html";
const GLUE = "/wasm-bindgen-test.js";
const WASM = "/wasm-bindgen-test_bg.wasm";

// How long the frame may take to load, and one test to finish. Both well under
// the runner's budget for the whole program (WASM_BINDGEN_TEST_TIMEOUT, which
// support/wasm_test_runner.sh, the cargo runner in CI and in the guide, makes
// 900 s when it is unset, and CI sets on `it`), so a test that waits for ever fails by name and the
// rest still run. Under the bare runner's own default of 20 s the runner gives
// up on the whole program first.
const LOAD_TIMEOUT_MS = 60000;
const TEST_TIMEOUT_MS = 60000;

// A test that stubs the page's timers does so in its frame. These are this
// page's own. (`globalThis`: the glue loads this file in a Web Worker as well,
// where there is no `window`.)
const setTimer = globalThis.setTimeout.bind(globalThis);
const clearTimer = globalThis.clearTimeout.bind(globalThis);

let compiled = null; // Promise<WebAssembly.Module>, shared by every frame
let current = null; // { module, element, window, glue, wasm }

function withTimeout(promise, ms, what) {
  let timer;
  const expired = new Promise((_, reject) => {
    timer = setTimer(() => reject(new Error(`${what} (${ms} ms)`)), ms);
  });
  return Promise.race([promise, expired]).finally(() => clearTimer(timer));
}

function discard() {
  if (current) {
    current.element.remove();
    current = null;
  }
}

async function load(module) {
  discard();
  compiled ??= fetch(WASM).then((response) => WebAssembly.compileStreaming(response));
  const element = document.createElement("iframe");
  // The viewport of the page it stands in for.
  element.style.cssText =
    "position:fixed;left:0;top:0;width:100vw;height:100vh;border:0;margin:0;padding:0;background:#fff";
  const loaded = new Promise((resolve) => {
    element.addEventListener("load", resolve, { once: true });
  });
  element.src = PAGE;
  document.body.appendChild(element);
  const frame = { module, element, window: element.contentWindow };
  current = frame;
  await loaded;
  frame.window = element.contentWindow;
  if (typeof frame.window.__rinch_load_program !== "function") {
    throw new Error(`${PAGE} did not load: run the program from crates/rinch-web, as cargo does`);
  }
  Object.assign(frame, await frame.window.__rinch_load_program(GLUE, await compiled));
  for (const method of ["debug", "log", "info", "warn", "error"]) {
    frame.window[`on_console_${method}`] = frame.glue[`__wbgtest_console_${method}`];
  }
  // Under `--nocapture` the runner prints what this page's console writes as it
  // comes (its page declares `nocapture`). A frame's console is the frame's,
  // so without this a module's log would show only when its test fails: the
  // DPR step's positive control reads one (`review2_1592`).
  if (typeof nocapture !== "undefined" && nocapture === true) {
    frame.window.__rinch_forward_console = (method, args) => console[method](...args);
  }
  // The focus is the page's, as in a page of its own.
  frame.window.focus();
  return frame;
}

/// Whether this copy of the program is the one in a frame.
export function in_frame() {
  return globalThis.__rinch_test_frame === true;
}

/// Run one test in its module's frame. Answers what went wrong, or `undefined`.
export async function run_in_frame(module, path) {
  try {
    if (current === null || current.module !== module || current.wasm === undefined) {
      await withTimeout(load(module), LOAD_TIMEOUT_MS, `the page of ${module} did not load`);
    }
    const frame = current;
    const output = frame.window.document.getElementById("output");
    output.textContent = "";
    const name = Object.keys(frame.wasm).find(
      (key) => key.startsWith("__wbgt_") && key.slice(key.indexOf("_", 7) + 1) === path,
    );
    if (name === undefined) {
      throw new Error(`the program exports no test ${path}`);
    }
    const context = new frame.glue.WasmBindgenTestContext(false);
    context.include_ignored(true);
    const passed = await withTimeout(
      context.run([frame.wasm[name]]),
      TEST_TIMEOUT_MS,
      `${path} did not finish`,
    );
    if (passed === true) {
      return undefined;
    }
    const report = output.textContent;
    // A panic is a trap: the instance's borrows, stack and fixture are left as
    // they were. The module's next test gets a new page.
    discard();
    return report;
  } catch (error) {
    discard();
    return String(error);
  }
}
