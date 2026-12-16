//! CSS-primitive fixtures: borders, radii, shadows, gradients, opacity, transforms, overflow, flexbox.

use rinch::prelude::*;

#[component]
pub(super) fn test_css_borders() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Group { gap: "md",
                div { style: "width: 80px; height: 80px; border: 2px solid #228be6;", "" }
                div { style: "width: 80px; height: 80px; border: 3px dashed #fa5252;", "" }
                div { style: "width: 80px; height: 80px; border: 1px solid #868e96; border-left: 4px solid #228be6;", "" }
                div { style: "width: 80px; height: 80px; border-top: 2px solid red; border-right: 2px solid green; border-bottom: 2px solid blue; border-left: 2px solid orange;", "" }
            }
        }
    }
}

#[component]
pub(super) fn test_css_border_radius() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Group { gap: "md",
                div { style: "width: 80px; height: 80px; background: #228be6; border-radius: 4px;", "" }
                div { style: "width: 80px; height: 80px; background: #40c057; border-radius: 12px;", "" }
                div { style: "width: 80px; height: 80px; background: #fab005; border-radius: 50%;", "" }
                div { style: "width: 80px; height: 80px; background: #fa5252; border-radius: 20px 0;", "" }
            }
        }
    }
}

#[component]
pub(super) fn test_css_shadows() -> NodeHandle {
    rsx! {
        div { style: "padding: 24px; background: white;",
            Group { gap: "lg",
                div { style: "width: 80px; height: 80px; background: white; box-shadow: 0 1px 3px rgba(0,0,0,0.12);", "" }
                div { style: "width: 80px; height: 80px; background: white; box-shadow: 0 4px 8px rgba(0,0,0,0.15);", "" }
                div { style: "width: 80px; height: 80px; background: white; box-shadow: 0 8px 16px rgba(0,0,0,0.2);", "" }
                div { style: "width: 80px; height: 80px; background: white; box-shadow: 0 2px 4px rgba(0,0,255,0.3);", "" }
            }
        }
    }
}

#[component]
pub(super) fn test_css_gradients() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Group { gap: "md",
                div { style: "width: 120px; height: 80px; background: linear-gradient(to right, #228be6, #40c057);", "" }
                div { style: "width: 120px; height: 80px; background: linear-gradient(135deg, #fa5252, #fab005);", "" }
                div { style: "width: 120px; height: 80px; background: linear-gradient(to bottom, #7950f2, #228be6, #40c057);", "" }
            }
        }
    }
}

#[component]
pub(super) fn test_css_opacity() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Group { gap: "md",
                div { style: "width: 80px; height: 60px; background: #228be6; opacity: 1.0;", "" }
                div { style: "width: 80px; height: 60px; background: #228be6; opacity: 0.75;", "" }
                div { style: "width: 80px; height: 60px; background: #228be6; opacity: 0.5;", "" }
                div { style: "width: 80px; height: 60px; background: #228be6; opacity: 0.25;", "" }
            }
        }
    }
}

#[component]
pub(super) fn test_css_transforms() -> NodeHandle {
    rsx! {
        div { style: "padding: 32px; background: white;",
            Group { gap: "lg",
                div { style: "width: 60px; height: 60px; background: #228be6; color: white; display: flex; align-items: center; justify-content: center; transform: rotate(45deg);",
                    Text { size: "xs", style: "color: white", "45deg" }
                }
                div { style: "width: 60px; height: 60px; background: #40c057; color: white; display: flex; align-items: center; justify-content: center; transform: scale(1.2);",
                    Text { size: "xs", style: "color: white", "1.2x" }
                }
                div { style: "width: 60px; height: 60px; background: #fab005; color: white; display: flex; align-items: center; justify-content: center; transform: skewX(10deg);",
                    Text { size: "xs", style: "color: white", "skew" }
                }
                div { style: "width: 60px; height: 60px; background: #fa5252; color: white; display: flex; align-items: center; justify-content: center; transform: rotate(-10deg) scale(0.9);",
                    Text { size: "xs", style: "color: white", "combo" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_css_overflow() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "md",
                div { style: "width: 100px; height: 50px; overflow: hidden; background: #f0f0f0; border: 1px solid #ccc;",
                    div { style: "width: 200px; height: 100px; background: #228be6; color: white; padding: 4px;", "Clipped overflow content that is wider and taller" }
                }
                div { style: "width: 100px; height: 50px; overflow: visible; background: #f0f0f0; border: 1px solid #ccc;",
                    div { style: "width: 150px; height: 80px; background: rgba(250,82,82,0.5); padding: 4px;", "Visible overflow" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_css_flexbox() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                // Flex grow
                div { style: "display: flex; gap: 8px; height: 30px;",
                    div { style: "flex: 1; background: #228be6;", "" }
                    div { style: "flex: 2; background: #40c057;", "" }
                    div { style: "flex: 1; background: #fab005;", "" }
                }
                // Flex align items
                div { style: "display: flex; gap: 8px; height: 60px; align-items: center;",
                    div { style: "width: 40px; height: 20px; background: #228be6;", "" }
                    div { style: "width: 40px; height: 40px; background: #40c057;", "" }
                    div { style: "width: 40px; height: 30px; background: #fab005;", "" }
                }
                // Flex wrap
                div { style: "display: flex; flex-wrap: wrap; gap: 8px; width: 200px;",
                    div { style: "width: 80px; height: 30px; background: #228be6;", "" }
                    div { style: "width: 80px; height: 30px; background: #40c057;", "" }
                    div { style: "width: 80px; height: 30px; background: #fab005;", "" }
                    div { style: "width: 80px; height: 30px; background: #fa5252;", "" }
                }
                // Flex column
                div { style: "display: flex; flex-direction: column; gap: 4px; height: 80px;",
                    div { style: "flex: 1; background: #228be6;", "" }
                    div { style: "flex: 1; background: #40c057;", "" }
                }
            }
        }
    }
}
