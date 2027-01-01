//! The view iOS's keyboard types into: a `UITextInput` of rinch's own.
//!
//! winit's view is a `UIKeyInput` and no more, which gets letters and a
//! backspace. Composition, corrections, dictation and a keyboard chosen for
//! the field all need the text around the caret, so while a field has the
//! focus an empty view beside winit's is the first responder instead. Touches
//! and drawing stay winit's.
//!
//! UIKit asks about the text in the middle of a key, where the app can not be
//! reached, so it reads and edits a copy (`shell::typing_mirror`). Each edit
//! waits in [`take_edits`] for the loop, which `wake` turns, and after the turn
//! [`type_into`] holds the copy against the field.
//!
//! Nothing here may be borrowed across a call into UIKit: it asks back.

use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSAttributedStringKey, NSComparisonResult, NSDictionary, NSInteger, NSObjectProtocol,
    NSRange, NSString,
};
use objc2_ui_kit::{
    NSWritingDirection, UIKeyInput, UIKeyboardType, UIResponder, UIReturnKeyType,
    UITextAutocapitalizationType, UITextAutocorrectionType, UITextInlinePredictionType,
    UITextInput, UITextInputDelegate, UITextInputStringTokenizer, UITextInputTokenizer,
    UITextInputTraits, UITextLayoutDirection, UITextPosition, UITextRange, UITextSelectionRect,
    UITextSmartDashesType, UITextSmartInsertDeleteType, UITextSmartQuotesType,
    UITextSpellCheckingType, UITextStorageDirection, UIView,
};
use rinch_core::ElementBounds;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::app::typing::{Capitals, EnterKey, Keys, TypingState, TypingTraits};
use crate::shell::typing_mirror::{TypingEdit, TypingMirror};

thread_local! {
    /// The one there is, made for the first field and kept.
    static VIEW: OnceCell<Retained<TextInputView>> = const { OnceCell::new() };
}

pub(crate) struct State {
    mirror: RefCell<TypingMirror>,
    traits: Cell<TypingTraits>,
    /// The caret, in the view's points, which are the window's.
    caret: Cell<CGRect>,
    /// What the keyboard did and the app has not done yet.
    edits: RefCell<Vec<TypingEdit>>,
    wake: fn(),
    /// The keyboard, which UIKit sets.
    delegate: RefCell<Weak<ProtocolObject<dyn UITextInputDelegate>>>,
    tokenizer: OnceCell<Retained<UITextInputStringTokenizer>>,
}

define_class!(
    // SAFETY: `UITextPosition` asks nothing of a subclass, and this one has no
    // `Drop`.
    #[unsafe(super(UITextPosition))]
    #[name = "RinchTextPosition"]
    #[ivars = usize]
    struct Position;
);

impl Position {
    fn at(at: usize, mtm: MainThreadMarker) -> Retained<UITextPosition> {
        let this = Self::alloc(mtm).set_ivars(at);
        // SAFETY: the superclass's `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.into_super()
    }
}

define_class!(
    // SAFETY: a `UITextRange` is subclassed to answer these three, and this
    // one has no `Drop`.
    #[unsafe(super(UITextRange))]
    #[name = "RinchTextRange"]
    #[ivars = Range<usize>]
    struct Span;

    impl Span {
        #[unsafe(method_id(start))]
        fn start(&self) -> Retained<UITextPosition> {
            Position::at(self.ivars().start, self.mtm())
        }

        #[unsafe(method_id(end))]
        fn end(&self) -> Retained<UITextPosition> {
            Position::at(self.ivars().end, self.mtm())
        }

        #[unsafe(method(isEmpty))]
        fn is_empty(&self) -> bool {
            self.ivars().is_empty()
        }
    }
);

impl Span {
    fn over(range: Range<usize>, mtm: MainThreadMarker) -> Retained<UITextRange> {
        let this = Self::alloc(mtm).set_ivars(range);
        // SAFETY: the superclass's `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.into_super()
    }
}

/// Where a position of UIKit's is. All it has are ours.
fn at(position: &UITextPosition) -> usize {
    position
        .downcast_ref::<Position>()
        .map_or(0, |p| *p.ivars())
}

fn span(range: &UITextRange) -> Range<usize> {
    let (start, end) = (at(&range.start()), at(&range.end()));
    start.min(end)..start.max(end)
}

/// Whether a direction on the screen goes back in the text, as if that ran
/// left to right.
fn is_back(direction: UITextLayoutDirection) -> bool {
    [UITextLayoutDirection::Left, UITextLayoutDirection::Up].contains(&direction)
}

define_class!(
    // SAFETY: a `UIView` may be subclassed, no method here calls `super`
    // where it has to, and there is no `Drop`.
    #[unsafe(super(UIView, UIResponder))]
    #[name = "RinchTextInputView"]
    #[ivars = State]
    struct TextInputView;

    impl TextInputView {
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for TextInputView {}

    unsafe impl UITextInputTraits for TextInputView {
        #[unsafe(method(keyboardType))]
        fn keyboard_type(&self) -> UIKeyboardType {
            match self.ivars().traits.get().keys {
                Keys::Text => UIKeyboardType::Default,
                Keys::Number => UIKeyboardType::NumberPad,
                Keys::Decimal => UIKeyboardType::DecimalPad,
                Keys::NumberInput => UIKeyboardType::NumbersAndPunctuation,
                Keys::Phone => UIKeyboardType::PhonePad,
                Keys::Email => UIKeyboardType::EmailAddress,
                Keys::Url => UIKeyboardType::URL,
                Keys::Search => UIKeyboardType::WebSearch,
            }
        }

        #[unsafe(method(returnKeyType))]
        fn return_key_type(&self) -> UIReturnKeyType {
            match self.ivars().traits.get().enter {
                EnterKey::Return => UIReturnKeyType::Default,
                EnterKey::Done => UIReturnKeyType::Done,
                EnterKey::Go => UIReturnKeyType::Go,
                EnterKey::Next => UIReturnKeyType::Next,
                EnterKey::Search => UIReturnKeyType::Search,
                EnterKey::Send => UIReturnKeyType::Send,
            }
        }

        #[unsafe(method(autocapitalizationType))]
        fn autocapitalization_type(&self) -> UITextAutocapitalizationType {
            match self.ivars().traits.get().capitals {
                Capitals::None => UITextAutocapitalizationType::None,
                Capitals::Sentences => UITextAutocapitalizationType::Sentences,
                Capitals::Words => UITextAutocapitalizationType::Words,
                Capitals::Characters => UITextAutocapitalizationType::AllCharacters,
            }
        }

        #[unsafe(method(autocorrectionType))]
        fn autocorrection_type(&self) -> UITextAutocorrectionType {
            match self.ivars().traits.get().autocorrect {
                true => UITextAutocorrectionType::Default,
                false => UITextAutocorrectionType::No,
            }
        }

        #[unsafe(method(spellCheckingType))]
        fn spell_checking_type(&self) -> UITextSpellCheckingType {
            match self.ivars().traits.get().spellcheck {
                true => UITextSpellCheckingType::Default,
                false => UITextSpellCheckingType::No,
            }
        }

        #[unsafe(method(isSecureTextEntry))]
        fn is_secure_text_entry(&self) -> bool {
            self.ivars().traits.get().secure
        }

        /// A field that is not to be corrected gets the quotes and dashes that
        /// were typed.
        #[unsafe(method(smartQuotesType))]
        fn smart_quotes_type(&self) -> UITextSmartQuotesType {
            match self.ivars().traits.get().autocorrect {
                true => UITextSmartQuotesType::Default,
                false => UITextSmartQuotesType::No,
            }
        }

        #[unsafe(method(smartDashesType))]
        fn smart_dashes_type(&self) -> UITextSmartDashesType {
            match self.ivars().traits.get().autocorrect {
                true => UITextSmartDashesType::Default,
                false => UITextSmartDashesType::No,
            }
        }

        /// The grey rest of a sentence comes as marked text, which would be
        /// shown, and committed, as a composition.
        #[unsafe(method(inlinePredictionType))]
        fn inline_prediction_type(&self) -> UITextInlinePredictionType {
            UITextInlinePredictionType::No
        }

        /// The spaces around a cut or a paste are the app's.
        #[unsafe(method(smartInsertDeleteType))]
        fn smart_insert_delete_type(&self) -> UITextSmartInsertDeleteType {
            UITextSmartInsertDeleteType::No
        }
    }

    unsafe impl UIKeyInput for TextInputView {
        /// Always: at the start of an empty block a backspace is still one.
        #[unsafe(method(hasText))]
        fn has_text(&self) -> bool {
            true
        }

        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: &NSString) {
            self.edit(|m| m.insert(&text.to_string()));
        }

        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            self.edit(TypingMirror::delete_backward);
        }
    }

    unsafe impl UITextInput for TextInputView {
        #[unsafe(method_id(textInRange:))]
        fn text_in_range(&self, range: &UITextRange) -> Option<Retained<NSString>> {
            Some(NSString::from_str(&self.read(|m| m.text_in(span(range)))))
        }

        #[unsafe(method(replaceRange:withText:))]
        fn replace(&self, range: &UITextRange, text: &NSString) {
            let range = span(range);
            self.edit(|m| m.replace(range, &text.to_string()));
        }

        #[unsafe(method_id(selectedTextRange))]
        fn selected(&self) -> Option<Retained<UITextRange>> {
            Some(Span::over(self.read(TypingMirror::selection), self.mtm()))
        }

        #[unsafe(method(setSelectedTextRange:))]
        fn select(&self, range: Option<&UITextRange>) {
            if let Some(range) = range.map(span) {
                self.edit(|m| m.select(range));
            }
        }

        #[unsafe(method_id(markedTextRange))]
        fn marked(&self) -> Option<Retained<UITextRange>> {
            let marked = self.read(TypingMirror::marked);
            marked.map(|marked| Span::over(marked, self.mtm()))
        }

        #[unsafe(method_id(markedTextStyle))]
        fn marked_style(
            &self,
        ) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
            None
        }

        #[unsafe(method(setMarkedTextStyle:))]
        fn set_marked_style(
            &self,
            _style: Option<&NSDictionary<NSAttributedStringKey, AnyObject>>,
        ) {
        }

        #[unsafe(method(setMarkedText:selectedRange:))]
        fn set_marked(&self, text: Option<&NSString>, selected: NSRange) {
            let text = text.map(NSString::to_string).unwrap_or_default();
            // `NSNotFound` is past every end, and clamped to it.
            let end = selected.location.saturating_add(selected.length);
            self.edit(|m| m.set_marked(&text, selected.location..end));
        }

        #[unsafe(method(unmarkText))]
        fn unmark(&self) {
            self.edit(TypingMirror::unmark);
        }

        #[unsafe(method_id(beginningOfDocument))]
        fn beginning(&self) -> Retained<UITextPosition> {
            Position::at(0, self.mtm())
        }

        #[unsafe(method_id(endOfDocument))]
        fn end(&self) -> Retained<UITextPosition> {
            Position::at(self.read(TypingMirror::len), self.mtm())
        }

        #[unsafe(method_id(textRangeFromPosition:toPosition:))]
        fn range(&self, from: &UITextPosition, to: &UITextPosition) -> Option<Retained<UITextRange>> {
            let (from, to) = (at(from), at(to));
            Some(Span::over(from.min(to)..from.max(to), self.mtm()))
        }

        #[unsafe(method_id(positionFromPosition:offset:))]
        fn offset(&self, from: &UITextPosition, offset: NSInteger) -> Option<Retained<UITextPosition>> {
            let to = self.step(from, offset);
            to.map(|to| Position::at(to, self.mtm()))
        }

        #[unsafe(method_id(positionFromPosition:inDirection:offset:))]
        fn offset_towards(
            &self,
            from: &UITextPosition,
            direction: UITextLayoutDirection,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            let by = if is_back(direction) { -offset } else { offset };
            let to = self.step_towards(from, direction, by);
            to.map(|to| Position::at(to, self.mtm()))
        }

        #[unsafe(method(comparePosition:toPosition:))]
        fn compare(&self, a: &UITextPosition, b: &UITextPosition) -> NSComparisonResult {
            at(a).cmp(&at(b)).into()
        }

        #[unsafe(method(offsetFromPosition:toPosition:))]
        fn distance(&self, from: &UITextPosition, to: &UITextPosition) -> NSInteger {
            at(to) as NSInteger - at(from) as NSInteger
        }

        #[unsafe(method_id(inputDelegate))]
        fn delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
            self.ivars().delegate.borrow().load()
        }

        #[unsafe(method(setInputDelegate:))]
        fn set_delegate(&self, delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>) {
            let delegate = delegate.map_or_else(Weak::default, Weak::new);
            self.ivars().delegate.replace(delegate);
        }

        #[unsafe(method_id(tokenizer))]
        fn tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
            let tokenizer = self.ivars().tokenizer.get_or_init(|| {
                // SAFETY: the view is a `UITextInput`, and is never freed.
                unsafe { UITextInputStringTokenizer::initWithTextInput(self.mtm().alloc(), self) }
            });
            ProtocolObject::from_retained(tokenizer.clone())
        }

        #[unsafe(method_id(positionWithinRange:farthestInDirection:))]
        fn farthest(
            &self,
            range: &UITextRange,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextPosition>> {
            Some(if is_back(direction) { range.start() } else { range.end() })
        }

        #[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
        fn extend(
            &self,
            position: &UITextPosition,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextRange>> {
            let from = at(position);
            let by = if is_back(direction) { -1 } else { 1 };
            let to = self.step_towards(position, direction, by);
            to.map(|to| Span::over(from.min(to)..from.max(to), self.mtm()))
        }

        #[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
        fn writing_direction(
            &self,
            _position: &UITextPosition,
            _direction: UITextStorageDirection,
        ) -> NSWritingDirection {
            NSWritingDirection::Natural
        }

        #[unsafe(method(setBaseWritingDirection:forRange:))]
        fn set_writing_direction(&self, _direction: NSWritingDirection, _range: &UITextRange) {}

        // Only where the caret is, is known: enough for what the keyboard
        // puts beside it, a candidate list or a correction to refuse.

        #[unsafe(method(firstRectForRange:))]
        fn first_rect(&self, _range: &UITextRange) -> CGRect {
            self.ivars().caret.get()
        }

        #[unsafe(method(caretRectForPosition:))]
        fn caret_rect(&self, _position: &UITextPosition) -> CGRect {
            self.ivars().caret.get()
        }

        #[unsafe(method_id(selectionRectsForRange:))]
        fn selection_rects(&self, _range: &UITextRange) -> Retained<NSArray<UITextSelectionRect>> {
            NSArray::new()
        }

        #[unsafe(method_id(closestPositionToPoint:))]
        fn closest(&self, _point: CGPoint) -> Option<Retained<UITextPosition>> {
            Some(Position::at(self.read(|m| m.selection().end), self.mtm()))
        }

        #[unsafe(method_id(closestPositionToPoint:withinRange:))]
        fn closest_within(
            &self,
            _point: CGPoint,
            range: &UITextRange,
        ) -> Option<Retained<UITextPosition>> {
            let range = span(range);
            let at = self.read(|m| m.selection().end);
            Some(Position::at(at.clamp(range.start, range.end), self.mtm()))
        }

        #[unsafe(method_id(characterRangeAtPoint:))]
        fn character_at(&self, _point: CGPoint) -> Option<Retained<UITextRange>> {
            None
        }
    }
);

impl TextInputView {
    fn new(state: State, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        // No size: it is never seen or touched. At the window's corner, so
        // that its points are the window's.
        // SAFETY: `UIView`'s own initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }

    fn read<T>(&self, read: impl FnOnce(&TypingMirror) -> T) -> T {
        read(&self.ivars().mirror.borrow())
    }

    /// The place `offset` units on from `from`, if the text has it.
    fn step(&self, from: &UITextPosition, offset: NSInteger) -> Option<usize> {
        let to = at(from).checked_add_signed(offset)?;
        (to <= self.read(TypingMirror::len)).then_some(to)
    }

    /// [`step`](Self::step), by lines for up and down.
    fn step_towards(
        &self,
        from: &UITextPosition,
        direction: UITextLayoutDirection,
        by: NSInteger,
    ) -> Option<usize> {
        if [UITextLayoutDirection::Up, UITextLayoutDirection::Down].contains(&direction) {
            return Some(self.read(|m| m.lines_from(at(from), by)));
        }
        self.step(from, by)
    }

    /// The keyboard's own edit, which it needs not be told of.
    fn edit(&self, edit: impl FnOnce(&mut TypingMirror) -> Vec<TypingEdit>) {
        let edits = edit(&mut self.ivars().mirror.borrow_mut());
        if !edits.is_empty() {
            self.ivars().edits.borrow_mut().extend(edits);
            (self.ivars().wake)();
        }
    }

    /// Bring the copy in step with `now`, the keyboard told of what it did not
    /// do itself.
    fn follow(&self, now: &TypingState) {
        let mut next = self.ivars().mirror.borrow().clone();
        let corrected = next.reconcile(now);
        let delegate = self.ivars().delegate.borrow().load();
        let this = ProtocolObject::from_ref(self);
        if let Some(delegate) = &delegate {
            if corrected.text {
                delegate.textWillChange(Some(this));
            }
            if corrected.selection {
                delegate.selectionWillChange(Some(this));
            }
        }
        self.ivars().mirror.replace(next);
        if let Some(delegate) = &delegate {
            if corrected.selection {
                delegate.selectionDidChange(Some(this));
            }
            if corrected.text {
                delegate.textDidChange(Some(this));
            }
        }
    }
}

/// Have the keyboard up over `window` and typing into the field `now` is, its
/// caret at `caret` (in points). `start` brings it up; without it a keyboard
/// the system has given to something of its own (a sheet's search field) is
/// left there. `wake` is called, inside UIKit's own call, when there is
/// something in [`take_edits`].
///
/// With edits still waiting there nothing is compared: the field is behind.
pub(crate) fn type_into(
    window: &dyn Window,
    now: &TypingState,
    caret: Option<ElementBounds>,
    start: bool,
    wake: fn(),
) {
    let (Some(mtm), Ok(RawWindowHandle::UiKit(handle))) = (
        MainThreadMarker::new(),
        window.window_handle().map(|h| h.as_raw()),
    ) else {
        return;
    };
    let view = VIEW.with(|view| {
        let made = view.get_or_init(|| {
            let state = State {
                mirror: RefCell::default(),
                traits: Cell::new(now.traits),
                caret: Cell::new(CGRect::ZERO),
                edits: RefCell::default(),
                wake,
                delegate: RefCell::default(),
                tokenizer: OnceCell::new(),
            };
            TextInputView::new(state, mtm)
        });
        made.clone()
    });
    if let Some(c) = caret {
        view.ivars().caret.set(CGRect {
            origin: CGPoint::new(c.x.into(), c.y.into()),
            size: CGSize::new(c.width.into(), c.height.into()),
        });
    }
    if !view.ivars().edits.borrow().is_empty() {
        return;
    }
    let another_keyboard = view.ivars().traits.replace(now.traits) != now.traits;
    view.follow(now);

    // SAFETY: winit's live view, on the main thread.
    let host: &UIView = unsafe { handle.ui_view.cast().as_ref() };
    // Not in winit's view: a first responder that resigns hands on to the next
    // in its chain that will have it, and winit's would, its keyboard up.
    let Some(host) = host.window() else {
        return;
    };
    if view.window().as_ref() != Some(&host) {
        host.addSubview(&view);
    }
    if start {
        view.becomeFirstResponder();
    } else if another_keyboard {
        view.reloadInputViews();
    }
}

/// Put the keyboard away. What it did to the field that is gone is dropped.
pub(crate) fn stop_typing() {
    let Some(view) = VIEW.with(|view| view.get().cloned()) else {
        return;
    };
    view.ivars().edits.take();
    view.resignFirstResponder();
}

/// What the keyboard did since this was last asked, in order.
pub(crate) fn take_edits() -> Vec<TypingEdit> {
    VIEW.with(|view| view.get().map(|view| view.ivars().edits.take()))
        .unwrap_or_default()
}
