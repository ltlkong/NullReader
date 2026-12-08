use super::*;

#[test]
fn unknown_keys_are_refused_and_the_relay_is_optional() {
    let file = ConfigFile::from_text("config.yaml", "light:\n  colour: 80\n");
    let err = LightConfig::load(&file).unwrap_err();
    assert!(err.to_string().contains("colour"), "{err}");
    assert!(
        LightConfig::load(&ConfigFile::from_text("config.yaml", ""))
            .unwrap()
            .relay
            .is_none()
    );
}
