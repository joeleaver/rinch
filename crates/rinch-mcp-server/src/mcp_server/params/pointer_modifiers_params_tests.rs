use super::{ClickParams, MouseDownParams, MouseUpParams, unknown_modifier_error};

#[test]
fn click_mouse_down_and_mouse_up_accept_a_modifiers_array() {
    let json = r#"{"x":1,"y":2,"modifiers":["ctrl"]}"#;
    let ctrl = Some(vec!["ctrl".to_string()]);
    assert_eq!(
        serde_json::from_str::<ClickParams>(json).unwrap().modifiers,
        ctrl
    );
    assert_eq!(
        serde_json::from_str::<MouseDownParams>(json)
            .unwrap()
            .modifiers,
        ctrl
    );
    assert_eq!(
        serde_json::from_str::<MouseUpParams>(json)
            .unwrap()
            .modifiers,
        ctrl
    );
    let p: ClickParams = serde_json::from_str(r#"{"x":1,"y":2}"#).unwrap();
    assert_eq!(p.modifiers, None);
}

#[test]
fn every_known_name_passes_and_an_unknown_one_is_an_error() {
    let known: Vec<String> = [
        "ctrl", "Control", "shift", "alt", "option", "meta", "CMD", "super",
    ]
    .iter()
    .map(|n| n.to_string())
    .collect();
    assert!(unknown_modifier_error(&known).is_none());
    let err = unknown_modifier_error(&["ctrl".into(), "hyper".into()])
        .expect("an unknown name is an error");
    assert_eq!(err.is_error, Some(true));
    let text = format!("{:?}", err.content);
    assert!(
        text.contains("Unknown modifier name") && text.contains("hyper"),
        "{text}"
    );
}
