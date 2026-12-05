//! Captures what a test logged at error level (or debug and above) on its own thread.

use std::cell::RefCell;
use std::fmt::Write;
use std::sync::{Arc, Mutex, Once};

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::Registry;

type Lines = Arc<Mutex<Vec<String>>>;

thread_local! {
    /// Where this thread's lines go while it catches them, and the least level caught.
    static CAUGHT: RefCell<Option<(Level, Lines)>> = const { RefCell::new(None) };
}

static SUBSCRIBED: Once = Once::new();

/// The lines logged on this thread while it is held.
#[derive(Debug)]
pub struct Errors {
    lines: Lines,
}

/// Catch what is logged at error level on this thread from now on (a
/// `#[tokio::test]`'s tasks run on it), until the value is dropped.
pub fn errors() -> Errors {
    caught(Level::ERROR)
}

/// Catch what is logged at debug level and above on this thread from now on, as [`errors`] does.
pub fn debugs() -> Errors {
    caught(Level::DEBUG)
}

fn caught(least: Level) -> Errors {
    SUBSCRIBED.call_once(|| {
        tracing::subscriber::set_global_default(Registry::default().with(Catch))
            .expect("no other subscriber is the process's in tests");
    });
    let lines = Lines::default();
    CAUGHT.with(|caught| *caught.borrow_mut() = Some((least, lines.clone())));
    Errors { lines }
}

impl Drop for Errors {
    fn drop(&mut self) {
        CAUGHT.with(|caught| *caught.borrow_mut() = None);
    }
}

impl Errors {
    /// Every line caught so far.
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().expect("the caught lines").clone()
    }

    /// Whether a line caught holds every one of `words`.
    pub fn said(&self, words: &[&str]) -> bool {
        self.lines()
            .iter()
            .any(|line| words.iter().all(|w| line.contains(w)))
    }
}

struct Catch;

impl<S: Subscriber> Layer<S> for Catch {
    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::DEBUG)
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        CAUGHT.with(|caught| {
            if let Some((least, lines)) = &*caught.borrow()
                && event.metadata().level() <= least
            {
                let mut line = Line::default();
                event.record(&mut line);
                let text = format!("{}{}", line.message, line.fields);
                lines.lock().expect("the caught lines").push(text);
            }
        });
    }
}

#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }
}
