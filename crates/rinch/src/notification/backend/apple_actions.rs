//! The names rinch gives macOS action buttons and their categories (#3307).
//! Platform-neutral so it is tested everywhere.

use crate::notification::Event;

/// The prefix of every category rinch registers: the ones it may replace.
pub(crate) const CATEGORY_PREFIX: &str = "rinch-category-";
const ACTION_PREFIX: &str = "rinch-action-";

/// The identifier of the button at `index`.
pub(crate) fn action_identifier(index: usize) -> String {
    format!("{ACTION_PREFIX}{index}")
}

/// What a response's action identifier means, if it is one of rinch's
/// buttons.
pub(crate) fn action_event(identifier: &str) -> Option<Event> {
    let i = identifier.strip_prefix(ACTION_PREFIX)?;
    // Only the form `action_identifier` writes: no sign, no leading zero.
    if i.is_empty() || (i.len() > 1 && i.starts_with('0')) {
        return None;
    }
    if !i.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    i.parse().ok().map(Event::Action)
}

/// The category for a set of button labels, with or without
/// `UNNotificationCategoryOptionCustomDismissAction` (#3374): the same labels
/// in the same order, and the same option, name the same category, so it is
/// registered once. The labels are written out (length-prefixed, so no two
/// sets read alike), not hashed: a hash collision would show one notification
/// another's buttons. The option is a `dismiss;` marker before them, which no
/// label set can start with (each label starts with its length).
pub(crate) fn category_id(labels: &[String], custom_dismiss: bool) -> String {
    let mut id = String::from(CATEGORY_PREFIX);
    if custom_dismiss {
        id.push_str("dismiss;");
    }
    for label in labels {
        id.push_str(&format!("{}:{label};", label.len()));
    }
    id
}

/// How many categories rinch keeps registered. Labels that change with each
/// notification ("Reply to Bob") would otherwise grow the set for the life of
/// the process; past this, the least recently used category is dropped (a
/// notification still showing under it loses its buttons, which by then is
/// dozens of notifications old).
pub(crate) const MAX_CATEGORIES: usize = 64;

/// A category rinch registers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Category {
    /// Its identifier, [`category_id`] of the rest.
    pub(crate) id: String,
    /// Its buttons' labels, in order.
    pub(crate) labels: Vec<String>,
    /// Whether it has `UNNotificationCategoryOptionCustomDismissAction`: the
    /// center then reports a user's dismissal to the delegate.
    pub(crate) custom_dismiss: bool,
}

impl Category {
    pub(crate) fn new(labels: &[String], custom_dismiss: bool) -> Self {
        Category {
            id: category_id(labels, custom_dismiss),
            labels: labels.to_vec(),
            custom_dismiss,
        }
    }
}

/// The category a notification needs: one for its buttons, with the dismiss
/// option if anyone listens for a dismissal (macOS reports one only under a
/// category that has it, #3374). `None` when it needs neither, so it is added
/// with no category and waits for no write.
pub(crate) fn category_for(actions: &[String], wants_dismiss: bool) -> Option<Category> {
    (!actions.is_empty() || wants_dismiss).then(|| Category::new(actions, wants_dismiss))
}

/// rinch's categories, and the notifications waiting for one.
///
/// The center keeps one process-wide category set and
/// `setNotificationCategories` replaces all of it, asynchronously. So writes
/// go one at a time: while one is in flight, a notification whose category is
/// not yet written waits here (even one whose category the write in flight
/// carries, since the center may not have it yet), and when the write is done
/// the next one carries everything asked for meanwhile. Two shows can then
/// never write over each other, and no notification is added under a category
/// the center does not have yet.
pub(crate) struct Registry<T> {
    /// Every category wanted, least recently used first.
    known: Vec<Category>,
    /// The identifiers the center is known to have.
    written: Vec<String>,
    /// Notifications waiting for their category to be written.
    waiting: Vec<(T, String)>,
    /// Whether a write is in flight.
    busy: bool,
}

/// What to do after [`Registry::request`].
#[derive(Debug, PartialEq)]
pub(crate) enum Step<T> {
    /// The category is in the center: add the notification now.
    AddNow(T),
    /// It waits for the write in flight.
    Queued,
    /// Write this whole set (rinch's part of it), then call
    /// [`Registry::written`] with it.
    Write(Vec<Category>),
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Registry {
            known: Vec::new(),
            written: Vec::new(),
            waiting: Vec::new(),
            busy: false,
        }
    }
}

impl<T> Registry<T> {
    /// A notification `item` wants `category`.
    pub(crate) fn request(&mut self, item: T, category: Category) -> Step<T> {
        let ident = category.id.clone();
        match self.known.iter().position(|c| c.id == ident) {
            Some(i) => {
                let cat = self.known.remove(i);
                self.known.push(cat);
            }
            None => {
                self.known.push(category);
                self.evict();
            }
        }
        if !self.busy && self.written.contains(&ident) {
            return Step::AddNow(item);
        }
        self.waiting.push((item, ident));
        if self.busy {
            return Step::Queued;
        }
        self.busy = true;
        Step::Write(self.known.clone())
    }

    /// The center now has exactly `set` (as [`Step::Write`] gave it). Answers
    /// the notifications to add now, and the next set to write if more was
    /// asked for meanwhile (call this again once it is written).
    pub(crate) fn written(&mut self, set: &[Category]) -> (Vec<T>, Option<Vec<Category>>) {
        self.written = set.iter().map(|c| c.id.clone()).collect();
        let (ready, still): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|(_, c)| self.written.contains(c));
        self.waiting = still;
        let ready = ready.into_iter().map(|(t, _)| t).collect();
        let current: Vec<&String> = self.known.iter().map(|c| &c.id).collect();
        let changed = current.len() != self.written.len()
            || current.iter().any(|c| !self.written.contains(c));
        if changed || !self.waiting.is_empty() {
            (ready, Some(self.known.clone()))
        } else {
            self.busy = false;
            (ready, None)
        }
    }

    /// The app closed a notification before it was added (#3377): drop every
    /// waiting `item` that `closed` matches, so [`Registry::written`] never
    /// answers it and eviction no longer spares its category for it. Answers
    /// whether one was waiting.
    pub(crate) fn cancel(&mut self, closed: impl Fn(&T) -> bool) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|(t, _)| !closed(t));
        self.waiting.len() != before
    }

    /// Drop least recently used categories past [`MAX_CATEGORIES`], never one
    /// a waiting notification needs, nor the one just asked for (the last).
    fn evict(&mut self) {
        while self.known.len() > MAX_CATEGORIES {
            let candidates = self.known.len() - 1;
            let Some(i) = self.known[..candidates]
                .iter()
                .position(|c| !self.waiting.iter().any(|(_, w)| *w == c.id))
            else {
                return;
            };
            self.known.remove(i);
        }
    }
}
