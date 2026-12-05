use super::*;

#[test]
fn the_probe_is_called_with_its_parameters_and_whose_page_it_is() {
    let params = Probe {
        params: serde_json::from_str(
            r#"{"shown_counted":7,"loader_text_max":5,"rewrites_animated":3,
                "loaders":{"named":"spinner","controls":"button"}}"#,
        )
        .unwrap(),
        frame: "header".into(),
        declared_loaders: "[aria-busy=true]".into(),
    };
    let script = probe_script(&params, Runs::Browser);
    assert!(script.starts_with("// The engines' probe"), "{script}");
    assert!(script.contains("((P, RENDERED) => {"));
    assert!(
        script.ends_with(
            r#"})({"shown_counted":7,"loader_text_max":5,"rewrites_animated":3,"loaders":{"named":"spinner","controls":"button"},"frame":"header","declared_loaders":"[aria-busy=true]"}, false);
"#
        ),
        "{script}"
    );
    assert!(probe_script(&params, Runs::Renderer).ends_with("\"}, true);\n"));
}
