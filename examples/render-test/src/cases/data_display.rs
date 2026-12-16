//! Data-display fixtures: badges, avatars, lists.

use rinch::prelude::*;

#[component]
pub(super) fn test_badge_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                Badge { variant: "filled", "Filled" }
                Badge { variant: "light", "Light" }
                Badge { variant: "outline", "Outline" }
                Badge { variant: "dot", "Dot" }
            }
        }
    }
}

#[component]
pub(super) fn test_badge_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm", align: "center",
                Badge { size: "xs", "XS" }
                Badge { size: "sm", "SM" }
                Badge { size: "md", "MD" }
                Badge { size: "lg", "LG" }
                Badge { size: "xl", "XL" }
            }
        }
    }
}

#[component]
pub(super) fn test_badge_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Group { gap: "xs",
                    Badge { color: "blue", "Blue" }
                    Badge { color: "cyan", "Cyan" }
                    Badge { color: "teal", "Teal" }
                    Badge { color: "green", "Green" }
                    Badge { color: "lime", "Lime" }
                    Badge { color: "yellow", "Yellow" }
                }
                Group { gap: "xs",
                    Badge { color: "orange", "Orange" }
                    Badge { color: "red", "Red" }
                    Badge { color: "pink", "Pink" }
                    Badge { color: "grape", "Grape" }
                    Badge { color: "violet", "Violet" }
                    Badge { color: "indigo", "Indigo" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_avatar_initials() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                Avatar { name: "John Doe", color: "blue" }
                Avatar { name: "Jane Smith", color: "green" }
                Avatar { name: "Bob Wilson", color: "red" }
                Avatar { name: "Alice Brown", color: "violet" }
            }
        }
    }
}

#[component]
pub(super) fn test_avatar_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm", align: "center",
                Avatar { name: "A", size: "xs" }
                Avatar { name: "B", size: "sm" }
                Avatar { name: "C", size: "md" }
                Avatar { name: "D", size: "lg" }
                Avatar { name: "E", size: "xl" }
            }
        }
    }
}

#[component]
pub(super) fn test_list_unordered() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            List { r#type: "unordered",
                ListItem { "First item in the list" }
                ListItem { "Second item with content" }
                ListItem { "Third item here" }
            }
        }
    }
}

#[component]
pub(super) fn test_list_ordered() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            List { r#type: "ordered",
                ListItem { "Step one" }
                ListItem { "Step two" }
                ListItem { "Step three" }
            }
        }
    }
}

#[component]
pub(super) fn test_breadcrumbs() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                Breadcrumbs {
                    BreadcrumbsItem { href: "#", "Home" }
                    BreadcrumbsItem { href: "#", "Products" }
                    BreadcrumbsItem { "Details" }
                }
                Breadcrumbs { separator: ">",
                    BreadcrumbsItem { href: "#", "Root" }
                    BreadcrumbsItem { href: "#", "Folder" }
                    BreadcrumbsItem { "File" }
                }
            }
        }
    }
}
