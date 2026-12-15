// rinch's notification service worker: `rinch::notification` in the browser
// (issue #3372). It speaks version 1 of the protocol between the page and
// the worker.
//
// A browser draws action buttons only on a notification that a service worker
// showed, and it reports the button presses only to that worker. So when the
// user clicks, presses a button on, or dismisses a notification that rinch
// showed, this script posts
// `{ rinchNotification: 1, page, id, event: "click" | "close", action }`
// to every window of the origin. The page whose `page` token matches runs the
// callback.
//
// There are two ways to ship it (the guide's "Notifications in the browser"
// section says more):
//
// - Serve this file from your site (next to `index.html` is simplest) and
//   pass its URL to `rinch::notification::set_service_worker`. rinch
//   registers it. The file is also `rinch::notification::SERVICE_WORKER_SCRIPT`,
//   for a build step that writes it out.
// - If the app has a service worker of its own, put
//   `importScripts("rinch-notifications-sw.js")` at the top of it and pass
//   that worker's URL instead.
//
// The script handles only the notifications rinch showed (their `data` has a
// `rinch` entry) and leaves every other notification to the app's own
// listeners. It keeps no state, caches nothing, and never calls `skipWaiting`.
(() => {
  const PROTOCOL = 1;

  // rinch's entry in the notification's data, or null if rinch did not show
  // this notification.
  function rinchData(notification) {
    const data = notification.data;
    if (!data || typeof data !== "object") {
      return null;
    }
    const r = data.rinch;
    return r && typeof r === "object" && r.v === PROTOCOL ? r : null;
  }

  // Post `message` to every window of the origin, and return those windows.
  // `includeUncontrolled`: the page does not need this worker to control it.
  async function tell(message) {
    const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    for (const client of windows) {
      client.postMessage(message);
    }
    return windows;
  }

  self.addEventListener("notificationclick", (event) => {
    const r = rinchData(event.notification);
    if (!r) {
      return;
    }
    // A click or a button press ends a notification, as on the desktop.
    event.notification.close();
    const action = event.action || "";
    event.waitUntil(
      (async () => {
        const windows = await tell({
          rinchNotification: PROTOCOL,
          page: r.page,
          id: r.id,
          event: "click",
          action,
        });
        // A click on the body of a notification that has an `on_click` brings
        // forward the tab that showed it. Only a service worker may do this,
        // and only while it handles the click.
        if (action === "" && r.focus) {
          const page = windows.find((w) => w.url === r.url);
          if (page && "focus" in page) {
            await page.focus().catch(() => {});
          }
        }
      })(),
    );
  });

  self.addEventListener("notificationclose", (event) => {
    const r = rinchData(event.notification);
    if (!r) {
      return;
    }
    // The browser fires this only when the user dismisses the notification,
    // not when the page closes it.
    event.waitUntil(
      tell({ rinchNotification: PROTOCOL, page: r.page, id: r.id, event: "close", action: "" }),
    );
  });
})();
