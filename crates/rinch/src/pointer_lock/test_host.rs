//! A [`PointerLockHost`] that records what it was asked, for tests.
use super::*;

#[derive(Debug, Default)]
pub(crate) struct Log {
    pub locks: Vec<&'static str>,
    pub unlocks: usize,
}

pub(crate) struct FakeHost {
    pub log: Rc<RefCell<Log>>,
    pub grant: Result<Option<PointerLockMode>, PointerLockError>,
}

impl PointerLockHost for FakeHost {
    fn lock(
        &mut self,
        target: &PointerLockTarget,
    ) -> Result<Option<PointerLockMode>, PointerLockError> {
        self.log.borrow_mut().locks.push(match target {
            PointerLockTarget::Window => "window",
            PointerLockTarget::Element(_) => "element",
        });
        self.grant.clone()
    }
    fn unlock(&mut self) {
        self.log.borrow_mut().unlocks += 1;
    }
}

/// Install a host that grants `grant`; answers its log.
pub(crate) fn install(
    grant: Result<Option<PointerLockMode>, PointerLockError>,
) -> Rc<RefCell<Log>> {
    let log = Rc::new(RefCell::new(Log::default()));
    set_pointer_lock_host(Some(Box::new(FakeHost {
        log: log.clone(),
        grant,
    })));
    log
}
