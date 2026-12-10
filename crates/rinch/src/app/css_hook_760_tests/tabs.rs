//! Sections 3 and 4: `Tabs`' active state and indicator through the sheet.

use super::*;

// ── 3 & 4. Tabs ──────────────────────────────────────────────────────────

struct MountedTabs {
    app: RinchApp,
    tabs: Vec<u64>,
    panels: Vec<u64>,
    labels: Vec<u64>,
    indicators: Vec<u64>,
}

fn tabs_app(variant: &str) -> MountedTabs {
    let variant = variant.to_string();
    let app = mount(move |scope| {
        let label_a = scope.create_text("A");
        let tab_a = Tab {
            value: "a".to_string(),
            ..Default::default()
        }
        .render(scope, &[label_a]);
        let label_b = scope.create_text("B");
        let tab_b = Tab {
            value: "b".to_string(),
            ..Default::default()
        }
        .render(scope, &[label_b]);
        let list = TabsList::default().render(scope, &[tab_a, tab_b]);
        let panel_a = TabsPanel {
            value: "a".to_string(),
        }
        .render(scope, &[]);
        let panel_b = TabsPanel {
            value: "b".to_string(),
        }
        .render(scope, &[]);
        Tabs {
            value: "a".to_string(),
            variant: variant.clone(),
            ..Default::default()
        }
        .render(scope, &[list, panel_a, panel_b])
    });
    let tabs = nodes_with_class(&app, "rinch-tabs__tab");
    let panels = nodes_with_class(&app, "rinch-tabs__panel");
    let labels = nodes_with_class(&app, "rinch-tabs__tab-label");
    let indicators = nodes_with_class(&app, "rinch-tabs__tab-indicator");
    assert_eq!(tabs.len(), 2, "two tabs");
    assert_eq!(panels.len(), 2, "two panels");
    assert_eq!(labels.len(), 2, "two labels");
    MountedTabs {
        app,
        tabs,
        panels,
        labels,
        indicators,
    }
}

/// Both hooks, in both states, on both tabs — and they move together on a
/// switch.
#[test]
fn a_tab_switch_moves_both_data_active_and_the_active_class() {
    let m = tabs_app("default");
    let mut app = m.app;

    assert_eq!(
        attr(&app, m.tabs[0], "data-active").as_deref(),
        Some("true")
    );
    assert_eq!(
        attr(&app, m.tabs[1], "data-active").as_deref(),
        Some("false"),
        "the inactive tab says so explicitly — `data-active` is a valued \
         attribute, not a boolean one, and `[data-active=\"true\"]` is what the \
         sheet matches"
    );
    assert!(has_class(&app, m.tabs[0], "rinch-tabs__tab--active"));
    assert!(!has_class(&app, m.tabs[1], "rinch-tabs__tab--active"));

    fire(&app, m.tabs[1], "data-rid");
    settle(&mut app, 1.0);

    assert_eq!(
        attr(&app, m.tabs[0], "data-active").as_deref(),
        Some("false")
    );
    assert_eq!(
        attr(&app, m.tabs[1], "data-active").as_deref(),
        Some("true")
    );
    assert!(!has_class(&app, m.tabs[0], "rinch-tabs__tab--active"));
    assert!(has_class(&app, m.tabs[1], "rinch-tabs__tab--active"));
}

/// The colour the `[data-active="true"]` rule declares really reaches the label
/// text, which is what the deleted inline `set_style` on the label span used to
/// do by hand.
///
/// The label is a child of the button the rule matches, so this is also the
/// check that inherited `color` propagates across a restyle driven by an
/// *attribute* — the reason the old code gave for writing the span directly.
#[test]
fn the_active_tabs_colour_comes_from_the_cascade_and_reaches_the_label() {
    let m = tabs_app("default");
    let mut app = m.app;

    assert_eq!(color_of(&app, m.tabs[0]), Some(ACTIVE));
    assert_eq!(
        color_of(&app, m.labels[0]),
        Some(ACTIVE),
        "the label inherits it — the rule is on the button"
    );
    assert_ne!(
        color_of(&app, m.labels[1]),
        Some(ACTIVE),
        "the inactive label is the dimmed colour, not the active one"
    );

    fire(&app, m.tabs[1], "data-rid");
    settle(&mut app, 1.0);
    // The button's `transition: color` is now running, and while it runs the
    // interpolated value is written back over the cascade's — so a colour read
    // here would be a frame of the animation. Let it land first; what this
    // fixture claims is where the cascade *puts* the colour, not how it gets
    // there. (`the_tab_indicator_transition_runs_on_a_switch` is the fixture
    // that claims the animation.)
    finish_transitions(&mut app);

    assert_eq!(color_of(&app, m.labels[1]), Some(ACTIVE));
    assert_ne!(color_of(&app, m.labels[0]), Some(ACTIVE));
    assert_eq!(
        attr(&app, m.labels[0], "style"),
        None,
        "and no inline `color` was written on the label at any point"
    );
}

/// **The one user-visible half of #760.** The `default` variant's underline
/// carries `transition: background-color 150ms ease`, and until the hook was
/// wired it could not fire: the declaration lived on a `::after` rule keyed off
/// `data-active`, and rinch creates no pseudo-element for `content: ''`, so the
/// box that was actually visible was a `<div>` with inline styles and no
/// transition at all.
///
/// Asserted on **both** indicators — the one arriving at the colour and the one
/// leaving it — because a fix that only styled the newly-active tab would pass
/// a one-sided check.
#[test]
fn the_tab_indicator_transition_runs_on_a_switch() {
    let m = tabs_app("default");
    let mut app = m.app;
    assert_eq!(
        m.indicators.len(),
        2,
        "the `default` variant appends one underline per tab"
    );

    for ind in &m.indicators {
        assert!(
            declares_a_transition(&app, *ind),
            "the underline declares its own transition, from the sheet"
        );
    }
    assert_eq!(
        background_of(&app, m.indicators[0]),
        Some(ACTIVE),
        "the active tab's underline is painted before any switch — so the \
         fixture is not measuring a from-nothing reveal"
    );
    assert_eq!(
        running(&app, m.indicators[0]),
        0,
        "and nothing is animating yet"
    );

    fire(&app, m.tabs[1], "data-rid");
    settle(&mut app, 1.0);

    assert_eq!(
        running(&app, m.indicators[1]),
        1,
        "the arriving underline animates its `background-color`"
    );
    assert_eq!(
        running(&app, m.indicators[0]),
        1,
        "and so does the leaving one"
    );
    // What this does NOT show: that the label *text* fades. The text lives in
    // the label span, and on desktop a transition on an inherited property
    // reaches no descendant — `tick_transitions` writes only the button's own
    // `computed_style`, so the span resolves the end colour at once and the text
    // snaps (review of #774). In a browser the span inherits the animated value
    // and fades. The assertion is about the button's `ActiveTransition` only.
    assert!(
        running(&app, m.tabs[1]) > 0,
        "the tab button's own `transition: color` is started — it never could \
         be before, because the active colour was written inline on the label \
         span. (On desktop the label text still snaps: an inherited transition \
         does not reach descendants there. On web it fades.)"
    );
}

/// The panels: `hidden` by presence, and `.rinch-tabs__panel[hidden]` is what
/// hides them.
///
/// The old mechanism showed a panel by writing `set_style("display", "")`,
/// which serialises the literal declaration `display: ` for the parser to
/// discard. The `style` assertions below are what fails if that comes back.
#[test]
fn only_the_inactive_panel_carries_hidden_and_the_rule_hides_it() {
    let m = tabs_app("default");
    let mut app = m.app;

    assert_eq!(attr(&app, m.panels[0], "hidden"), None, "the active panel");
    assert_eq!(
        attr(&app, m.panels[1], "hidden").as_deref(),
        Some(""),
        "the inactive one carries the bare presence form, as HTML asks"
    );
    assert_ne!(display_of(&app, m.panels[0]), DisplayValue::None);
    assert_eq!(
        display_of(&app, m.panels[1]),
        DisplayValue::None,
        "`.rinch-tabs__panel[hidden]` is live"
    );
    for p in &m.panels {
        assert_eq!(
            attr(&app, *p, "style"),
            None,
            "no inline `display` is written on a panel any more — the old show \
             path wrote the invalid declaration `display: `"
        );
    }

    fire(&app, m.tabs[1], "data-rid");
    settle(&mut app, 1.0);

    assert_eq!(attr(&app, m.panels[0], "hidden").as_deref(), Some(""));
    assert_eq!(attr(&app, m.panels[1], "hidden"), None);
    assert_eq!(display_of(&app, m.panels[0]), DisplayValue::None);
    assert_ne!(display_of(&app, m.panels[1]), DisplayValue::None);
}

/// The two variants whose active styling is not just a colour: `pills` fills the
/// button, `outline` borders it. Both were inline `set_style` calls and both are
/// now the sheet's `[data-active="true"]` rules.
///
/// The `no_inline_style` checks are the discriminating half, for the reason
/// [`a_statically_opened_tooltip_is_shown_by_the_same_rule`] spells out: the old
/// inline writes computed to the **same** colours, so a fixture reading only the
/// computed value sits on a fixed point where both mechanisms agree.
#[test]
fn the_pills_and_outline_variants_are_styled_by_the_same_hook() {
    let m = tabs_app("pills");
    let mut app = m.app;
    assert!(
        m.indicators.is_empty(),
        "`pills` draws no underline, so none is appended"
    );
    assert_eq!(
        background_of(&app, m.tabs[0]),
        Some(ACTIVE),
        "`.rinch-tabs--pills > .rinch-tabs__list > .rinch-tabs__tab[data-active=\"true\"]` fills the pill"
    );
    no_inline_style(&app, &m.tabs);
    assert_ne!(background_of(&app, m.tabs[1]), Some(ACTIVE));
    // The pill's label is white, and that is the `pills` rule's `color: white`
    // and nothing else: the generic active rule alone would make it the tab
    // colour, which is what it reads with that declaration deleted. The inline
    // code this replaced set the white by hand on the label span.
    assert_eq!(
        color_of(&app, m.labels[0]),
        Some(WHITE),
        "`.rinch-tabs--pills … [data-active=\"true\"]` makes the active pill's text white"
    );
    assert_ne!(color_of(&app, m.labels[1]), Some(WHITE));
    fire(&app, m.tabs[1], "data-rid");
    settle(&mut app, 1.0);
    // `.rinch-tabs__tab` declares `transition: background-color`, so read the
    // settled value rather than a frame of it.
    finish_transitions(&mut app);
    assert_eq!(background_of(&app, m.tabs[1]), Some(ACTIVE));
    assert_ne!(background_of(&app, m.tabs[0]), Some(ACTIVE));
    assert_eq!(color_of(&app, m.labels[1]), Some(WHITE));
    assert_ne!(color_of(&app, m.labels[0]), Some(WHITE));
    no_inline_style(&app, &m.tabs);

    let m = tabs_app("outline");
    let mut app = m.app;
    let body = peniko::Color::from_rgb8(250, 250, 250);
    let border = peniko::Color::from_rgb8(200, 200, 200);
    assert_eq!(background_of(&app, m.tabs[0]), Some(body));
    assert_eq!(
        {
            let doc = app.doc.as_ref().unwrap();
            let d = doc.borrow();
            d.tree
                .get(m.tabs[0])
                .unwrap()
                .computed_style
                .border_top_color
        },
        Some(border),
        "`.rinch-tabs--outline > .rinch-tabs__list > .rinch-tabs__tab[data-active=\"true\"]` borders it"
    );
    no_inline_style(&app, &m.tabs);
    fire(&app, m.tabs[1], "data-rid");
    settle(&mut app, 1.0);
    finish_transitions(&mut app);
    assert_eq!(background_of(&app, m.tabs[1]), Some(body));
    assert_ne!(background_of(&app, m.tabs[0]), Some(body));
    no_inline_style(&app, &m.tabs);
}

/// No tab button carries an inline `style` at all. The active styling used to be
/// four `set_style` calls on the button (and one more on its label span); the
/// cascade owns all of it now.
fn no_inline_style(app: &RinchApp, nodes: &[u64]) {
    for n in nodes {
        assert_eq!(
            attr(app, *n, "style"),
            None,
            "node {n} carries an inline `style` — the active styling is the \
             sheet's, not `set_style`'s"
        );
    }
}
