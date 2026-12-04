//! The stored waivers a local verdict may apply (DESIGN.md sections 11.6 and 15.3): each
//! one's signature must hold over its node in `jtac-lever-v1`, or the writer would sign a
//! root carrying a waiver nobody signed, and the one judgement must count its signer under
//! the `.jtac/signers` of the default branch tip, whatever commit is judged, so `--base` and
//! a branch's age move no answer. No file there, or no default branch named, is no trust in
//! force: every waiver whose signature holds is offered, as before roles.

use std::path::Path;

use jtac_core::{Body, GitOid, SignedLever, Ts, Waivable, expired, scope_at};
use jtac_gate::{WaiverFact, WaiverTrust, Withheld};
use jtac_sign::{Namespace, Tool, Verified};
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
    let live = |l: &SignedLever| matches!(&l.node.body, Body::Lever(b) if !expired(b, now));
    let stored: Vec<SignedLever> = (store.levers().map_err(Refusal::store)?.into_iter())
        .filter(live)
        .collect();
    let mut out = Stored::default();
    if stored.is_empty() {
        return Ok(out);
    }
    let trust = InForce::read(repo, notes)?;
    out.unnamed = trust.unnamed;
    for lever in stored {
        match trust.judge(&lever)? {
            Judged::Counted => out.counted.push(lever),
            Judged::Withheld(why) => out.withheld.push((lever, why)),
            Judged::Invalid(what) => {
                let id = lever.node.id().map_err(Refusal::internal)?;
                notes.push(format!(
                    "waiver {id} is not applied: its signature does not hold ({what}); remove \
                     `{}` and write it again with `jtac waive`",
                    store.lever_path(&id).display()
                ));
            }
        }
    }
    Ok(out)
}

/// One waiver under the trust in force.
pub enum Judged {
    /// Offered to the verdict.
    Counted,
    /// Applied nowhere.
    Withheld(Withheld),
    /// Its signature does not hold over its node.
    Invalid(String),
}

/// The default branch tip's `.jtac/signers` and the verifier: the one local judgement,
/// `check`'s, `status`'s and `waive`'s note's.
pub struct InForce {
    signers: Option<Signers>,
    tool: Tool,
    /// The clone names no default branch, so no signer is judged.
    pub unnamed: bool,
    /// The default branch as shown, `origin/main`, where one is named.
    pub shown: Option<String>,
}

impl InForce {
    /// Read the file; `signers` is `None` where no trust is in force, with a note when the
    /// tip holds no file.
    pub fn read(repo: &Path, notes: &mut Vec<String>) -> Result<Self, Refusal> {
        let format = repo::format(repo).map_err(|e| Refusal::repository(&e))?;
        let tool = coverage::verifier(repo)?;
        let Some((tip, shown)) =
            repo::default_tip(repo, &format).map_err(|e| Refusal::repository(&e))?
        else {
            return Ok(Self {
                signers: None,
                tool,
                unnamed: true,
                shown: None,
            });
        };
        let signers = match Signers::at(repo, &tip, &shown)? {
            signers @ Signers::Tree { .. } => Some(signers),
            _ => {
                notes.push(format!(
                    "every stored waiver whose signature holds is offered with its signer \
                     unjudged: {shown} holds no `.jtac/signers`, so no trust is in force"
                ));
                None
            }
        };
        Ok(Self {
            signers,
            tool,
            unnamed: false,
            shown: Some(shown),
        })
    }

    /// The waiver's signature over its node, then the one judgement of its signer.
    pub fn judge(&self, lever: &SignedLever) -> Result<Judged, Refusal> {
        let Body::Lever(body) = &lever.node.body else {
            return Ok(Judged::Invalid("not a lever node".to_owned()));
        };
        let trust = (self.signers.as_ref()).map_or(jtac_sign::Trust::None, Signers::as_sign);
        let bytes = lever.node.canonical_bytes().map_err(Refusal::internal)?;
        let verified = jtac_sign::verify(
            &self.tool,
            trust,
            &body.signer,
            Namespace::Lever,
            lever.node.ts,
            &bytes,
            &lever.sig,
        )
        .map_err(|e| Refusal::lever_verifier(&e))?;
        let signer = match verified {
            Verified::Invalid { what } => return Ok(Judged::Invalid(what)),
            _ if self.signers.is_none() => return Ok(Judged::Counted),
            Verified::Trusted { presence } => WaiverTrust::Trusted(presence),
            Verified::Unknown { confined, .. } => WaiverTrust::refused(confined),
        };
        let fact = WaiverFact {
            root_trusted: true,
            signer,
            after: None,
        };
        Ok(jtac_gate::waiver(&fact).map_or_else(Judged::Withheld, |()| Judged::Counted))
    }
}
