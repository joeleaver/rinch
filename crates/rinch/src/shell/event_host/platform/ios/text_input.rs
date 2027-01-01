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
//! waits in [`take_asks`] for the loop, which `wake` turns, and after the turn
//! [`type_into`] holds the copy against the field.
//!
//! It is also who iOS's edit menu is about ([`show_menu`]). The menu and a
//! hardware keyboard's chords ask the first responder what it can do and have
//! it do it, and only a paste asked for that way reads the clipboard without
//! the system asking the user.
//!
//! Nothing here may be borrowed across a call into UIKit: it asks back.

use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSAttributedStringKey, NSComparisonResult, NSDictionary, NSInteger, NSObjectProtocol,
    NSRange, NSString,
};
use objc2_ui_kit::{
    NSWritingDirection, UIEditMenuConfiguration, UIEditMenuInteraction,
    UIEditMenuInteractionAnimating, UIEditMenuInteractionDelegate, UIKeyCommand, UIKeyInput,
    UIKeyInputDownArrow, UIKeyInputUpArrow, UIKeyModifierFlags, UIKeyboardType, UIResponder,
    UIResponderStandardEditActions, UIReturnKeyType, UITextAutocapitalizationType,
    UITextAutocorrectionType, UITextInlinePredictionType, UITextInput, UITextInputDelegate,
    UITextInputStringTokenizer, UITextInputTokenizer, UITextInputTraits, UITextLayoutDirection,
    UITextPosition, UITextRange, UITextSelectionRect, UITextSmartDashesType,
    UITextSmartInsertDeleteType, UITextSmartQuotesType, UITextSpellCheckingType,
    UITextStorageDirection, UIView, UIWindow,
};
use rinch_core::ElementBounds;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use super::handles;
use crate::app::TextEditAction;
use crate::app::touch_selection::SelectionEnds;
use crate::app::typing::{Capitals, EnterKey, Keys, TypingState, TypingTraits};
use crate::shell::typing_mirror::{TypingEdit, TypingMirror};

thread_local! {
    /// The one there is, made for the first field and kept.
    static VIEW: OnceCell<Retained<TextInputView>> = const { OnceCell::new() };
}

/// What UIKit had done to the text, for the app to do.
#[derive(Clone, Debug)]
pub(crate) enum Ask {
    Type(TypingEdit),
    /// An item of the edit menu, or its chord. Never Paste.
    Edit(TextEditAction),
    /// Paste this, in whichever of the two forms suits the field.
    #[cfg(feature = "clipboard")]
    Paste {
        text: Option<String>,
        html: Option<String>,
    },
    /// Up or Down on a hardware keyboard.
    Vertical {
        down: bool,
        shift: bool,
    },
    /// A finger on the space bar has moved by this much, in points, or has
    /// let go.
    Caret(Option<(f64, f64)>),
    Handle(handles::HandleDrag),
}

/// What the edit menu and its chords may do now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Allowed {
    pub(crate) cut: bool,
    pub(crate) copy: bool,
    pub(crate) paste: bool,
    pub(crate) select_all: bool,
}

pub(crate) struct State {
    mirror: RefCell<TypingMirror>,
    traits: Cell<TypingTraits>,
    /// The caret, in the view's points, which are the window's.
    caret: Cell<CGRect>,
    /// What the keyboard did and the app has not done yet.
    asks: RefCell<Vec<Ask>>,
    wake: fn(),
    allowed: Cell<Allowed>,
    /// `None` before iOS 16.
    menu: OnceCell<Option<Retained<UIEditMenuInteraction>>>,
    /// What the menu points at, in the view's points.
    anchor: Cell<CGRect>,
    menu_up: Cell<bool>,
    /// Where the finger on the space bar was last.
    floating: Cell<Option<CGPoint>>,
    /// [`TextInputView::follow`] is telling the keyboard of a change.
    following: Cell<bool>,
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

        #[unsafe(method(canPerformAction:withSender:))]
        fn can_perform(&self, action: Sel, sender: Option<&AnyObject>) -> bool {
            let allowed = self.ivars().allowed.get();
            if action == sel!(cut:) {
                allowed.cut
            } else if action == sel!(copy:) {
                allowed.copy
            } else if action == sel!(paste:) {
                allowed.paste && clipboard_has_something()
            } else if action == sel!(selectAll:) {
                allowed.select_all
            } else {
                // SAFETY: the superclass's own, with the arguments it was
                // called with.
                unsafe { msg_send![super(self), canPerformAction: action, withSender: sender] }
            }
        }

        /// Up and Down, which UIKit would move by lines that only the document
        /// knows. Not while composing: they choose a candidate.
        #[unsafe(method_id(keyCommands))]
        fn key_commands(&self) -> Option<Retained<NSArray<UIKeyCommand>>> {
            self.arrows()
        }

        #[unsafe(method(rinchUp:))]
        fn up(&self, command: &UIKeyCommand) {
            self.vertical(false, command);
        }

        #[unsafe(method(rinchDown:))]
        fn down(&self, command: &UIKeyCommand) {
            self.vertical(true, command);
        }
    }

    unsafe impl NSObjectProtocol for TextInputView {}

    unsafe impl UIResponderStandardEditActions for TextInputView {
        #[unsafe(method(cut:))]
        fn cut(&self, _sender: Option<&AnyObject>) {
            self.ask(Ask::Edit(TextEditAction::Cut));
        }

        #[unsafe(method(copy:))]
        fn copy(&self, _sender: Option<&AnyObject>) {
            self.ask(Ask::Edit(TextEditAction::Copy));
        }

        /// Read here and not on the loop's turn: iOS lets the reads made in
        /// this call through, and asks the user about any other.
        #[unsafe(method(paste:))]
        fn paste(&self, _sender: Option<&AnyObject>) {
            #[cfg(feature = "clipboard")]
            {
                use crate::clipboard;
                let text = clipboard::has_text().then(|| clipboard::paste_text().ok());
                let html = clipboard::has_html().then(|| clipboard::paste_html().ok());
                self.ask(Ask::Paste {
                    text: text.flatten(),
                    html: html.flatten(),
                });
            }
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            self.ask(Ask::Edit(TextEditAction::SelectAll));
        }
    }

    unsafe impl UIEditMenuInteractionDelegate for TextInputView {
        #[unsafe(method(editMenuInteraction:targetRectForConfiguration:))]
        fn target_rect(
            &self,
            _menu: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
        ) -> CGRect {
            self.ivars().anchor.get()
        }

        #[unsafe(method(editMenuInteraction:willDismissMenuForConfiguration:animator:))]
        fn will_dismiss(
            &self,
            _menu: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
            _animator: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            self.ivars().menu_up.set(false);
        }
    }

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

        // A finger on the space bar.

        #[unsafe(method(beginFloatingCursorAtPoint:))]
        fn begin_floating(&self, point: CGPoint) {
            self.ivars().floating.set(Some(point));
        }

        #[unsafe(method(updateFloatingCursorAtPoint:))]
        fn update_floating(&self, point: CGPoint) {
            if let Some(from) = self.ivars().floating.replace(Some(point)) {
                let by = (point.x - from.x, point.y - from.y);
                self.ask(Ask::Caret(Some(by)));
            }
        }

        #[unsafe(method(endFloatingCursor))]
        fn end_floating(&self) {
            self.ivars().floating.set(None);
            self.ask(Ask::Caret(None));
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
    ///
    /// Told that the selection will change, the keyboard takes the correction
    /// it had ready for the word at the old caret, and types a space after
    /// it. The app has moved on by then: that would go over what it has just
    /// selected.
    fn edit(&self, edit: impl FnOnce(&mut TypingMirror) -> Vec<TypingEdit>) {
        if self.ivars().following.get() {
            return;
        }
        let edits = edit(&mut self.ivars().mirror.borrow_mut());
        for edit in edits {
            self.ask(Ask::Type(edit));
        }
    }

    fn ask(&self, ask: Ask) {
        self.ivars().asks.borrow_mut().push(ask);
        (self.ivars().wake)();
    }

    fn vertical(&self, down: bool, command: &UIKeyCommand) {
        let shift = command.modifierFlags().contains(UIKeyModifierFlags::Shift);
        self.ask(Ask::Vertical { down, shift });
    }

    fn arrows(&self) -> Option<Retained<NSArray<UIKeyCommand>>> {
        if self.read(|m| m.marked().is_some()) {
            return None;
        }
        // SAFETY: constants of UIKit.
        let arrows = unsafe { [UIKeyInputUpArrow, UIKeyInputDownArrow] };
        let mut commands = Vec::new();
        for shift in [UIKeyModifierFlags(0), UIKeyModifierFlags::Shift] {
            for (arrow, action) in arrows.iter().zip([sel!(rinchUp:), sel!(rinchDown:)]) {
                // SAFETY: both are methods of this class that take the
                // command.
                let command = unsafe {
                    UIKeyCommand::keyCommandWithInput_modifierFlags_action(
                        arrow,
                        shift,
                        action,
                        self.mtm(),
                    )
                };
                command.setWantsPriorityOverSystemBehavior(true);
                commands.push(command);
            }
        }
        Some(NSArray::from_retained_slice(&commands))
    }

    fn menu(&self) -> Option<&UIEditMenuInteraction> {
        let menu = self.ivars().menu.get_or_init(|| {
            has_edit_menu().then(|| {
                let menu = UIEditMenuInteraction::initWithDelegate(
                    self.mtm().alloc(),
                    Some(ProtocolObject::from_ref(self)),
                );
                self.addInteraction(ProtocolObject::from_ref(&*menu));
                menu
            })
        });
        menu.as_deref()
    }

    /// Bring the copy in step with `now`, the keyboard told of what it did not
    /// do itself.
    fn follow(&self, now: &TypingState) {
        let mut next = self.ivars().mirror.borrow().clone();
        let corrected = next.reconcile(now);
        let delegate = self.ivars().delegate.borrow().load();
        let this = ProtocolObject::from_ref(self);
        self.ivars().following.set(true);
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
        self.ivars().following.set(false);
    }
}

/// Have the keyboard up over `window` and typing into the field `now` is, its
/// caret at `caret` (in points). `start` brings it up; without it a keyboard
/// the system has given to something of its own (a sheet's search field) is
/// left there. `wake` is called, inside UIKit's own call, when there is
/// something in [`take_asks`].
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
                asks: RefCell::default(),
                wake,
                allowed: Cell::default(),
                menu: OnceCell::new(),
                anchor: Cell::new(CGRect::ZERO),
                menu_up: Cell::new(false),
                floating: Cell::new(None),
                following: Cell::new(false),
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
    if !view.ivars().asks.borrow().is_empty() {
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
    let Some(view) = view() else {
        return;
    };
    hide_menu();
    handles::remove();
    view.ivars().floating.set(None);
    view.ivars().asks.take();
    view.resignFirstResponder();
}

fn view() -> Option<Retained<TextInputView>> {
    VIEW.with(|view| view.get().cloned())
}

/// Something for the app to do that a view beside this one was asked for.
pub(super) fn ask(ask: Ask) {
    if let Some(view) = view() {
        view.ask(ask);
    }
}

/// What UIKit had done since this was last asked, in order.
pub(crate) fn take_asks() -> Vec<Ask> {
    view().map(|v| v.ivars().asks.take()).unwrap_or_default()
}

/// Whether there is something to paste, which the system lets anyone know.
fn clipboard_has_something() -> bool {
    #[cfg(feature = "clipboard")]
    return crate::clipboard::has_text() || crate::clipboard::has_html();
    #[cfg(not(feature = "clipboard"))]
    false
}

/// Whether this iOS has the edit menu: 16 and later.
pub(crate) fn has_edit_menu() -> bool {
    AnyClass::get(c"UIEditMenuInteraction").is_some()
}

/// What the menu and the chords may do from now on.
pub(crate) fn allow(allowed: Allowed) {
    if let Some(view) = view() {
        view.ivars().allowed.set(allowed);
    }
}

fn rect((x, y, width, height): (f32, f32, f32, f32)) -> CGRect {
    CGRect {
        origin: CGPoint::new(x.into(), y.into()),
        size: CGSize::new(width.into(), height.into()),
    }
}

/// Open the edit menu beside `anchor`, in points, with what is
/// [allowed](allow).
pub(crate) fn show_menu(anchor: (f32, f32, f32, f32)) {
    let (Some(view), Some(mtm)) = (view(), MainThreadMarker::new()) else {
        return;
    };
    let Some(menu) = view.menu() else {
        return;
    };
    let anchor = rect(anchor);
    view.ivars().anchor.set(anchor);
    let middle = CGPoint::new(anchor.origin.x + anchor.size.width / 2.0, anchor.origin.y);
    // SAFETY: no identifier, which the method allows.
    let configuration = unsafe {
        UIEditMenuConfiguration::configurationWithIdentifier_sourcePoint(None, middle, mtm)
    };
    menu.presentEditMenuWithConfiguration(&configuration);
    view.ivars().menu_up.set(true);
}

/// The open menu's text is at `anchor` now.
pub(crate) fn move_menu(anchor: (f32, f32, f32, f32)) {
    let Some(view) = view() else {
        return;
    };
    let anchor = rect(anchor);
    if view.ivars().anchor.replace(anchor) != anchor
        && let Some(menu) = view.menu()
    {
        menu.updateVisibleMenuPositionAnimated(false);
    }
}

pub(crate) fn hide_menu() {
    if menu_is_up()
        && let Some(view) = view()
    {
        view.ivars().menu_up.set(false);
        if let Some(menu) = view.menu() {
            menu.dismissMenu();
        }
    }
}

pub(crate) fn menu_is_up() -> bool {
    view().is_some_and(|view| view.ivars().menu_up.get())
}

/// Have handles at the ends of the selection, in points, or none.
pub(crate) fn show_handles(ends: Option<SelectionEnds>) {
    let window: Option<Retained<UIWindow>> = view().and_then(|view| view.window());
    match (ends, window) {
        (Some(ends), Some(window)) => {
            handles::place(&window, ends.start.map(rect), ends.end.map(rect));
        }
        _ => handles::remove(),
    }
}
