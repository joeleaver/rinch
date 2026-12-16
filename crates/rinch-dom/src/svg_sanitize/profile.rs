//! The profile's element vocabulary: what is written to the output, what
//! usvg knows, what is left out, and what may be used only one level deep.

/// The SVG namespace; an element in no namespace counts as SVG, as usvg
/// reads it.
pub(super) const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Elements written to the output (`a` as a `g`).
pub(super) const KEPT: &[&str] = &[
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "a",
    "switch",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "mask",
    "pattern",
    "marker",
    "filter",
];

/// Filter primitives cheap per pixel (a drop shadow's parts).
pub(super) const FILTERS: &[&str] = &[
    "feGaussianBlur",
    "feOffset",
    "feFlood",
    "feColorMatrix",
    "feComposite",
    "feBlend",
    "feDropShadow",
    "feMerge",
];

/// Every element usvg reads (its `EId`). Any other name it skips, subtree and
/// all; a name here that the profile does not keep or ignore refuses the
/// file.
pub(super) const USVG_ELEMENTS: &[&str] = &[
    "a",
    "circle",
    "clipPath",
    "defs",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "g",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "stop",
    "style",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "tref",
    "tspan",
    "use",
];

/// Left out of the output with everything inside them.
pub(super) const DROPPED: &[&str] = &[
    "text",
    "image",
    "foreignObject",
    "style",
    "title",
    "desc",
    "metadata",
];

/// Elements that may be used only one level deep.
pub(super) const ONE_LEVEL: &[&str] = &["clipPath", "mask", "pattern", "marker"];
