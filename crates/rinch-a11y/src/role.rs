//! Roles (design 2.2): which DOM nodes are emitted, and what each one is.

use accesskit::Role;
use rinch_dom::Node;

use crate::derive::{Ctx, Deps};

/// Whether an ancestor of `node` takes the landmark from a `header` or
/// `footer` inside it, as Chrome decides it (measured in Chrome 159, #3715):
/// an ancestor whose role is `article`, `complementary`, `main` or
/// `navigation`, written or implicit, or one that is `section` (named or
/// not) with no role of its own. Its role is what counts, not its tag:
/// `<section role="none">` and `<nav role="button">` take nothing, and a
/// `region`, written or a named `<section role="region">`, takes nothing
/// either, though HTML-AAM lists it. Each ancestor read is recorded in
/// `deps.attrs` (a `role`, a name written on one later re-derives the
/// header), and the ids a region's `aria-labelledby` looked up in
/// `deps.ids`.
fn in_sectioning(ctx: &Ctx<'_>, node: &Node, deps: &mut Deps) -> bool {
    let mut cur = node.parent;
    while let Some(p) = cur {
        let Some(n) = ctx.tree.get(p) else {
            return false;
        };
        if n.is_element() {
            deps.attrs.push(p);
            let scopes = match explicit_role(ctx, n, deps) {
                Some(role) => matches!(
                    role,
                    Role::Article | Role::Complementary | Role::Main | Role::Navigation
                ),
                None => matches!(
                    n.tag(),
                    Some("article" | "aside" | "main" | "nav" | "section")
                ),
            };
            if scopes {
                return true;
            }
        }
        cur = n.parent;
    }
    false
}

/// The role `node`'s `role` attribute names: its first token AccessKit
/// knows, as ARIA says. `region` counts only on an element with a name
/// ([`region_is_named`]); without one Chrome passes over it to the next
/// token, or to the element's own role. A first `none` or `presentation`
/// gives way to the element's own role, not to the next token, when ARIA's
/// presentational-role conflict applies ([`presentation_conflicts`]).
fn explicit_role(ctx: &Ctx<'_>, node: &Node, deps: &mut Deps) -> Option<Role> {
    let mut presentational = false;
    let role = node
        .attributes()
        .get("role")?
        .split_ascii_whitespace()
        .find_map(|t| {
            let t = t.to_ascii_lowercase();
            match aria_role(&t, node)? {
                Role::Region if !region_is_named(ctx, node, deps) => None,
                role => {
                    presentational = matches!(t.as_str(), "none" | "presentation");
                    Some(role)
                }
            }
        })?;
    if presentational && presentation_conflicts(ctx, node) {
        return None;
    }
    Some(role)
}

/// The global ARIA attributes whose presence, with any value, makes Chrome
/// ignore `role="none"`/`"presentation"` (measured in Chrome 159, #3763).
/// ARIA 1.2's other globals (`aria-disabled`, `aria-errormessage`,
/// `aria-haspopup`, `aria-invalid`, `aria-hidden`, the deprecated
/// `aria-dropeffect` and `aria-grabbed`) do not, in Chrome.
const CONFLICTING_GLOBALS: [&str; 17] = [
    "aria-atomic",
    "aria-braillelabel",
    "aria-brailleroledescription",
    "aria-busy",
    "aria-controls",
    "aria-current",
    "aria-describedby",
    "aria-description",
    "aria-details",
    "aria-flowto",
    "aria-keyshortcuts",
    "aria-label",
    "aria-labelledby",
    "aria-live",
    "aria-owns",
    "aria-relevant",
    "aria-roledescription",
];

/// ARIA's presentational-role conflict resolution, as Chrome 159 applies
/// it (#3763): a `none`/`presentation` role is ignored on an element that is
/// focusable (rinch's `effective_tabindex`, a `tabindex` or a focusable tag;
/// not a disabled form control, which takes no focus), or that carries one
/// of [`CONFLICTING_GLOBALS`]. Whether a control is disabled reads its
/// `<fieldset>` ancestors, whose `ClickGate` changing re-derives it.
fn presentation_conflicts(ctx: &Ctx<'_>, node: &Node) -> bool {
    let attrs = node.attributes();
    CONFLICTING_GLOBALS.iter().any(|a| attrs.contains_key(a))
        || rinch_dom::effective_tabindex(node).is_some()
            && !crate::disabled::natively_disabled(ctx.tree, node)
}

/// Whether a `region` (a `<section>`, or `role="region"`) has the name that
/// makes it one, as Chrome reads it (measured in Chrome 159, #3715): an
/// `aria-label` with more than white space, a `title` attribute (even an
/// empty one), or an `aria-labelledby` naming an element that exists (even
/// an empty or hidden one). Each id looked up is recorded in `deps.ids`, so
/// a target that arrives or leaves re-derives the reader.
fn region_is_named(ctx: &Ctx<'_>, node: &Node, deps: &mut Deps) -> bool {
    let attrs = node.attributes();
    if attrs
        .get("aria-label")
        .is_some_and(|l| !l.trim().is_empty())
        || attrs.contains_key("title")
    {
        return true;
    }
    let Some(ids) = attrs.get("aria-labelledby") else {
        return false;
    };
    ids.split_ascii_whitespace().any(|id| {
        deps.ids.push(id.to_string());
        ctx.index.element_by_id(ctx.tree, id).is_some()
    })
}

/// Whether `node` gets an AccessKit node at all. Comments and the document's
/// metadata and scripts are never in a parent's child list. CSS-generated
/// boxes (`::before`, `::after`, list markers) are, as a browser exposes
/// generated content.
pub(crate) fn is_emitted(node: &Node) -> bool {
    if node.is_comment() {
        return false;
    }
    !matches!(
        node.tag(),
        Some(
            "head"
                | "script"
                | "style"
                | "template"
                | "title"
                | "meta"
                | "link"
                | "base"
                | "noscript"
        )
    )
}

/// The value of `node`'s `type` attribute, lowercased, for an `<input>`.
pub(crate) fn input_type(node: &Node) -> String {
    node.attributes()
        .get("type")
        .map(|t| t.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// The role of an element. A text node is a [`Role::Label`] and the document
/// a [`Role::Window`]; both are decided by the caller. The ancestors whose
/// attributes decided it (a `header`'s or `footer`'s) are pushed to
/// `deps.attrs`, and the ids a region's name looked up to `deps.ids`.
pub(crate) fn element_role(ctx: &Ctx<'_>, node: &Node, deps: &mut Deps) -> Role {
    if let Some(role) = explicit_role(ctx, node, deps) {
        return role;
    }
    let attrs = node.attributes();
    let has = |name: &str| attrs.contains_key(name);
    match node.tag().unwrap_or("") {
        "button" => Role::Button,
        "a" | "area" if has("href") => Role::Link,
        "input" => input_role(node),
        "textarea" => Role::MultilineTextInput,
        "select" => {
            let size = attrs
                .get("size")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(0);
            if has("multiple") || size > 1 {
                Role::ListBox
            } else {
                Role::ComboBox
            }
        }
        "option" => Role::ListBoxOption,
        "optgroup" | "fieldset" | "details" => Role::Group,
        "summary" => Role::DisclosureTriangle,
        "legend" => Role::Legend,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Role::Heading,
        "p" => Role::Paragraph,
        "ul" | "ol" | "menu" => Role::List,
        "li" => Role::ListItem,
        "dl" => Role::DescriptionList,
        "dt" => Role::Term,
        "dd" => Role::Definition,
        "img" => match attrs.get("alt") {
            // `alt=""` marks an image as decoration.
            Some("") => Role::GenericContainer,
            _ => Role::Image,
        },
        "svg" if has("aria-label") || has("aria-labelledby") => Role::Image,
        "svg" => Role::GenericContainer,
        "table" => Role::Table,
        "thead" | "tbody" | "tfoot" => Role::RowGroup,
        "tr" => Role::Row,
        "td" => Role::Cell,
        "th" => match attrs.get("scope").map(str::to_ascii_lowercase).as_deref() {
            Some("row" | "rowgroup") => Role::RowHeader,
            _ => Role::ColumnHeader,
        },
        "caption" => Role::Caption,
        "nav" => Role::Navigation,
        "main" => Role::Main,
        // A landmark only at the page's level (HTML-AAM): inside sectioning
        // content or `main`, a card's header is a plain container.
        "header" if !in_sectioning(ctx, node, deps) => Role::Banner,
        "footer" if !in_sectioning(ctx, node, deps) => Role::ContentInfo,
        "aside" => Role::Complementary,
        "section" if region_is_named(ctx, node, deps) => Role::Region,
        "article" => Role::Article,
        // A form is a landmark only when it has a name (HTML-AAM).
        "form" if has("aria-label") || has("aria-labelledby") || has("title") => Role::Form,
        "search" => Role::Search,
        "dialog" => Role::Dialog,
        "hr" => Role::Splitter,
        "progress" => Role::ProgressIndicator,
        "meter" => Role::Meter,
        "output" => Role::Status,
        "blockquote" => Role::Blockquote,
        "code" => Role::Code,
        "figure" => Role::Figure,
        "figcaption" => Role::FigureCaption,
        "strong" | "b" => Role::Strong,
        "em" | "i" => Role::Emphasis,
        "mark" => Role::Mark,
        "time" => Role::Time,
        "br" => Role::LineBreak,
        "canvas" => Role::Canvas,
        "video" => Role::Video,
        "audio" => Role::Audio,
        // rinch's own `::marker` box (`style_resolution/list_markers.rs`).
        "rinch-marker" if node.is_pseudo_element => Role::ListMarker,
        _ => Role::GenericContainer,
    }
}

fn input_role(node: &Node) -> Role {
    let switch = node
        .attributes()
        .get("role")
        .is_some_and(|r| r.split_ascii_whitespace().any(|t| t == "switch"));
    match input_type(node).as_str() {
        "button" | "submit" | "reset" | "image" => Role::Button,
        "checkbox" if switch => Role::Switch,
        "checkbox" => Role::CheckBox,
        "radio" => Role::RadioButton,
        "range" => Role::Slider,
        "number" => Role::SpinButton,
        "search" => Role::SearchInput,
        "email" => Role::EmailInput,
        "tel" => Role::PhoneNumberInput,
        "url" => Role::UrlInput,
        "password" => Role::PasswordInput,
        "date" => Role::DateInput,
        "datetime-local" => Role::DateTimeInput,
        "month" => Role::MonthInput,
        "week" => Role::WeekInput,
        "time" => Role::TimeInput,
        "color" => Role::ColorWell,
        "hidden" => Role::GenericContainer,
        _ => Role::TextInput,
    }
}

/// An ARIA role token, as AccessKit models it.
fn aria_role(token: &str, node: &Node) -> Option<Role> {
    Some(match token {
        "alert" => Role::Alert,
        "alertdialog" => Role::AlertDialog,
        "application" => Role::Application,
        "article" => Role::Article,
        "banner" => Role::Banner,
        "blockquote" => Role::Blockquote,
        "button" => Role::Button,
        "caption" => Role::Caption,
        "cell" => Role::Cell,
        "checkbox" => Role::CheckBox,
        "code" => Role::Code,
        "columnheader" => Role::ColumnHeader,
        "combobox" => Role::ComboBox,
        "complementary" => Role::Complementary,
        "contentinfo" => Role::ContentInfo,
        "definition" => Role::Definition,
        "dialog" => Role::Dialog,
        "directory" | "list" => Role::List,
        "document" => Role::Document,
        "emphasis" => Role::Emphasis,
        "feed" => Role::Feed,
        "figure" => Role::Figure,
        "form" => Role::Form,
        "generic" | "none" | "presentation" => Role::GenericContainer,
        "grid" => Role::Grid,
        "gridcell" => Role::GridCell,
        "group" => Role::Group,
        "heading" => Role::Heading,
        "img" | "image" => Role::Image,
        "link" => Role::Link,
        "listbox" => Role::ListBox,
        "listitem" => Role::ListItem,
        "log" => Role::Log,
        "main" => Role::Main,
        "mark" => Role::Mark,
        "marquee" => Role::Marquee,
        "math" => Role::Math,
        "menu" => Role::Menu,
        "menubar" => Role::MenuBar,
        "menuitem" => Role::MenuItem,
        "menuitemcheckbox" => Role::MenuItemCheckBox,
        "menuitemradio" => Role::MenuItemRadio,
        "meter" => Role::Meter,
        "output" => Role::Status,
        "navigation" => Role::Navigation,
        "note" => Role::Note,
        "option" => Role::ListBoxOption,
        "paragraph" => Role::Paragraph,
        "progressbar" => Role::ProgressIndicator,
        "radio" => Role::RadioButton,
        "radiogroup" => Role::RadioGroup,
        "region" => Role::Region,
        "row" => Role::Row,
        "rowgroup" => Role::RowGroup,
        "rowheader" => Role::RowHeader,
        "scrollbar" => Role::ScrollBar,
        "search" => Role::Search,
        "searchbox" => Role::SearchInput,
        "separator" => Role::Splitter,
        "slider" => Role::Slider,
        "spinbutton" => Role::SpinButton,
        "status" => Role::Status,
        "strong" => Role::Strong,
        "switch" => Role::Switch,
        "tab" => Role::Tab,
        "table" => Role::Table,
        "tablist" => Role::TabList,
        "tabpanel" => Role::TabPanel,
        "term" => Role::Term,
        "textbox" => {
            let multi = node.attributes().get("aria-multiline") == Some("true");
            if multi {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            }
        }
        "time" => Role::Time,
        "timer" => Role::Timer,
        "toolbar" => Role::Toolbar,
        "tooltip" => Role::Tooltip,
        "tree" => Role::Tree,
        "treegrid" => Role::TreeGrid,
        "treeitem" => Role::TreeItem,
        _ => return None,
    })
}

/// The roles whose name, with no label of their own, is the text inside them
/// (ARIA's "name from contents").
pub(crate) fn name_from_contents(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Link
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Tab
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::MenuListOption
            | Role::TreeItem
            | Role::Heading
            | Role::Cell
            | Role::GridCell
            | Role::ColumnHeader
            | Role::RowHeader
            | Role::Row
            | Role::Tooltip
            | Role::Caption
            | Role::Legend
            | Role::DisclosureTriangle
            | Role::FigureCaption
    )
}

/// The form controls a `<label>` can name (HTML's labelable elements).
pub(crate) fn is_labelable(node: &Node) -> bool {
    match node.tag() {
        Some("button" | "meter" | "output" | "progress" | "select" | "textarea") => true,
        Some("input") => input_type(node) != "hidden",
        _ => false,
    }
}

/// The text-entry roles, whose value is the field's text.
pub(crate) fn is_text_field(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::EmailInput
            | Role::PhoneNumberInput
            | Role::UrlInput
            | Role::PasswordInput
            | Role::NumberInput
            | Role::DateInput
            | Role::DateTimeInput
            | Role::MonthInput
            | Role::WeekInput
            | Role::TimeInput
    )
}
