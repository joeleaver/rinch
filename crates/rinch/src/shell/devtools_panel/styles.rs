//! The Styles panel, and the computed-style properties it lists.

use rinch_core::dom::{NodeHandle, RenderScope};

use super::{make_el, make_text};
use crate::shell::devtools_store::{DevToolsStore, MainDocRef, StyleCategory, StyleProperty};

fn fmt_lp(v: &rinch_dom::computed_style::LengthPercentageValue) -> String {
    use rinch_dom::computed_style::LengthPercentageValue;
    match v {
        LengthPercentageValue::Zero => "0".into(),
        LengthPercentageValue::Length(px) => format!("{:.1}px", px),
        LengthPercentageValue::Percent(pct) => format!("{:.1}%", pct),
        LengthPercentageValue::Calc { px, pct } => format!("calc({:.1}% + {:.1}px)", pct, px),
    }
}

fn fmt_lpa(v: &rinch_dom::computed_style::LengthPercentageAutoValue) -> String {
    use rinch_dom::computed_style::LengthPercentageAutoValue;
    match v {
        LengthPercentageAutoValue::Auto => "auto".into(),
        LengthPercentageAutoValue::Length(px) => format!("{:.1}px", px),
        LengthPercentageAutoValue::Percent(pct) => format!("{:.1}%", pct),
        LengthPercentageAutoValue::Calc { px, pct } => format!("calc({:.1}% + {:.1}px)", pct, px),
    }
}

fn is_lp_zero(v: &rinch_dom::computed_style::LengthPercentageValue) -> bool {
    matches!(v, rinch_dom::computed_style::LengthPercentageValue::Zero)
}

fn is_lpa_auto(v: &rinch_dom::computed_style::LengthPercentageAutoValue) -> bool {
    matches!(
        v,
        rinch_dom::computed_style::LengthPercentageAutoValue::Auto
    )
}

fn extract_style_properties_from_doc(
    doc: &rinch_dom::RinchDocument,
    node_id: u64,
) -> Vec<StyleProperty> {
    let Some(node) = doc.tree.get(node_id) else {
        return vec![];
    };
    let cs = &node.computed_style;
    let mut props = Vec::new();

    // Layout
    props.push(StyleProperty {
        name: "display".into(),
        value: format!("{:?}", cs.display),
        category: StyleCategory::Layout,
    });
    props.push(StyleProperty {
        name: "position".into(),
        value: format!("{:?}", cs.position),
        category: StyleCategory::Layout,
    });
    props.push(StyleProperty {
        name: "computed size".into(),
        value: format!("{:.0} x {:.0}", node.layout.width, node.layout.height),
        category: StyleCategory::Layout,
    });

    // Box model
    if !is_lpa_auto(&cs.margin_top)
        || !is_lpa_auto(&cs.margin_right)
        || !is_lpa_auto(&cs.margin_bottom)
        || !is_lpa_auto(&cs.margin_left)
    {
        props.push(StyleProperty {
            name: "margin".into(),
            value: format!(
                "{} {} {} {}",
                fmt_lpa(&cs.margin_top),
                fmt_lpa(&cs.margin_right),
                fmt_lpa(&cs.margin_bottom),
                fmt_lpa(&cs.margin_left)
            ),
            category: StyleCategory::BoxModel,
        });
    }
    if !is_lp_zero(&cs.padding_top)
        || !is_lp_zero(&cs.padding_right)
        || !is_lp_zero(&cs.padding_bottom)
        || !is_lp_zero(&cs.padding_left)
    {
        props.push(StyleProperty {
            name: "padding".into(),
            value: format!(
                "{} {} {} {}",
                fmt_lp(&cs.padding_top),
                fmt_lp(&cs.padding_right),
                fmt_lp(&cs.padding_bottom),
                fmt_lp(&cs.padding_left)
            ),
            category: StyleCategory::BoxModel,
        });
    }
    if !is_lp_zero(&cs.border_top_width)
        || !is_lp_zero(&cs.border_right_width)
        || !is_lp_zero(&cs.border_bottom_width)
        || !is_lp_zero(&cs.border_left_width)
    {
        props.push(StyleProperty {
            name: "border-width".into(),
            value: format!(
                "{} {} {} {}",
                fmt_lp(&cs.border_top_width),
                fmt_lp(&cs.border_right_width),
                fmt_lp(&cs.border_bottom_width),
                fmt_lp(&cs.border_left_width)
            ),
            category: StyleCategory::BoxModel,
        });
    }

    // Typography
    if cs.font_size != 0.0 {
        props.push(StyleProperty {
            name: "font-size".into(),
            value: format!("{:.1}px", cs.font_size),
            category: StyleCategory::Typography,
        });
    }
    if cs.font_weight != 0.0 {
        props.push(StyleProperty {
            name: "font-weight".into(),
            value: format!("{:.0}", cs.font_weight),
            category: StyleCategory::Typography,
        });
    }
    props.push(StyleProperty {
        name: "line-height".into(),
        value: format!("{:?}", cs.line_height),
        category: StyleCategory::Typography,
    });

    // Colors
    if let Some(c) = &cs.color {
        props.push(StyleProperty {
            name: "color".into(),
            value: format!("{:?}", c),
            category: StyleCategory::Colors,
        });
    }
    match &cs.background {
        rinch_dom::computed_style::BackgroundValue::None => {}
        bg => {
            props.push(StyleProperty {
                name: "background".into(),
                value: format!("{:?}", bg),
                category: StyleCategory::Colors,
            });
        }
    }

    // Flex
    if cs.flex_grow != 0.0 {
        props.push(StyleProperty {
            name: "flex-grow".into(),
            value: format!("{}", cs.flex_grow),
            category: StyleCategory::Flex,
        });
    }
    if cs.flex_shrink != 1.0 {
        props.push(StyleProperty {
            name: "flex-shrink".into(),
            value: format!("{}", cs.flex_shrink),
            category: StyleCategory::Flex,
        });
    }
    if !is_lp_zero(&cs.gap_row) || !is_lp_zero(&cs.gap_column) {
        props.push(StyleProperty {
            name: "gap".into(),
            value: format!("{} {}", fmt_lp(&cs.gap_row), fmt_lp(&cs.gap_column)),
            category: StyleCategory::Flex,
        });
    }

    // Visual
    if cs.opacity < 1.0 {
        props.push(StyleProperty {
            name: "opacity".into(),
            value: format!("{:.2}", cs.opacity),
            category: StyleCategory::Visual,
        });
    }
    if !is_lp_zero(&cs.border_radius_top_left)
        || !is_lp_zero(&cs.border_radius_top_right)
        || !is_lp_zero(&cs.border_radius_bottom_left)
        || !is_lp_zero(&cs.border_radius_bottom_right)
    {
        props.push(StyleProperty {
            name: "border-radius".into(),
            value: format!(
                "{} {} {} {}",
                fmt_lp(&cs.border_radius_top_left),
                fmt_lp(&cs.border_radius_top_right),
                fmt_lp(&cs.border_radius_bottom_right),
                fmt_lp(&cs.border_radius_bottom_left)
            ),
            category: StyleCategory::Visual,
        });
    }

    props
}

pub(super) fn render_styles_panel(scope: &mut RenderScope, store: DevToolsStore) -> NodeHandle {
    let selected_node_id = store.selected_node_id;
    let doc_version = store.doc_version;
    let main_doc = rinch_core::use_context::<MainDocRef>();

    let container = scope.create_element("div");
    let doc_weak = scope.doc_weak();

    scope.create_effect({
        let container = container.clone();
        let doc = doc_weak.clone();
        let main_doc = main_doc.clone();
        move || {
            let _version = doc_version.get(); // subscribe to doc changes
            // Discard, not remove (issue #719): the panel is rebuilt below.
            for child in container.children() {
                child.discard();
            }

            let node_id = selected_node_id.get();

            if node_id.is_none() {
                let empty = make_el(&doc, "div");
                empty.set_attribute("class", "styles-empty");
                let t = make_text(&doc, "Select an element to view styles");
                empty.append_child(&t);
                container.append_child(&empty);
                return;
            }

            let nid = node_id.unwrap();

            // Extract styles directly from main document
            let styles = {
                let d = main_doc.0.borrow();
                extract_style_properties_from_doc(&d, nid)
            };

            let header = make_el(&doc, "div");
            header.set_attribute(
                "style",
                "padding: 4px 0; margin-bottom: 8px; color: #dcdcaa; font-weight: bold;",
            );
            let t = make_text(&doc, &format!("Node #{}", nid));
            header.append_child(&t);
            container.append_child(&header);

            let mut current_category = None;
            let mut cat_section: Option<NodeHandle> = None;

            for prop in &styles {
                if current_category != Some(prop.category) {
                    current_category = Some(prop.category);

                    let section = make_el(&doc, "div");
                    section.set_attribute("class", "styles-category");

                    let cat_header = make_el(&doc, "div");
                    cat_header.set_attribute("class", "styles-category-header");
                    let t = make_text(&doc, &prop.category.to_string());
                    cat_header.append_child(&t);
                    section.append_child(&cat_header);

                    container.append_child(&section);
                    cat_section = Some(section);
                }

                if let Some(ref parent_section) = cat_section {
                    let prop_row = make_el(&doc, "div");
                    prop_row.set_attribute("class", "styles-prop");

                    let name_span = make_el(&doc, "span");
                    name_span.set_attribute("class", "styles-prop-name");
                    let t = make_text(&doc, &format!("{}:", prop.name));
                    name_span.append_child(&t);
                    prop_row.append_child(&name_span);

                    let val_span = make_el(&doc, "span");
                    val_span.set_attribute("class", "styles-prop-value");
                    let t = make_text(&doc, &format!(" {}", prop.value));
                    val_span.append_child(&t);
                    prop_row.append_child(&val_span);

                    parent_section.append_child(&prop_row);
                }
            }
        }
    });

    container
}
