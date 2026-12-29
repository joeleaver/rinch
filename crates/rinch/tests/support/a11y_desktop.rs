//! The desktop's side of accessibility on a private bus, for the programs that
//! run a real app under a screen reader's eyes: `org.a11y.Bus` (where the
//! accessibility bus is, and whether it is wanted), the registry an app
//! announces itself to, and a client that reads the app's tree and acts on it.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use zbus::zvariant::{OwnedObjectPath, OwnedValue};

/// An object of an app's: its bus name and path.
pub type Accessible = (String, OwnedObjectPath);

pub const ROOT: &str = "/org/a11y/atspi/accessible/root";
pub const BUS_PATH: &str = "/org/a11y/bus";

/// `org.a11y.Bus`: where the accessibility bus is.
pub struct A11yBus(pub String);

#[zbus::interface(name = "org.a11y.Bus")]
impl A11yBus {
    fn get_address(&self) -> &str {
        &self.0
    }
}

/// `org.a11y.Status`: whether an assistive technology is about.
pub struct A11yStatus(pub bool);

#[zbus::interface(name = "org.a11y.Status")]
impl A11yStatus {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        self.0
    }
    #[zbus(property)]
    fn screen_reader_enabled(&self) -> bool {
        self.0
    }
}

/// The registry: says which app came.
pub struct Registry(pub Sender<Accessible>);

#[zbus::interface(name = "org.a11y.atspi.Socket")]
impl Registry {
    fn embed(
        &self,
        plug: Accessible,
        #[zbus(connection)] here: &zbus::Connection,
    ) -> (Accessible,) {
        let _ = self.0.send(plug);
        let name = here.unique_name().expect("on a bus").to_string();
        ((name, ROOT.try_into().unwrap()),)
    }
}

/// A tokio runtime on a thread of its own, for the test's bus connections:
/// zbus may be in its tokio mode.
pub fn start_runtime() -> tokio::runtime::Handle {
    let (made, runtime) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        made.send(runtime.handle().clone()).unwrap();
        runtime.block_on(std::future::pending::<()>());
    });
    runtime.recv().unwrap()
}

/// Calls made on a bus, from a thread outside `runtime`.
#[allow(dead_code, reason = "not every build of every program calls")]
pub struct Client {
    pub runtime: tokio::runtime::Handle,
    pub bus: zbus::Connection,
}

#[allow(dead_code, reason = "not every build of every program calls")]
impl Client {
    pub fn call<B, R>(&self, of: (&str, &str), interface: &str, method: &str, body: &B) -> R
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
        R: zbus::export::serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        self.try_call(of, interface, method, body)
            .unwrap_or_else(|e| panic!("{interface}.{method} on {of:?}: {e}"))
    }

    pub fn try_call<B, R>(
        &self,
        of: (&str, &str),
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<R>
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
        R: zbus::export::serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let call = self
            .bus
            .call_method(Some(of.0), of.1, Some(interface), method, body);
        self.runtime.block_on(call)?.body().deserialize()
    }

    fn name_of(&self, of: (&str, &str)) -> zbus::Result<String> {
        let body = ("org.a11y.atspi.Accessible", "Name");
        let name: OwnedValue =
            self.try_call(of, "org.freedesktop.DBus.Properties", "Get", &body)?;
        Ok(name.try_into().expect("a string"))
    }

    /// The accessible called `name` below `of`. The app puts its objects on
    /// the bus after it has announced itself, and one at a time: an error is
    /// one that is not there yet.
    fn find(&self, of: &Accessible, name: &str) -> zbus::Result<Option<Accessible>> {
        let at = (of.0.as_str(), of.1.as_str());
        let children: Vec<Accessible> =
            self.try_call(at, "org.a11y.atspi.Accessible", "GetChildren", &())?;
        for child in children {
            if self.name_of((&child.0, child.1.as_str()))? == name {
                return Ok(Some(child));
            }
            if let Some(found) = self.find(&child, name)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Wait for the button `name` in `app` (a window joins its app when its
    /// first tree is built) and do its action, as a screen reader clicks.
    pub fn click_button(&self, app: &Accessible, name: &str, wait: Duration) {
        let started = Instant::now();
        let button = loop {
            let found = self.find(app, name);
            if let Ok(Some(button)) = found {
                break button;
            }
            assert!(
                started.elapsed() < wait,
                "no {name:?} in the app: {found:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        let at = (button.0.as_str(), button.1.as_str());
        let done: bool = self.call(at, "org.a11y.atspi.Action", "DoAction", &0i32);
        assert!(done);
    }
}
