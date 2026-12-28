//! What a browser needs to keep a request's limits: a timer that aborts it, and
//! a look at where it goes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use wasm_bindgen::prelude::*;
use web_sys::AbortController;
use web_time::Instant;

use super::js_err;
use crate::HttpError;
use crate::address::is_refused_literal;

#[wasm_bindgen]
extern "C" {
    // Of the global scope, so of a page and of a worker alike.
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(handler: &js_sys::Function, delay: i32) -> JsValue;
    #[wasm_bindgen(js_name = clearTimeout)]
    fn clear_timeout(id: &JsValue);
}

/// Aborts a request when its time is up. Dropped, it no longer does.
pub(crate) struct Timer {
    began: Instant,
    limit: Duration,
    abort: AbortController,
    /// `None` for a limit longer than a browser's timers.
    ring: Option<(JsValue, Closure<dyn FnMut()>)>,
    rang: Rc<Cell<bool>>,
}

impl Timer {
    pub(crate) fn start(limit: Duration, abort: &AbortController) -> Self {
        let rang = Rc::new(Cell::new(false));
        // Rounded up, as `rinch_core::set_timeout` does. A browser's timers end
        // at 24 days, and one set for longer rings at once.
        let ring = i32::try_from(limit.as_nanos().div_ceil(1_000_000))
            .ok()
            .map(|delay| {
                let (rang, abort) = (rang.clone(), abort.clone());
                let ring = Closure::<dyn FnMut()>::new(move || {
                    rang.set(true);
                    abort.abort();
                });
                (set_timeout(ring.as_ref().unchecked_ref(), delay), ring)
            });
        Self {
            began: Instant::now(),
            limit,
            abort: abort.clone(),
            ring,
            rang,
        }
    }

    /// Whether the time is up. Asked whenever something arrives, and by the
    /// clock: a browser holds back the timers of a page in the background.
    pub(crate) fn expired(&self) -> bool {
        if self.rang.get() {
            return true;
        }
        let expired = self.began.elapsed() >= self.limit;
        if expired {
            self.abort.abort();
        }
        expired
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some((id, _)) = &self.ring {
            clear_timeout(id);
        }
    }
}

/// Refuse `url`, an absolute one, if it names an address that is not public.
pub(super) fn check_address(url: &str) -> Result<(), HttpError> {
    let url = web_sys::Url::new(url).map_err(|e| HttpError::InvalidRequest(js_err(&e)))?;
    if is_refused_literal(&url.hostname()) {
        return Err(HttpError::AddressNotAllowed);
    }
    Ok(())
}
