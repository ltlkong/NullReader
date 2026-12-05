//! The action vocabulary, as data.

use serde::{Deserialize, Serialize};

/// A selector, typed text, key, value or address is at most this long.
pub const MAX_TEXT_LEN: usize = 4_096;

/// Maximum capture name length in characters, the same as a selector name.
pub const MAX_CAPTURE_NAME_CHARS: usize = 100;

/// How long an action's target is waited for on a page that stays active, unless a `wait_for` sets
/// its own timeout.
pub const TARGET_WAIT_MS: u64 = 5_000;

/// One action, run in order with the others of its list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Pause for a fixed time: the one timed wait, because the request asked for it.
    Wait {
        /// Milliseconds to wait.
        ms: u64,
    },
    /// Wait until an element matching a CSS selector exists, woken by the change of the document
    /// that brings it.
    WaitFor {
        /// CSS selector.
        selector: String,
        /// Longest time to wait on a page that stays active, in milliseconds (default 5 s).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
        /// The page may lack the element: one that did not come in time is passed over.
        #[serde(default, skip_serializing_if = "is_false")]
        optional: bool,
    },
    /// Click the middle of the element matching a CSS selector.
    Click {
        /// CSS selector.
        selector: String,
        /// The page may lack the element: passed over without it.
        #[serde(default, skip_serializing_if = "is_false")]
        optional: bool,
    },
    /// Click the element matching a CSS selector, then type text into it.
    Type {
        /// CSS selector.
        selector: String,
        /// Text to type.
        text: String,
        /// The page may lack the element: passed over without it.
        #[serde(default, skip_serializing_if = "is_false")]
        optional: bool,
    },
    /// Press and release a key (`Enter`, `Tab`, `ArrowDown`, a character).
    Press {
        /// The key's name.
        key: String,
    },
    /// Walk down the page a screen at a time with the wheel.
    Scroll {
        /// How many screens (default 8).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screens: Option<u32>,
    },
    /// Move the pointer to a point of the window.
    Move {
        /// CSS pixels from the window's left.
        x: f64,
        /// CSS pixels from the window's top.
        y: f64,
    },
    /// Choose an option of the `<select>` matching a CSS selector: the one whose value is `value`.
    Select {
        /// CSS selector of the `<select>`.
        selector: String,
        /// The option's value.
        value: String,
        /// The page may lack the element: passed over without it.
        #[serde(default, skip_serializing_if = "is_false")]
        optional: bool,
    },
    /// Load the page's document again.
    Reload {},
    /// Go to another address.
    Visit {
        /// Absolute http(s) address.
        url: String,
    },
    /// Take a snapshot of the page as it stands at this point.
    Capture {
        /// Its name, by which a selector reads it: 1 to 100 characters.
        name: String,
    },
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes the field by reference"
)]
fn is_false(b: &bool) -> bool {
    !b
}

/// The name of an action, which is what a scraper declares it can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    /// Pause for a fixed time (`wait`).
    Wait,
    /// Wait for an element (`wait_for`).
    WaitFor,
    /// Click an element (`click`).
    Click,
    /// Type text into an element (`type`).
    Type,
    /// Press a key (`press`).
    Press,
    /// Walk down the page with the wheel (`scroll`).
    Scroll,
    /// Move the pointer (`move`).
    Move,
    /// Choose an option of a `<select>` (`select`).
    Select,
    /// Load the page's document again (`reload`).
    Reload,
    /// Go to another address (`visit`).
    Visit,
    /// Take a snapshot of the page as it stands (`capture`).
    Capture,
}

impl Verb {
    /// Every verb, in the order they are declared.
    pub const ALL: [Verb; 11] = [
        Verb::Wait,
        Verb::WaitFor,
        Verb::Click,
        Verb::Type,
        Verb::Press,
        Verb::Scroll,
        Verb::Move,
        Verb::Select,
        Verb::Reload,
        Verb::Visit,
        Verb::Capture,
    ];

    /// The name as written (`wait_for`).
    pub fn as_str(self) -> &'static str {
        match self {
            Verb::Wait => "wait",
            Verb::WaitFor => "wait_for",
            Verb::Click => "click",
            Verb::Type => "type",
            Verb::Press => "press",
            Verb::Scroll => "scroll",
            Verb::Move => "move",
            Verb::Select => "select",
            Verb::Reload => "reload",
            Verb::Visit => "visit",
            Verb::Capture => "capture",
        }
    }

    /// The verbs `actions` use, each once.
    pub fn of(actions: &[Action]) -> Vec<Verb> {
        let mut verbs: Vec<Verb> = actions.iter().map(Action::verb).collect();
        verbs.sort();
        verbs.dedup();
        verbs
    }
}

impl Action {
    /// The verb the action is written with.
    pub fn verb(&self) -> Verb {
        match self {
            Action::Wait { .. } => Verb::Wait,
            Action::WaitFor { .. } => Verb::WaitFor,
            Action::Click { .. } => Verb::Click,
            Action::Type { .. } => Verb::Type,
            Action::Press { .. } => Verb::Press,
            Action::Scroll { .. } => Verb::Scroll,
            Action::Move { .. } => Verb::Move,
            Action::Select { .. } => Verb::Select,
            Action::Reload {} => Verb::Reload,
            Action::Visit { .. } => Verb::Visit,
            Action::Capture { .. } => Verb::Capture,
        }
    }

    /// Whether the action is well formed.
    ///
    /// # Errors
    /// A message naming what is wrong.
    pub fn check(&self) -> Result<(), String> {
        let texts: &[(&str, &str)] = match self {
            Action::Scroll { screens: Some(0) } => {
                return Err("a scroll goes at least one screen".into());
            }
            Action::Wait { .. } | Action::Scroll { .. } | Action::Reload {} => &[],
            Action::WaitFor { selector, .. } | Action::Click { selector, .. } => {
                &[("selector", selector.as_str())]
            }
            Action::Type { selector, text, .. } => {
                if text.len() > MAX_TEXT_LEN {
                    return Err(format!("text longer than {MAX_TEXT_LEN} bytes"));
                }
                &[("selector", selector.as_str())]
            }
            Action::Press { key } => &[("key", key.as_str())],
            Action::Select {
                selector, value, ..
            } => {
                if value.len() > MAX_TEXT_LEN {
                    return Err(format!("value longer than {MAX_TEXT_LEN} bytes"));
                }
                &[("selector", selector.as_str())]
            }
            Action::Move { x, y } => {
                if !(x.is_finite() && y.is_finite() && *x >= 0.0 && *y >= 0.0) {
                    return Err("x and y are CSS pixels from the window's top left".into());
                }
                &[]
            }
            Action::Visit { url } => {
                let absolute = url::Url::parse(url)
                    .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
                if !absolute {
                    return Err(format!("url {url:?} is no absolute http(s) address"));
                }
                &[("url", url.as_str())]
            }
            Action::Capture { name } => {
                let chars = name.chars().count();
                if chars > MAX_CAPTURE_NAME_CHARS {
                    return Err(format!(
                        "a capture's name is at most {MAX_CAPTURE_NAME_CHARS} characters (got {chars})"
                    ));
                }
                &[("name", name.as_str())]
            }
        };
        for (what, text) in texts {
            if text.trim().is_empty() {
                return Err(format!("{what} is empty"));
            }
            if text.len() > MAX_TEXT_LEN {
                return Err(format!("{what} longer than {MAX_TEXT_LEN} bytes"));
            }
        }
        Ok(())
    }

    /// Whether the page may lack its target (see the module).
    pub fn optional(&self) -> bool {
        match self {
            Action::WaitFor { optional, .. }
            | Action::Click { optional, .. }
            | Action::Type { optional, .. }
            | Action::Select { optional, .. } => *optional,
            _ => false,
        }
    }

    /// The action as written into logs and error messages.
    pub fn describe(&self) -> String {
        let described = match self {
            Action::Wait { ms } => format!("wait {ms}ms"),
            Action::WaitFor {
                selector,
                timeout_ms: Some(ms),
                ..
            } => format!("wait_for {selector:?} (timeout {ms}ms)"),
            Action::WaitFor { selector, .. } => format!("wait_for {selector:?}"),
            Action::Click { selector, .. } => format!("click {selector:?}"),
            Action::Type { selector, text, .. } => {
                format!("type into {selector:?} ({} chars)", text.chars().count())
            }
            Action::Press { key } => format!("press {key:?}"),
            Action::Scroll { screens: None } => "scroll".to_string(),
            Action::Scroll { screens: Some(n) } => format!("scroll {n} screens"),
            Action::Move { x, y } => format!("move to ({x}, {y})"),
            Action::Select {
                selector, value, ..
            } => format!("select {value:?} in {selector:?}"),
            Action::Reload {} => "reload".to_string(),
            Action::Visit { url } => format!("visit {url:?}"),
            Action::Capture { name } => format!("capture {name:?}"),
        };
        if self.optional() {
            format!("{described} (optional)")
        } else {
            described
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/action.rs"]
mod tests;
