//! `background`: the `BackgroundValue` enum and its gradients as CSS.

use serde_json::Value;

/// Emit `background` from the `BackgroundValue` enum.
///
/// Serialized shapes: `"None"`, `{"Color": "#rrggbb"}`,
/// `{"LinearGradient": {angle_degrees, stops, repeating}}`,
/// `{"RadialGradient": {stops, shape, position_x, position_y, repeating}}`,
/// `{"ConicGradient": {from_degrees, stops, position_x, position_y, repeating}}`,
/// `{"Image": {url}}`.
pub(super) fn emit_background(css: &mut String, obj: &serde_json::Map<String, Value>) {
    let Some(v) = obj.get("background") else {
        return;
    };
    // "None" — nothing to paint.
    if v.as_str().is_some() {
        return;
    }
    let Some(o) = v.as_object() else { return };

    if let Some(color) = o.get("Color").and_then(|c| c.as_str()) {
        css.push_str(&format!("background-color: {}; ", color));
        return;
    }
    let repeating = |g: &serde_json::Map<String, Value>| {
        if g.get("repeating").and_then(|r| r.as_bool()) == Some(true) {
            "repeating-"
        } else {
            ""
        }
    };
    if let Some(g) = o.get("LinearGradient").and_then(|g| g.as_object()) {
        let angle = g
            .get("angle_degrees")
            .and_then(|a| a.as_f64())
            .unwrap_or(180.0);
        if let Some(stops) = gradient_stops(g.get("stops")) {
            css.push_str(&format!(
                "background-image: {}linear-gradient({}deg, {}); ",
                repeating(g),
                angle,
                stops
            ));
        }
        return;
    }
    if let Some(g) = o.get("RadialGradient").and_then(|g| g.as_object()) {
        if let Some(stops) = gradient_stops(g.get("stops")) {
            let shape = g.get("shape").and_then(radial_shape).unwrap_or_default();
            let at = match (
                g.get("position_x").and_then(length_percentage_css),
                g.get("position_y").and_then(length_percentage_css),
            ) {
                (Some(x), Some(y)) => format!("at {x} {y}"),
                _ => String::new(),
            };
            let head = [shape, at]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let head = if head.is_empty() {
                head
            } else {
                format!("{head}, ")
            };
            css.push_str(&format!(
                "background-image: {}radial-gradient({}{}); ",
                repeating(g),
                head,
                stops
            ));
        }
        return;
    }
    if let Some(g) = o.get("ConicGradient").and_then(|g| g.as_object()) {
        // A conic stop's position is a share of a turn (`Percent`), which
        // `gradient_stops` writes as the percentage a conic stop takes.
        if let Some(stops) = gradient_stops(g.get("stops")) {
            let from = g
                .get("from_degrees")
                .and_then(|a| a.as_f64())
                .unwrap_or(0.0);
            let at = match (
                g.get("position_x").and_then(length_percentage_css),
                g.get("position_y").and_then(length_percentage_css),
            ) {
                (Some(x), Some(y)) => format!(" at {x} {y}"),
                _ => String::new(),
            };
            css.push_str(&format!(
                "background-image: {}conic-gradient(from {}deg{}, {}); ",
                repeating(g),
                (from * 1e4).round() / 1e4,
                at,
                stops
            ));
        }
        return;
    }
    if let Some(img) = o.get("Image").and_then(|i| i.as_object())
        && let Some(url) = img.get("url").and_then(|u| u.as_str())
    {
        // Quote the URL so a path containing ')' or whitespace stays intact.
        css.push_str(&format!(
            "background-image: url(\"{}\"); ",
            url.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
}

/// Render a `Vec<GradientStop>` as a CSS color-stop list, or `None` if empty /
/// any stop is missing a color (a partial gradient would be worse than none).
fn gradient_stops(stops: Option<&Value>) -> Option<String> {
    let stops = stops?.as_array()?;
    if stops.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(stops.len());
    for stop in stops {
        let color = stop.get("color")?.as_str()?;
        match stop.get("position").and_then(length_percentage_css) {
            Some(pos) => out.push(format!("{color} {pos}")),
            None => out.push(color.to_string()),
        }
    }
    Some(out.join(", "))
}

/// A serialized `LengthPercentageValue` as CSS: `"Zero"`, `{"Length": px}`,
/// `{"Percent": fraction}` or `{"Calc": {px, pct}}`. `None` for anything else
/// (`null`, an unpositioned stop).
fn length_percentage_css(v: &Value) -> Option<String> {
    // The values are `f32`s widened to `f64`: four decimals drop the noise
    // (`0.6f32 * 100` is not 60).
    let n = |x: f64| (x * 1e4).round() / 1e4;
    if v.as_str() == Some("Zero") {
        return Some("0px".into());
    }
    let o = v.as_object()?;
    if let Some(len) = o.get("Length").and_then(|v| v.as_f64()) {
        return Some(format!("{}px", n(len)));
    }
    if let Some(pct) = o.get("Percent").and_then(|v| v.as_f64()) {
        return Some(format!("{}%", n(pct * 100.0)));
    }
    let c = o.get("Calc")?.as_object()?;
    let px = c.get("px")?.as_f64()?;
    let pct = c.get("pct")?.as_f64()?;
    Some(format!("calc({}% + {}px)", n(pct * 100.0), n(px)))
}

/// A serialized `RadialShape` as the `<ending-shape> <size>` of a
/// `radial-gradient()`.
fn radial_shape(v: &Value) -> Option<String> {
    let o = v.as_object()?;
    if let Some(r) = o.get("Circle").and_then(|r| r.as_f64()) {
        return Some(format!("circle {r}px"));
    }
    if let Some(radii) = o.get("Ellipse").and_then(|r| r.as_array()) {
        let rx = length_percentage_css(radii.first()?)?;
        let ry = length_percentage_css(radii.get(1)?)?;
        return Some(format!("ellipse {rx} {ry}"));
    }
    let e = o.get("Extent")?.as_object()?;
    let shape = if e.get("circle")?.as_bool()? {
        "circle"
    } else {
        "ellipse"
    };
    let extent = match e.get("extent")?.as_str()? {
        "ClosestSide" => "closest-side",
        "FarthestSide" => "farthest-side",
        "ClosestCorner" => "closest-corner",
        _ => "farthest-corner",
    };
    Some(format!("{shape} {extent}"))
}
