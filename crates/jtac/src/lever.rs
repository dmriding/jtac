//! The stored waivers a local verdict may apply (DESIGN.md sections 11.6 and 15.3): each
//! one's signature must hold over its node in `jtac-lever-v1`, or the writer would sign a
//! root carrying a waiver nobody signed, and the one judgement must count its signer under
//! the `.jtac/signers` of the default branch tip, whatever commit is judged, so `--base` and
//! a branch's age move no answer. No file there, or no default branch named, is no trust in
//! force: every waiver whose signature holds is offered, as before roles.

use std::path::Path;

use jtac_core::{Body, GitOid, SignedLever, Ts, Waivable, expired, scope_at};
use jtac_gate::{WaiverFact, WaiverTrust, Withheld};
use jtac_sign::{Namespace, Verified};
use jtac_store::Store;

use crate::coverage;
use crate::output::WaiverOut;
use crate::refuse::Refusal;
use crate::repo;
use crate::trust::Signers;

/// The stored waivers, judged.
#[derive(Default)]
pub struct Stored {
    /// Offered to the verdict.
    pub counted: Vec<SignedLever>,
    /// Applied nowhere, with why.
    pub withheld: Vec<(SignedLever, Withheld)>,
    /// The clone names no default branch, so no signer was judged: the caller prints the
    /// note section 10.3 prints (`check::default_note`).
    pub unnamed: bool,
}

impl Stored {
    /// The withheld waivers that would apply to `commit` at `now`, as shown.
    pub fn shown(&self, commit: &GitOid, now: Ts) -> Vec<WaiverOut> {
        (self.withheld.iter())
            .filter(|(l, _)| scope_at(&l.node, commit, Waivable::Tip, now).is_ok())
            .filter_map(|(l, w)| WaiverOut::judged(l, Err(w)))
            .collect()
    }
}

/// Every unexpired stored waiver, judged; one whose signature does not hold is a note and
/// neither list. An expired one is skipped before any signature check.
pub fn judged(
    repo: &Path,
    store: &Store,
    now: Ts,
    notes: &mut Vec<String>,
) -> Result<Stored, Refusal> {
    let live = |l: &SignedLever| !matches!(&l.node.body, Body::Lever(b) if expired(b, now));
    let stored: Vec<SignedLever> = (store.levers().map_err(Refusal::store)?.into_iter())
        .filter(live)
        .collect();
    let mut out = Stored::default();
    if stored.is_empty() {
        return Ok(out);
    }
    let signers = in_force(repo, notes, &mut out.unnamed)?;
    let trust = signers
        .as_ref()
        .map_or(jtac_sign::Trust::None, Signers::as_sign);
    let tool = coverage::verifier(repo)?;
    for lever in stored {
        let Body::Lever(body) = &lever.node.body else {
            continue;
        };
        let bytes = lever.node.canonical_bytes().map_err(Refusal::internal)?;
        let verified = jtac_sign::verify(
            &tool,
            trust,
            &body.signer,
            Namespace::Lever,
            lever.node.ts,
            &bytes,
            &lever.sig,
        )
        .map_err(|e| Refusal::lever_verifier(&e))?;
        let signer = match verified {
            Verified::Invalid { what } => {
                let id = lever.node.id().map_err(Refusal::internal)?;
                notes.push(format!(
                    "waiver {id} is not applied: its signature does not hold ({what}); remove \
                     `{}` and write it again with `jtac waive`",
                    store.lever_path(&id).display()
                ));
                continue;
            }
            _ if signers.is_none() => {
                out.counted.push(lever);
                continue;
            }
            Verified::Trusted => WaiverTrust::Trusted,
            Verified::Unknown { confined, .. } => WaiverTrust::refused(confined),
        };
        let fact = WaiverFact {
            root_trusted: true,
            signer,
            after: None,
        };
        match jtac_gate::waiver(&fact) {
            Ok(()) => out.counted.push(lever),
            Err(why) => out.withheld.push((lever, why)),
        }
    }
    Ok(out)
}

/// The default branch tip's `.jtac/signers`; `None` where no trust is in force, with a note
/// when that tip holds no file, or `unnamed` set when the clone names no default branch.
fn in_force(
    repo: &Path,
    notes: &mut Vec<String>,
    unnamed: &mut bool,
) -> Result<Option<Signers>, Refusal> {
    let format = repo::format(repo).map_err(|e| Refusal::repository(&e))?;
    let Some((tip, shown)) =
        repo::default_tip(repo, &format).map_err(|e| Refusal::repository(&e))?
    else {
        *unnamed = true;
        return Ok(None);
    };
    match Signers::at(repo, &tip, &shown)? {
        signers @ Signers::Tree { .. } => Ok(Some(signers)),
        _ => {
            notes.push(format!(
                "every stored waiver whose signature holds is offered with its signer unjudged: \
                 {shown} holds no `.jtac/signers`, so no trust is in force"
            ));
            Ok(None)
        }
    }
}
