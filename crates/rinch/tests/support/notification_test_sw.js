// The service worker of `tests/notification_web_worker_3372.rs`: rinch's own
// script, plus a test hook that plays the user's part.
//
// A test cannot click a notification, so it posts this worker a command, and
// the worker dispatches the event the browser would have dispatched.
//
// - `{ cmd: "click", title, action }` dispatches `notificationclick` on the
//   notification with that title.
// - `{ cmd: "close", title }` dispatches `notificationclose` on it.
// - `{ cmd: "post", message }` posts `message` to every window, the way the
//   worker posts a report.
// - `{ cmd: "clear" }` closes every notification and forgets `focused` and
//   `last` below, so one test's leftovers never meet the next test.
// - `{ cmd: "list" }` answers on the command's port with the shown
//   notifications: their title, tag, data and action keys.
// - `{ cmd: "whoami" }` answers with the asking page's client id.
// - `{ cmd: "focused" }` answers with the ids of the windows rinch's script
//   focused since the last time it was asked (#3521), and forgets them.
//   `WindowClient.focus` is replaced by a recorder: a synthetic click has no
//   user activation, so the browser's own would refuse, and a test must not
//   take the machine's focus anyway.
// - `{ cmd: "last" }` makes `clients.matchAll` list the asking page after
//   every other window, as a browser may (the order is not specified), so a
//   second window at the same URL comes first.
//
// Messages without a `cmd` (rinch's ping) are left to rinch's listener.
//
// A synthetic `ExtendableEvent`'s `waitUntil` throws, because the event is not
// trusted. So the hook gives the event a `waitUntil` that collects the
// promises, and replies when they settle. Everything else rinch's listener
// does runs as it would for the browser's own event.
//
// The runner serves the crate's directory, so this file is at
// /tests/support/notification_test_sw.js and rinch's script at
// /assets/rinch-notifications-sw.js.
importScripts("/assets/rinch-notifications-sw.js");

self.addEventListener("install", (event) => {
  event.waitUntil(self.skipWaiting());
});

let focused = [];
WindowClient.prototype.focus = function () {
  focused.push(this.id);
  return Promise.resolve(this);
};

let lastId = null;
const matchAll = Clients.prototype.matchAll;
Clients.prototype.matchAll = async function (options) {
  const all = await matchAll.call(this, options);
  const others = all.filter((c) => c.id !== lastId);
  return others.length === all.length ? all : [...others, ...all.filter((c) => c.id === lastId)];
};

async function byTitle(title) {
  const shown = await self.registration.getNotifications();
  const found = shown.find((n) => n.title === title);
  if (!found) {
    throw new Error(`no notification titled ${JSON.stringify(title)}`);
  }
  return found;
}

async function dispatch(type, notification, action) {
  const event = new NotificationEvent(type, { notification, action: action || "" });
  const pending = [];
  Object.defineProperty(event, "waitUntil", { value: (p) => pending.push(p) });
  self.dispatchEvent(event);
  await Promise.all(pending);
}

self.addEventListener("message", (event) => {
  const msg = event.data || {};
  if (typeof msg.cmd !== "string") {
    return;
  }
  const port = event.ports[0];
  const reply = (value) => port && port.postMessage(value);
  const run = async () => {
    switch (msg.cmd) {
      case "click":
        await dispatch("notificationclick", await byTitle(msg.title), msg.action);
        return { ok: true };
      case "close":
        await dispatch("notificationclose", await byTitle(msg.title), "");
        return { ok: true };
      case "post": {
        const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
        for (const w of windows) {
          w.postMessage(msg.message);
        }
        return { ok: true };
      }
      case "whoami":
        return { ok: true, id: event.source.id };
      case "focused": {
        const ids = focused;
        focused = [];
        return { ok: true, ids };
      }
      case "last":
        lastId = event.source.id;
        return { ok: true };
      case "clear": {
        for (const n of await self.registration.getNotifications()) {
          n.close();
        }
        focused = [];
        lastId = null;
        return { ok: true };
      }
      case "list": {
        const shown = await self.registration.getNotifications();
        return {
          ok: true,
          shown: shown.map((n) => ({
            title: n.title,
            body: n.body,
            icon: n.icon,
            tag: n.tag,
            data: n.data,
            actions: (n.actions || []).map((a) => a.action),
          })),
        };
      }
      default:
        return { ok: false, error: `unknown command ${msg.cmd}` };
    }
  };
  event.waitUntil(
    run().then(reply, (e) => reply({ ok: false, error: String(e && e.message ? e.message : e) })),
  );
});
