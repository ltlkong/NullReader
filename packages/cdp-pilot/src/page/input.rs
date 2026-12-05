//! Input as a person's: raw `Input` events at coordinates, and elements looked up and measured in
//! the isolated world, never through the page's main world.

use chromey::cdp::browser_protocol::input::{
    DispatchKeyEventParams, DispatchKeyEventType, DispatchMouseEventParams, DispatchMouseEventType,
    MouseButton,
};
use chromey::keys::{self, KeyDefinition};
use tokio::time::Instant;

use super::Page;
use crate::error::{Error, Result};

/// Documents a [`Page::wait_for`] follows the page to before it gives up on finding its element.
const WAIT_FOR_DOCUMENTS: usize = 20;

/// An element's box, in the viewport's CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct ElementBox {
    /// Its middle, from the viewport's left.
    pub x: f64,
    /// Its middle, from the viewport's top.
    pub y: f64,
    /// Its width.
    pub width: f64,
    /// Its height.
    pub height: f64,
}

/// A selector as a script literal.
fn literal(selector: &str) -> String {
    serde_json::Value::from(selector).to_string()
}

/// A promise that resolves once an element matches `selector`.
fn appears(selector: &str) -> String {
    format!(
        "new Promise((resolve) => {{ const s = {}; \
         if (document.querySelector(s)) return resolve(true); \
         const o = new MutationObserver(() => {{ if (document.querySelector(s)) {{ o.disconnect(); resolve(true); }} }}); \
         o.observe(document, {{ subtree: true, childList: true, attributes: true }}); }})",
        literal(selector)
    )
}

/// The element brought into view, and the middle of its box in viewport coordinates.
fn middle(selector: &str) -> String {
    format!(
        "(() => {{ const e = document.querySelector({}); if (!e) return null; \
         e.scrollIntoViewIfNeeded(true); const r = e.getBoundingClientRect(); \
         return [r.left + r.width / 2, r.top + r.height / 2, r.width, r.height]; }})()",
        literal(selector)
    )
}

/// Choose the option whose value is `value` of the `<select>` `selector` matches.
fn choose(selector: &str, value: &str) -> String {
    format!(
        "(() => {{ const e = document.querySelector({}); if (!e) return null; \
         if (!(e instanceof HTMLSelectElement)) return false; \
         const o = [...e.options].find((o) => o.value === {}); if (!o) return false; \
         o.selected = true; \
         e.dispatchEvent(new Event('input', {{ bubbles: true }})); \
         e.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()",
        literal(selector),
        literal(value)
    )
}

/// One mouse event at `(x, y)`; a press or release is of the left button, one click.
fn mouse(kind: DispatchMouseEventType, x: f64, y: f64) -> DispatchMouseEventParams {
    let pressing = !matches!(kind, DispatchMouseEventType::MouseMoved);
    let mut event = DispatchMouseEventParams::new(kind, x, y);
    if pressing {
        event.button = Some(MouseButton::Left);
        event.click_count = Some(1);
    }
    event
}

/// The key going down and up.
fn strokes(key: &KeyDefinition) -> [DispatchKeyEventParams; 2] {
    let typed = key
        .text
        .or((key.key.chars().count() == 1).then_some(key.key));
    [DispatchKeyEventType::KeyDown, DispatchKeyEventType::KeyUp].map(|kind| {
        let down = matches!(kind, DispatchKeyEventType::KeyDown);
        DispatchKeyEventParams {
            r#type: match (down, typed) {
                (true, None) => DispatchKeyEventType::RawKeyDown,
                _ => kind,
            },
            key: Some(key.key.to_string()),
            code: Some(key.code.to_string()),
            windows_virtual_key_code: Some(key.key_code),
            native_virtual_key_code: Some(key.key_code),
            text: typed.filter(|_| down).map(str::to_string),
            ..Default::default()
        }
    })
}

impl Page {
    /// Move the pointer to `(x, y)`.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Input.dispatchMouseEvent`, [`Error::Refused`] when it refuses it.
    pub async fn mouse_move(&self, x: f64, y: f64) -> Result<()> {
        self.send(mouse(DispatchMouseEventType::MouseMoved, x, y))
            .await
    }

    /// Move to `(x, y)` and press and release the left button there.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Input.dispatchMouseEvent`, [`Error::Refused`] when it refuses an event.
    pub async fn click_at(&self, x: f64, y: f64) -> Result<()> {
        for kind in [
            DispatchMouseEventType::MouseMoved,
            DispatchMouseEventType::MousePressed,
            DispatchMouseEventType::MouseReleased,
        ] {
            self.send(mouse(kind, x, y)).await?;
        }
        Ok(())
    }

    /// Press the left button at `(x, y)` and keep it down.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Input.dispatchMouseEvent`, [`Error::Refused`] when it refuses it.
    pub async fn mouse_down(&self, x: f64, y: f64) -> Result<()> {
        self.send(mouse(DispatchMouseEventType::MousePressed, x, y))
            .await
    }

    /// Release the left button at `(x, y)`.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Input.dispatchMouseEvent`, [`Error::Refused`] when it refuses it.
    pub async fn mouse_up(&self, x: f64, y: f64) -> Result<()> {
        self.send(mouse(DispatchMouseEventType::MouseReleased, x, y))
            .await
    }

    /// Turn the wheel at `(x, y)` by `(dx, dy)` CSS pixels.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Input.dispatchMouseEvent`, [`Error::Refused`] when it refuses it.
    pub async fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<()> {
        let mut wheel = DispatchMouseEventParams::new(DispatchMouseEventType::MouseWheel, x, y);
        wheel.delta_x = Some(dx);
        wheel.delta_y = Some(dy);
        self.send(wheel).await
    }

    /// The box of the element `selector` matches, brought into view first; none when nothing
    /// matches.
    ///
    /// # Errors
    /// A selector that is not one is [`Error::Script`].
    pub async fn element_box(&self, selector: &str) -> Result<Option<ElementBox>> {
        let found: Option<(f64, f64, f64, f64)> = self.in_world(&middle(selector)).await?;
        Ok(found.map(|(x, y, width, height)| ElementBox {
            x,
            y,
            width,
            height,
        }))
    }

    /// Click the middle of the element `selector` matches, as a person does.
    ///
    /// # Errors
    /// [`Error::Element`] when no element matches `selector`, or it has no box to click.
    pub async fn click(&self, selector: &str) -> Result<()> {
        let found = self
            .element_box(selector)
            .await?
            .ok_or_else(|| Error::Element(format!("no element matches {selector:?}")))?;
        if found.width <= 0.0 || found.height <= 0.0 {
            return Err(Error::Element(format!(
                "element {selector:?} has no box to click"
            )));
        }
        self.click_at(found.x, found.y).await
    }

    /// Type `text` into whatever has the focus.
    ///
    /// # Errors
    /// [`Error::Element`] when no key of the US layout types a character of `text`.
    pub async fn type_text(&self, text: &str) -> Result<()> {
        for c in text.chars() {
            let mut buf = [0; 4];
            let c = c.encode_utf8(&mut buf);
            let key = keys::get_key_definition(&*c)
                .ok_or_else(|| Error::Element(format!("no key types {c:?}")))?;
            for stroke in strokes(key) {
                self.send(stroke).await?;
            }
        }
        Ok(())
    }

    /// Press and release the key named `key` (`Enter`, `Tab`, `ArrowDown`, a character).
    ///
    /// # Errors
    /// [`Error::Element`] when no key is named `key`.
    pub async fn press(&self, key: &str) -> Result<()> {
        let key = keys::get_key_definition(key)
            .ok_or_else(|| Error::Element(format!("no key is named {key:?}")))?;
        for stroke in strokes(key) {
            self.send(stroke).await?;
        }
        Ok(())
    }

    /// Choose the option whose value is `value` of the `<select>` `selector` matches.
    ///
    /// # Errors
    /// [`Error::Element`] when no element matches `selector`, or it is no `<select>` with an option
    /// of value `value`.
    pub async fn select_option(&self, selector: &str, value: &str) -> Result<()> {
        match self
            .in_world::<Option<bool>>(&choose(selector, value))
            .await?
        {
            Some(true) => Ok(()),
            Some(false) => Err(Error::Element(format!(
                "{selector:?} is no select with an option of value {value:?}"
            ))),
            None => Err(Error::Element(format!("no element matches {selector:?}"))),
        }
    }

    /// Wait until an element matches `selector`, in whichever document the page shows (a document
    /// going away under the wait, [`Error::Moved`], is followed to the next one), until `until`.
    ///
    /// # Errors
    /// [`Error::Element`] when no element matched `selector` by `until`, or the page went to
    /// another document 20 times under the wait.
    pub async fn wait_for(&self, selector: &str, until: Instant) -> Result<()> {
        let script = appears(selector);
        for _ in 0..WAIT_FOR_DOCUMENTS {
            match tokio::time::timeout_at(until, self.in_world::<bool>(&script)).await {
                Ok(Ok(_)) => return Ok(()),
                // Followed to the next document.
                Ok(Err(Error::Moved(_))) => {}
                Ok(Err(err)) => return Err(err),
                Err(_) => break,
            }
        }
        Err(Error::Element(format!(
            "selector {selector:?} did not appear"
        )))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/input.rs"]
mod tests;
