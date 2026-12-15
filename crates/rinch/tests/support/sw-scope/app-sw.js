// An app's own service worker, which does not import rinch's script
// (`tests/notification_web_scope_3522.rs`): it holds this folder's scope, and
// rinch must not replace it. It answers no message, as most app workers do
// not.
self.addEventListener("fetch", () => {});
