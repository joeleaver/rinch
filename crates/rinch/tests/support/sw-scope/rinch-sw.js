// rinch's script served under the app's own path, in the folder whose scope
// the app's worker holds (`tests/notification_web_scope_3522.rs`). The runner
// serves the crate directory, so the shipped script is at /assets/.
importScripts("/assets/rinch-notifications-sw.js");
