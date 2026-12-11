//! The decision function for git operations ([DESIGN.md] section 11.3), the coverage state
//! of a range of commits (section 9.5), the release verdict (section 16.3), whether a reader
//! counts a waiver (section 15.3) and the shell command classifier (section 11.4).
//! Pure: reads no disk, runs no process.
//!
//! [DESIGN.md]: https://github.com/dmriding/jtac/blob/main/DESIGN.md

pub mod advise;
pub mod audit;
pub mod cigate;
pub mod classify;
pub mod push;
pub mod release;
mod shell;
pub mod solo;
pub mod waiver;

pub use advise::note;
pub use audit::{CommitFact, PolicyKind, Reading, RootFact, Row, Trust, Via, rows};
pub use cigate::{Ci, RecordFact};
pub use classify::bypasses;
pub use push::{Coverage, Decision, History, Pass, RefUpdate, Refuse, decide, exempt, settled};
pub use release::{ReleaseFact, ReleaseVerdict, release};
pub use waiver::{Uncovered, WaiverFact, WaiverTrust, Withheld, waiver};
