//! How a probe of the live tests runs: `App::run`, or with its interface on a
//! thread of its own when `PROBE_INTERFACE_THREAD=1` (#3893). The tests pass
//! their environment on, so setting it runs them all that way.

use rinch::prelude::*;

#[allow(dead_code, reason = "each probe uses one of the two")]
pub fn run<F, M>(build: impl FnOnce() -> App<F, M> + Send + 'static)
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
    M: 'static,
{
    if on_interface_thread() {
        rinch::run_on_interface_thread(build);
    } else {
        build().run();
    }
}

#[allow(dead_code, reason = "each probe uses one of the two")]
pub fn try_run<F, M>(
    build: impl FnOnce() -> App<F, M> + Send + 'static,
) -> Result<(), rinch::RunError>
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
    M: 'static,
{
    if on_interface_thread() {
        rinch::try_run_on_interface_thread(build)
    } else {
        build().try_run()
    }
}

fn on_interface_thread() -> bool {
    std::env::var("PROBE_INTERFACE_THREAD").as_deref() == Ok("1")
}
