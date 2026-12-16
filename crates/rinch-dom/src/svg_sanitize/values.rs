//! What each property and attribute holds, and how its value is parsed and
//! written back (a value that does not parse is dropped).

use std::fmt::Write as _;

/// What a reference may name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Want {
    PaintServer,
    Gradient,
    ClipPath,
    Mask,
    Filter,
    Marker,
    Drawable,
}

impl Want {
    pub(super) fn accepts(self, name: &str) -> bool {
        match self {
            Want::PaintServer => {
                matches!(name, "linearGradient" | "radialGradient" | "pattern")
            }
            Want::Gradient => matches!(name, "linearGradient" | "radialGradient"),
            Want::ClipPath => name == "clipPath",
            Want::Mask => name == "mask",
            Want::Filter => name == "filter",
            Want::Marker => name == "marker",
            Want::Drawable => matches!(
                name,
                "g" | "a"
                    | "svg"
                    | "symbol"
                    | "use"
                    | "switch"
                    | "path"
                    | "rect"
                    | "circle"
                    | "ellipse"
                    | "line"
                    | "polyline"
                    | "polygon"
            ),
        }
    }
}

/// How a property's or attribute's value is parsed and written back.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Paint,
    Ref(Want),
    Color,
    Number,
    NumberList,
    Length,
    LengthList,
    Keyword,
    Path,
    Points,
    Transform,
    Name,
}

/// Properties: from attributes, `style=""` and `<style>` alike.
pub(super) fn property_kind(name: &str) -> Option<Kind> {
    Some(match name {
        "fill" | "stroke" => Kind::Paint,
        "clip-path" => Kind::Ref(Want::ClipPath),
        "mask" => Kind::Ref(Want::Mask),
        "filter" => Kind::Ref(Want::Filter),
        "marker-start" | "marker-mid" | "marker-end" => Kind::Ref(Want::Marker),
        "stop-color" | "flood-color" | "color" => Kind::Color,
        "opacity" | "fill-opacity" | "stroke-opacity" | "stop-opacity" | "flood-opacity"
        | "stroke-miterlimit" => Kind::Number,
        "stroke-width" | "stroke-dashoffset" => Kind::Length,
        "stroke-dasharray" => Kind::LengthList,
        "fill-rule"
        | "clip-rule"
        | "stroke-linecap"
        | "stroke-linejoin"
        | "display"
        | "visibility"
        | "color-interpolation-filters"
        | "color-interpolation"
        | "shape-rendering"
        | "paint-order"
        | "mix-blend-mode"
        | "isolation"
        | "mask-type"
        | "overflow"
        | "vector-effect" => Kind::Keyword,
        _ => return None,
    })
}

/// Attributes that are not properties.
pub(super) fn attribute_kind(name: &str) -> Option<Kind> {
    Some(match name {
        "x" | "y" | "width" | "height" | "rx" | "ry" | "cx" | "cy" | "r" | "x1" | "y1" | "x2"
        | "y2" | "fx" | "fy" | "fr" | "refX" | "refY" | "markerWidth" | "markerHeight" => {
            Kind::Length
        }
        "viewBox" | "stdDeviation" | "values" | "k1" | "k2" | "k3" | "k4" | "dx" | "dy" => {
            Kind::NumberList
        }
        "offset" => Kind::Number,
        "preserveAspectRatio"
        | "gradientUnits"
        | "spreadMethod"
        | "patternUnits"
        | "patternContentUnits"
        | "clipPathUnits"
        | "maskUnits"
        | "maskContentUnits"
        | "markerUnits"
        | "orient"
        | "filterUnits"
        | "primitiveUnits"
        | "type"
        | "operator"
        | "mode"
        | "edgeMode" => Kind::Keyword,
        "in" | "in2" | "result" => Kind::Name,
        "d" => Kind::Path,
        "points" => Kind::Points,
        "transform" | "gradientTransform" | "patternTransform" => Kind::Transform,
        _ => return None,
    })
}

/// A number written back exactly (Rust's shortest round-trip form, never
/// an exponent).
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

fn length(l: svgtypes::Length) -> String {
    use svgtypes::LengthUnit as U;
    let unit = match l.unit {
        U::None => "",
        U::Em => "em",
        U::Ex => "ex",
        U::Px => "px",
        U::In => "in",
        U::Cm => "cm",
        U::Mm => "mm",
        U::Pt => "pt",
        U::Pc => "pc",
        U::Percent => "%",
    };
    format!("{}{unit}", num(l.number))
}

fn color(c: svgtypes::Color) -> String {
    if c.alpha == 255 {
        format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
    } else {
        format!(
            "rgba({},{},{},{})",
            c.red,
            c.green,
            c.blue,
            num(f64::from(c.alpha) / 255.0)
        )
    }
}

/// The id a `url(#id)` (or `url("#id")`) names.
fn url_id(v: &str) -> Option<&str> {
    let v = v.trim();
    let inner = v.strip_prefix("url(")?.strip_suffix(')')?;
    inner.trim().trim_matches(['"', '\'']).strip_prefix('#')
}

/// The vertices of a path's data, and the data written back.
pub(super) fn path_data(d: &str) -> (String, u64) {
    use svgtypes::SimplePathSegment as S;
    let mut out = String::new();
    let mut n = 0;
    for seg in svgtypes::SimplifyingPathParser::from(d) {
        let Ok(seg) = seg else { break };
        n += 1;
        match seg {
            S::MoveTo { x, y } => write!(out, "M{} {} ", num(x), num(y)),
            S::LineTo { x, y } => write!(out, "L{} {} ", num(x), num(y)),
            S::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => write!(
                out,
                "C{} {} {} {} {} {} ",
                num(x1),
                num(y1),
                num(x2),
                num(y2),
                num(x),
                num(y)
            ),
            S::Quadratic { x1, y1, x, y } => {
                write!(out, "Q{} {} {} {} ", num(x1), num(y1), num(x), num(y))
            }
            S::ClosePath => write!(out, "Z "),
        }
        .expect("a String");
    }
    (out.trim_end().to_string(), n)
}

/// A value of `kind` parsed and written back; `None` when it does not parse.
/// A reference is returned as `Err((want, id, fallback))` for the caller to
/// resolve.
#[allow(clippy::type_complexity)]
pub(super) fn sanitize_value(
    kind: Kind,
    v: &str,
) -> Option<Result<String, (Want, String, Option<String>)>> {
    let v = v.trim();
    Some(Ok(match kind {
        Kind::Paint => match svgtypes::Paint::from_str(v).ok()? {
            svgtypes::Paint::None => "none".into(),
            svgtypes::Paint::Inherit => "inherit".into(),
            svgtypes::Paint::CurrentColor => "currentColor".into(),
            svgtypes::Paint::Color(c) => color(c),
            svgtypes::Paint::ContextFill => "context-fill".into(),
            svgtypes::Paint::ContextStroke => "context-stroke".into(),
            svgtypes::Paint::FuncIRI(id, fallback) => {
                let fallback = fallback.map(|f| match f {
                    svgtypes::PaintFallback::None => "none".to_string(),
                    svgtypes::PaintFallback::CurrentColor => "currentColor".to_string(),
                    svgtypes::PaintFallback::Color(c) => color(c),
                });
                return Some(Err((Want::PaintServer, id.to_string(), fallback)));
            }
        },
        Kind::Ref(want) => {
            if v == "none" {
                "none".into()
            } else {
                return Some(Err((want, url_id(v)?.to_string(), None)));
            }
        }
        Kind::Color => {
            if v.eq_ignore_ascii_case("currentcolor") {
                "currentColor".into()
            } else {
                color(v.parse::<svgtypes::Color>().ok()?)
            }
        }
        Kind::Number => {
            let (n, pct) = match v.strip_suffix('%') {
                Some(p) => (p, true),
                None => (v, false),
            };
            let n: f64 = n.trim().parse().ok()?;
            if pct { format!("{}%", num(n)) } else { num(n) }
        }
        Kind::NumberList => {
            let mut out = Vec::new();
            for n in svgtypes::NumberListParser::from(v) {
                out.push(num(n.ok()?));
            }
            if out.is_empty() {
                return None;
            }
            out.join(" ")
        }
        Kind::Length => length(v.parse::<svgtypes::Length>().ok()?),
        Kind::LengthList => {
            if v == "none" {
                "none".into()
            } else {
                let mut out = Vec::new();
                for l in svgtypes::LengthListParser::from(v) {
                    out.push(length(l.ok()?));
                }
                if out.is_empty() {
                    return None;
                }
                out.join(" ")
            }
        }
        Kind::Keyword => {
            if v.len() > 64
                || !v
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " .,%+-_".contains(c))
            {
                return None;
            }
            v.to_string()
        }
        Kind::Name => {
            if v.len() > 64
                || !v
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
            {
                return None;
            }
            v.to_string()
        }
        Kind::Path => path_data(v).0,
        Kind::Points => {
            let pts: Vec<String> = svgtypes::PointsParser::from(v)
                .map(|(x, y)| format!("{},{}", num(x), num(y)))
                .collect();
            pts.join(" ")
        }
        Kind::Transform => {
            let t = v.parse::<svgtypes::Transform>().ok()?;
            format!(
                "matrix({} {} {} {} {} {})",
                num(t.a),
                num(t.b),
                num(t.c),
                num(t.d),
                num(t.e),
                num(t.f)
            )
        }
    }))
}
