//! Feedback fixtures: alerts, loaders, progress, skeletons, notifications.

use rinch::prelude::*;

#[component]
pub(super) fn test_alert_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Alert { color: "blue", title: "Information", "This is an info alert." }
                Alert { color: "green", title: "Success", "Operation completed." }
                Alert { color: "yellow", title: "Warning", "Please be careful." }
                Alert { color: "red", title: "Error", "Something went wrong." }
            }
        }
    }
}

#[component]
pub(super) fn test_alert_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Alert { variant: "light", color: "blue", title: "Light", "Light variant alert." }
                Alert { variant: "filled", color: "blue", title: "Filled", "Filled variant alert." }
                Alert { variant: "outline", color: "blue", title: "Outline", "Outline variant alert." }
            }
        }
    }
}

#[component]
pub(super) fn test_loader_types() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "lg",
                Loader { r#type: "oval" }
                Loader { r#type: "dots" }
                Loader { r#type: "bars" }
            }
        }
    }
}

#[component]
pub(super) fn test_loader_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "lg", align: "center",
                Loader { size: "xs" }
                Loader { size: "sm" }
                Loader { size: "md" }
                Loader { size: "lg" }
                Loader { size: "xl" }
            }
        }
    }
}

#[component]
pub(super) fn test_loader_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "lg",
                Loader { color: "blue" }
                Loader { color: "cyan" }
                Loader { color: "green" }
                Loader { color: "violet" }
                Loader { color: "red" }
            }
        }
    }
}

#[component]
pub(super) fn test_progress_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                Progress { value: 25.0 }
                Progress { value: 50.0, color: "green" }
                Progress { value: 75.0, color: "orange", size: "lg" }
            }
        }
    }
}

#[component]
pub(super) fn test_progress_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Progress { value: 60.0, size: "xs", color: "cyan" }
                Progress { value: 60.0, size: "sm", color: "teal" }
                Progress { value: 60.0, size: "md", color: "green" }
                Progress { value: 60.0, size: "lg", color: "violet" }
            }
        }
    }
}

#[component]
pub(super) fn test_skeleton_patterns() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                // Text skeleton
                Skeleton { height: "8px", radius: "xl" }
                Skeleton { height: "8px", width: "70%", radius: "xl" }
                // Profile skeleton
                Group { gap: "sm",
                    Skeleton { height: "40px", width: "40px", circle: true }
                    Stack { gap: "xs",
                        Skeleton { height: "8px", width: "120px" }
                        Skeleton { height: "8px", width: "80px" }
                    }
                }
                // Card skeleton
                Skeleton { height: "120px", radius: "md" }
                Skeleton { height: "12px", width: "60%" }
                Skeleton { height: "8px" }
                Skeleton { height: "8px", width: "80%" }
            }
        }
    }
}

#[component]
pub(super) fn test_notification_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                Notification { title: "Success", color: "green",
                    "Your changes have been saved."
                }
                Notification { title: "Error", color: "red",
                    "Failed to save changes."
                }
                Notification { title: "Info", color: "blue",
                    "A new update is available."
                }
            }
        }
    }
}
