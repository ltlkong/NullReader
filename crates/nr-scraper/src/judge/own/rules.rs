//! The rules of own requests (`of: own-request`).

use crate::judge::compile::Test;
use crate::judge::seed::Condition;

/// What a set's rules of own requests are and read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Own {
    /// How many rules of own requests the set has.
    pub rules: usize,
    /// One of them reads an own request's body: only then is the start of such a body kept.
    pub reads_body: bool,
}

impl Own {
    /// Another rule of own requests, with these conditions: its number.
    pub(crate) fn add(&mut self, when: &[Test]) -> usize {
        self.reads_body |= when.iter().any(reads_body);
        self.rules += 1;
        self.rules - 1
    }
}

fn reads_body(test: &Test) -> bool {
    match test {
        Test::Body { .. } => true,
        Test::Any(tests) | Test::All(tests) => tests.iter().any(reads_body),
        Test::Not(inner) => reads_body(inner),
        _ => false,
    }
}

/// Whether every condition of `when` is one an own request has.
pub(crate) fn check(when: &[Condition]) -> Result<(), String> {
    for condition in when {
        let kind = match condition {
            Condition::Status { .. }
            | Condition::Header { .. }
            | Condition::Cookie(_)
            | Condition::Url(_)
            | Condition::FinalUrl { .. }
            | Condition::AskedUrl { .. }
            | Condition::Body { .. } => continue,
            Condition::Any(list) | Condition::All(list) => {
                check(list)?;
                continue;
            }
            Condition::Not(inner) => {
                check(std::slice::from_ref(inner))?;
                continue;
            }
            Condition::Document(_) => "document",
            Condition::Live(_) => "live",
            Condition::Runs(_) => "runs",
            Condition::Fact { .. } => "fact",
            Condition::Seen { .. } => "seen",
            Condition::Empty { .. } => "empty",
            Condition::Named { .. } => "named",
            Condition::Css { .. } => "css",
            Condition::XPath(_) => "xpath",
        };
        return Err(format!(
            "an own request has no `{kind}`: a rule of own requests reads status, header, \
             cookie, url, final_url, asked_url and body"
        ));
    }
    Ok(())
}
