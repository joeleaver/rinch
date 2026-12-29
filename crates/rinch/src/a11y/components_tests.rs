//! rinch's own components as a screen reader hears them: each one's role,
//! name, state and actions in the window's tree (#2737).

use accesskit::{Action, Role, Toggled};
use accesskit_consumer::Tree;
use rinch_components::{
    Button, Checkbox, Select, SelectOption, Slider, Stepper, StepperStep, Switch, Tab, Tabs,
    TabsList, TextInput,
};
use rinch_core::Callback;
use rinch_core::Component;
use rinch_core::dom::{NodeHandle, RenderScope};

use super::WindowA11y;
use crate::app::RinchApp;

/// The page, with the theme's and the components' style sheets.
fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(build);
    app.mount_component(800.0, 600.0);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(800.0, 600.0);
    app
}

/// The window's whole tree, as an adapter receives it.
fn tree(app: &RinchApp) -> Tree {
    let mut a11y = WindowA11y::new(1);
    a11y.adapter.attach();
    a11y.activate(app, None);
    a11y.sync(app, "Window", 1.0);
    Tree::new(a11y.adapter.sent.remove(0), true)
}

/// Every node a screen reader sees with `role`, in tree order, as
/// `(label, node)` pairs.
fn with_role(tree: &Tree, role: Role) -> Vec<accesskit_consumer::Node<'_>> {
    fn walk<'a>(
        node: accesskit_consumer::Node<'a>,
        role: Role,
        out: &mut Vec<accesskit_consumer::Node<'a>>,
    ) {
        if node.is_hidden() {
            return;
        }
        if node.role() == role {
            out.push(node);
        }
        for c in node.children() {
            walk(c, role, out);
        }
    }
    let mut out = Vec::new();
    walk(tree.state().root(), role, &mut out);
    out
}

fn one(tree: &Tree, role: Role) -> accesskit_consumer::Node<'_> {
    let nodes = with_role(tree, role);
    assert_eq!(nodes.len(), 1, "one {role:?}");
    nodes.into_iter().next().unwrap()
}

#[test]
fn buttons_fields_checkboxes_and_switches() {
    let app = mount(|scope| {
        let root = scope.create_element("div");
        let text = scope.create_text("Save");
        root.append_child(&Button::default().render(scope, &[text]));
        root.append_child(
            &TextInput {
                label: "Email".into(),
                placeholder: "you@example.com".into(),
                required: true,
                ..Default::default()
            }
            .render(scope, &[]),
        );
        root.append_child(
            &Checkbox {
                label: "Remember me".into(),
                checked: true,
                ..Default::default()
            }
            .render(scope, &[]),
        );
        root.append_child(
            &Switch {
                label: "Wi-Fi".into(),
                disabled: true,
                ..Default::default()
            }
            .render(scope, &[]),
        );
        root
    });
    let tree = tree(&app);

    assert_eq!(one(&tree, Role::Button).label().as_deref(), Some("Save"));

    let field = one(&tree, Role::TextInput);
    assert_eq!(field.label().as_deref(), Some("Email"));
    assert_eq!(field.placeholder(), Some("you@example.com"));
    assert!(field.is_required());

    let checkbox = one(&tree, Role::CheckBox);
    assert_eq!(checkbox.label().as_deref(), Some("Remember me"));
    assert_eq!(checkbox.toggled(), Some(Toggled::True));

    let switch = one(&tree, Role::Switch);
    assert_eq!(switch.label().as_deref(), Some("Wi-Fi"));
    assert_eq!(switch.toggled(), Some(Toggled::False));
    assert!(switch.is_disabled());
}

#[test]
fn a_select_and_tabs() {
    let app = mount(|scope| {
        let root = scope.create_element("div");
        root.append_child(
            &Select {
                label: "Fruit".into(),
                value: "pear".into(),
                data: vec![
                    SelectOption::new("apple", "Apple"),
                    SelectOption::new("pear", "Pear"),
                ],
                ..Default::default()
            }
            .render(scope, &[]),
        );
        let tabs: Vec<NodeHandle> = ["one", "two"]
            .into_iter()
            .map(|v| {
                let label = scope.create_text(v);
                Tab {
                    value: v.into(),
                    ..Default::default()
                }
                .render(scope, &[label])
            })
            .collect();
        let list = TabsList::default().render(scope, &tabs);
        root.append_child(
            &Tabs {
                default_value: "two".into(),
                ..Default::default()
            }
            .render(scope, &[list]),
        );
        root
    });
    let tree = tree(&app);

    let select = one(&tree, Role::ComboBox);
    assert_eq!(select.label().as_deref(), Some("Fruit"));
    assert_eq!(select.value().as_deref(), Some("Pear"));
    assert_eq!(select.data().is_expanded(), Some(false));

    one(&tree, Role::TabList);
    let tabs = with_role(&tree, Role::Tab);
    let states: Vec<_> = tabs.iter().map(|t| (t.label(), t.is_selected())).collect();
    assert_eq!(
        states,
        [
            (Some("one".to_string()), Some(false)),
            (Some("two".to_string()), Some(true)),
        ]
    );
}

/// Every node offering `action`, anywhere a screen reader can reach.
fn offering(tree: &Tree, action: Action) -> usize {
    fn walk(node: accesskit_consumer::Node<'_>, action: Action) -> usize {
        if node.is_hidden() {
            return 0;
        }
        let own = usize::from(node.data().supports_action(action));
        own + node.children().map(|c| walk(c, action)).sum::<usize>()
    }
    walk(tree.state().root(), action)
}

#[test]
fn a_slider_is_a_slider_with_its_value_range_and_steps() {
    // #2185's Slider, as Chrome exposes the WAI-ARIA slider pattern.
    let app = mount(|scope| {
        Slider {
            min: Some(0.0),
            max: Some(50.0),
            value: Some(20.0),
            step: Some(5.0),
            thumb_label: "Volume".into(),
            ..Default::default()
        }
        .render(scope, &[])
    });
    let tree = tree(&app);
    let slider = one(&tree, Role::Slider);
    assert_eq!(slider.label().as_deref(), Some("Volume"));
    assert_eq!(slider.numeric_value(), Some(20.0));
    assert_eq!(slider.min_numeric_value(), Some(0.0));
    assert_eq!(slider.max_numeric_value(), Some(50.0));
    for action in [Action::Focus, Action::Increment, Action::Decrement] {
        assert!(slider.data().supports_action(action), "{action:?}");
    }
}

/// `Select`'s trigger is a `<div>`, on which HTML `disabled` does nothing
/// (#3874), so it is disabled to a screen reader through `aria-disabled`.
#[test]
fn a_disabled_select_is_disabled_and_offers_nothing() {
    let app = mount(|scope| {
        Select {
            label: "Fruit".into(),
            data: vec![SelectOption::new("pear", "Pear")],
            disabled: true,
            ..Default::default()
        }
        .render(scope, &[])
    });
    let tree = tree(&app);
    let combo = one(&tree, Role::ComboBox);
    assert!(combo.is_disabled());
    assert!(!combo.data().supports_action(Action::Focus));
    assert_eq!(offering(&tree, Action::Click), 0);
}

/// A disabled step says so, and the content it holds does not: a button there
/// works (`content_for_active_only: false` shows it), so a screen reader is
/// told it does.
#[test]
fn a_disabled_steps_content_is_not_disabled() {
    let app = mount(|scope| {
        let text = scope.create_text("Upgrade");
        let button = Button {
            onclick: Some(Callback::new(|| {})),
            ..Default::default()
        }
        .render(scope, &[text]);
        let step = StepperStep {
            label: "Payment".into(),
            description: "Not in this plan".into(),
            disabled: true,
            ..Default::default()
        }
        .render(scope, &[button]);
        Stepper {
            content_for_active_only: false,
            ..Default::default()
        }
        .render(scope, &[step])
    });
    let tree = tree(&app);
    let button = one(&tree, Role::Button);
    assert_eq!(button.label().as_deref(), Some("Upgrade"));
    assert!(!button.is_disabled());
    for action in [Action::Click, Action::Focus] {
        assert!(button.data().supports_action(action), "{action:?}");
    }

    fn disabled(node: accesskit_consumer::Node<'_>, out: &mut String) {
        if node.data().is_disabled() {
            for child in node.children() {
                out.push_str(&child.value().or(child.label()).unwrap_or_default());
                out.push('|');
            }
        }
        for child in node.children() {
            disabled(child, out);
        }
    }
    let mut said = String::new();
    disabled(tree.state().root(), &mut said);
    assert_eq!(said, "1|Payment|Not in this plan|");
}

#[test]
fn a_disabled_checkbox_offers_no_click() {
    let app = mount(|scope| {
        Checkbox {
            label: "Accept".into(),
            disabled: true,
            onchange: Some(Callback::new(|| panic!("toggled while disabled"))),
            ..Default::default()
        }
        .render(scope, &[])
    });
    let tree = tree(&app);
    assert!(one(&tree, Role::CheckBox).is_disabled());
    assert_eq!(offering(&tree, Action::Click), 0);
}
