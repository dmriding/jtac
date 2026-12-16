//! Check runner: spawn a policy check, cap its output, kill it on time, mark cache hits
//! ([DESIGN.md] sections 11.1 and 8.1), and the diff-integrity rules under `diff` (section 10.3).
//! Impure: gathers facts and decides nothing.
//!
//! [DESIGN.md]: https://github.com/dmriding/jtac/blob/main/DESIGN.md

mod cache;
mod cached;
pub mod diff;
mod env;
mod files;
mod proof;
mod run;
mod spec;
mod version;

pub use cache::{Cache, CacheError, CacheKey, Entry, MemoryCache, disprove, lookup, store};
pub use cached::{Checked, run_cached};
pub use diff::{batch, git};
pub use env::{allowed, scrub};
pub use files::{Files, files};
pub use proof::{Proof, ProofKey, absent};
pub use run::{
    CAPTURE_CAP, Context, NESTED_VAR, Ran, output_reaped, run, run_reaped, tool_version,
};
pub use spec::{Spec, specs};
pub use version::{PROBE_TIMEOUT, VERSION_CAP, first_line, probe_argv};
