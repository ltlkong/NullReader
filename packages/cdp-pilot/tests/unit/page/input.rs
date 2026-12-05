use super::*;

#[test]
fn selectors_are_script_literals() {
    assert!(appears(r#"a[href="x"]"#).contains(r#"const s = "a[href=\"x\"]";"#));
    assert!(middle("#b'</script>").contains(r##"document.querySelector("#b'</script>")"##));
    let chosen = choose("#c", r#"a"b"#);
    assert!(
        chosen.contains(r##"document.querySelector("#c")"##),
        "{chosen}"
    );
    assert!(chosen.contains(r#"o.value === "a\"b""#), "{chosen}");
}

#[test]
fn every_typed_character_has_a_key() {
    for c in "Hello, World! 123".chars() {
        let mut buf = [0; 4];
        assert!(
            keys::get_key_definition(&*c.encode_utf8(&mut buf)).is_some(),
            "{c:?}"
        );
    }
}

#[test]
fn a_key_that_types_goes_down_with_its_text_and_one_that_does_not_raw() {
    let a = keys::get_key_definition("a").unwrap();
    let [down, up] = strokes(a);
    assert_eq!(down.r#type, DispatchKeyEventType::KeyDown);
    assert_eq!(down.text.as_deref(), Some("a"));
    assert_eq!((up.r#type, up.text), (DispatchKeyEventType::KeyUp, None));
    let enter = keys::get_key_definition("Enter").unwrap();
    let [down, _] = strokes(enter);
    assert_eq!(down.key.as_deref(), Some("Enter"));
    let tab = keys::get_key_definition("Tab").unwrap();
    assert_eq!(strokes(tab)[0].r#type, DispatchKeyEventType::RawKeyDown);
}

#[test]
fn a_click_is_a_move_then_a_press_and_release_of_the_left_button() {
    let moved = mouse(DispatchMouseEventType::MouseMoved, 1.0, 2.0);
    assert!(moved.button.is_none() && moved.click_count.is_none());
    let pressed = mouse(DispatchMouseEventType::MousePressed, 1.0, 2.0);
    assert_eq!(
        (pressed.button, pressed.click_count),
        (Some(MouseButton::Left), Some(1))
    );
}
