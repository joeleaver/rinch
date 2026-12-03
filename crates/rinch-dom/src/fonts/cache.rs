use super::substitute::SystemMatch;
use parley::fontique::FamilyId;

/// Distinct stacks kept per thread before the cache is dropped and rebuilt.
pub(super) const STACK_CACHE_LIMIT: usize = 4096;

/// The first `sans-serif` and `serif` faces of a context.
pub(super) type StackCacheKey = (Option<FamilyId>, Option<FamilyId>);

pub(super) type StackCache =
    std::collections::HashMap<StackCacheKey, std::collections::HashMap<String, Option<String>>>;

thread_local! {
    /// first `sans-serif` and `serif` faces → stack → `Some(finished stack)`
    /// or `None` (use the stack as written).
    pub(super) static STACK_CACHE: std::cell::RefCell<StackCache> =
        std::cell::RefCell::new(StackCache::new());

    /// (first `sans-serif` and `serif` faces, lowercased family name) → the
    /// system's answer for it, `None` included ([`memoized`]).
    pub(super) static SYSTEM_MATCH_CACHE: std::cell::RefCell<
        std::collections::HashMap<(StackCacheKey, String), Option<SystemMatch>>,
    > = std::cell::RefCell::new(std::collections::HashMap::new());
}
