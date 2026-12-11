pub fn styles() -> String {
    r#"
/* Mark (highlighted text) */
.rinch-mark {
    background-color: var(--rinch-mark-color, var(--rinch-color-mark));
    color: inherit;
    padding: 0 0.125rem;
    border-radius: var(--rinch-radius-xs);
}
"#
    .to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-mark"];
