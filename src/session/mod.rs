//! Session coordination — provider + tools turn loop.
//!
//! Session: send() -> stream -> tool execution -> append results -> repeat.
//! ToolDispatcher: execute skills via registry.
//! Persistence: SavedSession, serialize/deserialize.
//! Storage: SessionManager for named sessions.

pub mod dispatcher;
pub mod persistence;
pub mod session;
pub mod storage;

pub use dispatcher::ToolDispatcher;
pub use persistence::{SavedSession, serialize_session, deserialize_session};
pub use session::{Session, SendResult, SessionCallback, NoopCallback};
pub use storage::SessionManager;
