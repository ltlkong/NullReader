//! What a read or write of the records fails with ([`Error`]).

/// What a read or write of the records fails with.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Postgres was not reached: no connection made or kept, none to be had from the pool.
    #[error("postgres was not reached")]
    Unreached(#[source] sqlx::Error),
    /// Postgres answered the query with an error: asking again would be refused again.
    #[error("postgres refused the query")]
    Refused(#[source] sqlx::Error),
    /// The query failed otherwise.
    #[error("a postgres query failed")]
    Failed(#[source] sqlx::Error),
}

impl Error {
    /// Whether Postgres was not reached ([`Error::Unreached`]): asked again later it may answer.
    pub fn is_unreached(&self) -> bool {
        matches!(self, Self::Unreached(_))
    }
}

impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::WorkerCrashed => Self::Unreached(err),
            sqlx::Error::Database(_) => Self::Refused(err),
            _ => Self::Failed(err),
        }
    }
}
