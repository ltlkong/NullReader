use std::error::Error;
use std::fmt;

use super::*;

#[derive(Debug)]
struct Layer(&'static str, Option<Box<dyn Error + 'static>>);

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Error for Layer {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.1.as_deref()
    }
}

#[test]
fn writes_each_source_after_a_colon() {
    let err = Layer(
        "the browser is not there",
        Some(Box::new(Layer(
            "start /bin/browser",
            Some(Box::new(Layer("no such file", None))),
        ))),
    );
    assert_eq!(
        chain(&err).to_string(),
        "the browser is not there: start /bin/browser: no such file"
    );
}

#[test]
fn an_error_without_a_source_is_its_message() {
    assert_eq!(chain(&Layer("gone", None)).to_string(), "gone");
}
