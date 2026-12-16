//! rinch's own components as a screen reader hears them: each one's role,
//! name and state in the window's tree (#2737). The Slider has no ARIA of its
//! own yet (#2185), so it is not here.

use accesskit::{Role, Toggled};
use accesskit_consumer::Tree;
use rinch_components::{
    Button, Checkbox, Select, SelectOption, Switch, Tab, Tabs, TabsList, TextInput,
};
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
    a11y.activate(app);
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
