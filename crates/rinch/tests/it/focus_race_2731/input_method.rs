//! #3893: an input method composes into the focused field,
//! with the app's interface on its own thread as without
//! (`PROBE_INTERFACE_THREAD=1`). The test is the compositor's input method
//! (`zwp_input_method_v2`).

use std::os::unix::net::UnixStream;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{Event, ZwpInputMethodV2},
    zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
};

use super::{Probe, keys, runtime_dir, socket};

#[derive(Default)]
struct Method {
    /// A field takes text.
    active: bool,
    /// How many `done`s came: the serial of the next commit.
    done: u32,
}

impl Dispatch<ZwpInputMethodV2, ()> for Method {
    fn event(
        this: &mut Self,
        _: &ZwpInputMethodV2,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::Activate => this.active = true,
            Event::Deactivate => this.active = false,
            Event::Done => this.done += 1,
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Method {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Method: ignore wl_seat::WlSeat);
delegate_noop!(Method: ignore ZwpInputMethodManagerV2);
delegate_noop!(Method: ignore ZwpInputPopupSurfaceV2);

#[test]
#[ignore = "needs sway or labwc: run inside scripts/isolated-session.sh"]
fn an_input_method_writes_into_the_field() {
    // The seat's keyboard, without which no window is focused.
    let _keyboard = keys::Keyboard::new(&socket(), &runtime_dir());
    let stream = UnixStream::connect(socket()).expect("connect to the compositor");
    let connection = Connection::from_socket(stream).expect("a Wayland connection");
    let (globals, mut queue): (_, EventQueue<Method>) =
        registry_queue_init(&connection).expect("the registry");
    let qh = queue.handle();
    let manager: ZwpInputMethodManagerV2 = globals.bind(&qh, 1..=1, ()).expect("input methods");
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).expect("a seat");
    let input_method = manager.get_input_method(&seat, &qh, ());
    let mut method = Method::default();
    queue.roundtrip(&mut method).expect("a roundtrip");

    let mut probe = Probe::start("start");
    probe.wait_for("PROBE ready");
    // The app asked for text input: it hears of the method (`Ime::Enabled`)
    // only once its own request has reached the compositor.
    while !method.active || method.done == 0 {
        queue.blocking_dispatch(&mut method).expect("dispatch");
    }
    // Composed first, then committed: the field's value has the committed text
    // and nothing of the composition.
    input_method.set_preedit_string("ni".into(), 0, 2);
    input_method.commit(method.done);
    queue.roundtrip(&mut method).expect("a roundtrip");
    input_method.commit_string("你好".into());
    input_method.commit(method.done);
    queue.roundtrip(&mut method).expect("a roundtrip");
    probe.wait_for("PROBE value 你好");
}
