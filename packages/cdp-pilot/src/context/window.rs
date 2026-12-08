//! The window a page is opened in ([`super::Context::new_window`]).

use chromey::cdp::browser_protocol::target::CreateTargetParams;

/// A page's window on its screen, in CSS pixels: its outer size and, when given, where its top left
/// corner is.
///
/// # Examples
///
/// ```
/// use cdp_pilot::Window;
///
/// // 1366 by 768, where the browser puts it.
/// let anywhere = Window::sized(1366, 768);
/// // 1611 by 934, its top left corner 137 px from the screen's left and 61 px from its top.
/// let placed = Window::sized(1611, 934).at(137, 61);
/// assert_ne!(anywhere, placed);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Its outer width.
    pub width: u32,
    /// Its outer height.
    pub height: u32,
    /// Its top left corner from the screen's: left, top. None: where the browser puts it.
    pub at: Option<(u32, u32)>,
}

impl Window {
    /// A window `width` by `height`, where the browser puts it.
    pub fn sized(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            at: None,
        }
    }

    /// This window with its top left corner at `left`, `top` from the screen's.
    #[must_use]
    pub fn at(self, left: u32, top: u32) -> Self {
        Self {
            at: Some((left, top)),
            ..self
        }
    }

    /// `target` made in a window of its own with these bounds (`newWindow`, `width`, `height` and,
    /// when placed, `left` and `top`).
    pub(crate) fn bound(self, target: &mut CreateTargetParams) {
        target.new_window = Some(true);
        target.width = Some(self.width.into());
        target.height = Some(self.height.into());
        if let Some((left, top)) = self.at {
            target.left = Some(left.into());
            target.top = Some(top.into());
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/context/window.rs"]
mod tests;
