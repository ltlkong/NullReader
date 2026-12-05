use tokio_util::sync::CancellationToken;

use super::ParseError;

/// What tells a converter to stop: told once nothing waits for its document any more.
#[derive(Clone, Debug)]
pub struct Stop(CancellationToken);

impl Stop {
    /// Told when `token` is cancelled.
    pub fn new(token: CancellationToken) -> Self {
        Self(token)
    }

    /// Whether it is told.
    pub fn told(&self) -> bool {
        self.0.is_cancelled()
    }

    /// [`ParseError::Canceled`] once it is told.
    ///
    /// # Errors
    /// [`ParseError::Canceled`] once it is told: nothing waits for the document any more.
    pub fn check(&self) -> Result<(), ParseError> {
        if self.told() {
            Err(ParseError::Canceled)
        } else {
            Ok(())
        }
    }
}
