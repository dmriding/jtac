//! `jtac waive` (DESIGN.md sections 11.6 and 15.3): one signed lever node, scoped to a commit
//! or to a rule under a path with an expiry, kept locally until a verdict applies it. It signs
//! with `jtac.waivekey`, else the root's key, and refuses no key: under an agent session the
//! node records the marker, and where the default branch's `.jtac/signers` does not let the
//! key waive, a note says what `check` will do.

use std::fmt::Write;
use std::path::Path;

use jtac_checks::git::quoted;
use jtac_core::{
    Action, Body, Gate, GitOid, LeverBody, Node, Scope, Sha256Digest, SignedLever, Signer, Ts,
    clean_prefix,
};
use jtac_gate::Withheld;
use jtac_policy::policy_hash;
use jtac_sign::{Namespace, sign};
use jtac_store::Store;
use serde::Serialize;

use crate::cli::WaiveArgs;
use crate::lever::{InForce, Judged};
use crate::output::WithheldOut;
use crate::refuse::Refusal;
use crate::{Printed, agent, identity, policy, repo};

/// What `jtac waive` prints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WaiveOut {
    /// Output schema version.
    pub v: u32,
    /// The command.
    pub command: &'static str,
    /// The lever node id.
    pub lever: Sha256Digest,
    /// What it covers.
    pub scope: Scope,
    /// When it was written.
    pub ts: Ts,
    /// When it stops applying; absent for a commit waiver.
    pub expires: Option<Ts>,
    /// Who signed.
    pub signer: Signer,
    /// The agent-session marker it was written under, when one was set.
    pub agent: Option<String>,
    /// Whether `check` would count it now, under the default branch's `.jtac/signers`.
    pub counted: bool,
    /// Why not, when it would not.
    pub withheld: Option<WithheldOut>,
    /// Verbatim.
    pub reason: String,
}

/// Write, sign, keep, and say what was kept.
pub fn waive(a: &WaiveArgs, cwd: &Path) -> Result<Printed, Refusal> {
    let repo = repo::root(cwd).map_err(|e| Refusal::repository(&e))?;
    let format = repo::format(&repo).map_err(|e| Refusal::repository(&e))?;
    let head = repo::head(&repo).map_err(|e| Refusal::no_head(&e))?;
    let now = Ts::from_timestamp(jiff::Timestamp::now()).map_err(Refusal::internal)?;
    for (flag, value) in [
        ("--reason", Some(&a.reason)),
        ("--rule", a.rule.as_ref()),
        ("--path", a.path.as_ref()),
    ] {
        if value.is_some_and(|v| v.trim().is_empty() || v.chars().any(char::is_control)) {
            return Err(Refusal::waive_text(flag));
        }
    }
    if a.ci && (a.rule.is_some() || a.path.is_some() || a.expires.is_some()) {
        return Err(Refusal::ci_flags(a.rev.as_deref(), &a.reason));
    }
    let store = Store::open(&repo).map_err(Refusal::store)?;
    let (scope, tree, expires) = match (&a.rev, &a.rule, &a.path) {
        (Some(rev), None, None) => {
            if a.expires.is_some() {
                return Err(Refusal::commit_expires(rev, &a.reason));
            }
            let target = repo::peel(&repo, &format, rev).map_err(|_| Refusal::rev("waive", rev))?;
            if a.ci
                && store
                    .root(&target.commit)
                    .map_err(Refusal::store)?
                    .is_some()
            {
                return Err(Refusal::ci_root_stands(rev, &a.reason, &target.commit));
            }
            let scope = Scope::Commit {
                commit: target.commit,
                gate: a.ci.then_some(Gate::Ci),
            };
            (scope, target.tree, None)
        }
        (None, Some(rule), Some(path)) => {
            if !clean_prefix(path) {
                return Err(Refusal::waive_path(rule, path, &a.reason));
            }
            let scope = Scope::Rule {
                rule: rule.clone(),
                path: path.clone(),
            };
            let expires = expiry(now, a.expires.as_deref()).ok_or_else(|| {
                Refusal::waive_expires(rule, path, &a.reason, a.expires.as_deref())
            })?;
            (scope, head.tree, Some(expires?))
        }
        _ => return Err(Refusal::waive_scope()),
    };
    let loaded = policy::load(&repo, &head)?;
    let again = again(a);
    let id = identity::waiver(&repo, &again)?;
    let id = match id.hardware {
        true => (id.agent_only())
            .map_err(|e| Refusal::sign(&e, id.from, &again))?
            .ok_or_else(|| Refusal::waive_token_file(&id, &again))?,
        false => id,
    };
    let marker = agent::here();
    let node = Node {
        tree,
        policy: policy_hash(&loaded.policy).map_err(Refusal::internal)?,
        ts: now,
        body: Body::Lever(LeverBody {
            action: Action::Waive,
            signer: id.signer.clone(),
            reason: a.reason.clone(),
            scope: Some(scope.clone()),
            expires,
            agent: marker.map(str::to_owned),
        }),
    };
    let trust = InForce::read(&repo, &mut Vec::new())?;
    let bytes = node.canonical_bytes().map_err(Refusal::internal)?;
    let sig =
        sign(&id, Namespace::Lever, &bytes).map_err(|e| Refusal::sign(&e, id.from, &again))?;
    let signed = SignedLever { node, sig };
    let withheld = match trust.judge(&signed)? {
        Judged::Counted => None,
        Judged::Withheld(why) => Some(why),
        Judged::Invalid(what) => {
            return Err(Refusal::internal(format!(
                "the waiver it signed does not verify: {what}"
            )));
        }
    };
    let lever = (store.put_lever(&signed.node, &signed.sig)).map_err(Refusal::store)?;
    let out = WaiveOut {
        v: 1,
        command: "waive",
        lever,
        scope,
        ts: now,
        expires,
        signer: id.signer,
        agent: marker.map(str::to_owned),
        counted: withheld.is_none(),
        withheld: withheld.as_ref().map(|w| WithheldOut {
            code: w.code().to_owned(),
            why: w.why(),
        }),
        reason: a.reason.clone(),
    };
    let text = if a.json {
        crate::render::json(&out)?
    } else {
        render(&out, withheld.as_ref())
    };
    let path = store.lever_path(&lever);
    let shown = trust.shown.as_deref().unwrap_or_default();
    let notes: Vec<String> = (marker.map(|m| under_agent(m, &path)).into_iter())
        .chain(withheld.map(|w| not_counted(&w, shown, &path, &again)))
        .collect();
    let mut printed = Printed::verdict(text, true);
    printed.note = (!notes.is_empty()).then(|| notes.concat());
    Ok(printed)
}

/// This `jtac waive`, quoted to run again.
fn again(a: &WaiveArgs) -> String {
    let mut words = vec!["jtac waive".to_owned()];
    words.extend(a.rev.as_deref().map(|r| quoted(r, "<rev>")));
    words.extend(a.ci.then(|| "--ci".to_owned()));
    for (flag, value) in [
        ("--rule", &a.rule),
        ("--path", &a.path),
        ("--expires", &a.expires),
    ] {
        words.extend(
            value
                .as_deref()
                .map(|v| format!("{flag} {}", quoted(v, "<value>"))),
        );
    }
    words.push(format!("--reason {}", quoted(&a.reason, "<text>")));
    words.join(" ")
}

/// `now` plus `--expires`; `None` unless it is `Nd` with N in 1..=30.
fn expiry(now: Ts, given: Option<&str>) -> Option<Result<Ts, Refusal>> {
    let days: i64 = given
        .and_then(|g| g.strip_suffix('d'))
        .and_then(|n| n.parse().ok())
        .filter(|n| (1..=30).contains(n))?;
    let at = jiff::Timestamp::from_second(now.timestamp().as_second() + days * 86_400)
        .map_err(Refusal::internal);
    Some(at.and_then(|at| Ts::from_timestamp(at).map_err(Refusal::internal)))
}

fn render(o: &WaiveOut, withheld: Option<&Withheld>) -> String {
    let mut s = String::new();
    let (what, mut next) = match &o.scope {
        Scope::Commit { commit, gate: None } => (
            format!("commit {}", commit.hex()),
            format!(
                "run `jtac check` with {} checked out; its root reads declared off",
                short(commit)
            ),
        ),
        Scope::Commit {
            commit,
            gate: Some(Gate::Ci),
        } => (
            format!("ci gate on commit {}", commit.hex()),
            format!(
                "run `jtac check --push <remote>` with {} checked out; its root carries this, \
                 stays covered, and the CI gate reads declared off",
                short(commit)
            ),
        ),
        Scope::Rule { rule, path } => (
            format!("{rule} under {path}"),
            format!("run `jtac check`; a {rule} finding under `{path}` is covered until then"),
        ),
    };
    let _ = writeln!(s, "WAIVED {what}: lever {}", o.lever);
    let _ = writeln!(
        s,
        "  signer  {} {}",
        o.signer.principal, o.signer.fingerprint
    );
    let _ = writeln!(s, "  reason  {}", o.reason);
    match o.expires {
        Some(at) => {
            let _ = writeln!(s, "  expires {at}");
        }
        None => {
            let _ = writeln!(s, "  expires none (covers one commit)");
        }
    }
    if let (Some(w), Some(why)) = (&o.withheld, withheld) {
        let _ = writeln!(s, "  counts  no, at `check` and CI ({}: {})", w.code, w.why);
        next = format!("sign it with {}; the note below says how", advice(why).key);
    }
    if let Some(m) = &o.agent {
        let _ = writeln!(
            s,
            "  agent   written under an agent session ({m}); every reader flags it"
        );
    }
    let _ = writeln!(s, "  next    {next}");
    s
}

fn short(commit: &GitOid) -> String {
    commit.hex()[..12].to_owned()
}

/// What a withheld waiver's note says, by its reason: the rule, the key to sign with instead,
/// and why signing again as before does not clear it. Exhaustive, so a new reason is given
/// its own remedy or does not compile.
struct Advice {
    rule: &'static str,
    key: &'static str,
    who: &'static str,
    stuck: &'static str,
}

fn advice(why: &Withheld) -> Advice {
    match why {
        Withheld::NoPresence => Advice {
            rule: "A hardware key's waiver counts only with the token's user-presence flag, and \
                   a key made with `no-touch-required` signs with nobody at the token",
            key: "a hardware key that asks for a touch and that the default branch's \
                  `.jtac/signers` names for jtac-lever-v1",
            who: "a person at the token",
            stuck: "Signing again with this key does not clear it: none of its signatures carry \
                    the flag.",
        },
        Withheld::FlagsUnread => Advice {
            rule: "jtac reads a hardware key's presence flag itself and withholds a signature \
                   whose flags it cannot read, a certificate's among them",
            key: "the token's own key, not a certificate, on a line of its own that the default \
                  branch's `.jtac/signers` names for jtac-lever-v1",
            who: "a person at the token",
            stuck: "Signing again with a certificate does not clear it: its signature holds the \
                    certificate, not the key ssh-keygen names.",
        },
        Withheld::NotPermitted
        | Withheld::UnknownSigner
        | Withheld::RootUntrusted
        | Withheld::AfterUncovered(_) => Advice {
            rule: "A waiver counts only where the default branch names its key for \
                   `jtac-lever-v1`, so a key a session can use signs evidence and not overrides",
            key: "a key the default branch's `.jtac/signers` names for jtac-lever-v1",
            who: "a person holding an override key",
            stuck: "Adding this key to `.jtac/signers` on this branch does not clear it: the gate \
                    reads the file on {shown}.",
        },
    }
}

/// The stderr note for a waiver the gate will withhold; three parts by its reason, and it
/// decides nothing (decision 72).
fn not_counted(why: &Withheld, shown: &str, lever: &Path, again: &str) -> String {
    let a = advice(why);
    let stuck = a.stuck.replace("{shown}", shown);
    format!(
        "jtac: this waiver is kept, but `check` and the CI gate will not apply it ({}): {}, \
         under the `.jtac/signers` of {shown}.\n\
         {} (DESIGN.md section 15.3). This is a note, not a refusal: the waiver stays as a \
         record.\n\
         If {} meant it, remove this one and sign it again with {}: `rm {}`, then `git config \
         jtac.waivekey <that key's .pub file>`, then `{again}`. {stuck}\n",
        why.code(),
        why.why(),
        a.rule,
        a.who,
        a.key,
        quoted(&lever.to_string_lossy(), "FILE"),
    )
}

impl Refusal {
    /// The key `waive` would sign with is a hardware key named by a file without `.pub`.
    fn waive_token_file(id: &jtac_sign::Identity, again: &str) -> Self {
        let path = match &id.key {
            jtac_sign::KeyRef::File(p) => p.to_string_lossy().into_owned(),
            jtac_sign::KeyRef::Literal(l) => l.clone(),
        };
        let file = quoted(&path, "<key file>");
        crate::init::ask(
            format!(
                "`{}` names {file}, a hardware key's file that is not its `.pub`; `jtac waive` \
                 signs with a hardware key only through the agent.",
                id.from
            ),
            "From its file ssh-keygen asks for the touch on the stderr jtac captures, so the \
             holder sees a wait with no word, and reads a PIN from the stdin that carries the \
             waiver (DESIGN.md section 15.3, decision 73).",
            format!(
                "Run `ssh-add {file}`, then name its public half: `git config {from} {}` where \
                 that file exists, else `git config {from} 'key::<its line from ssh-add -L>'`; \
                 then `{again}`.",
                quoted(&format!("{path}.pub"), "<key file>.pub"),
                from = id.from,
            ),
        )
    }
}

/// The stderr note: what the marker means and how a person withdraws the waiver before a
/// verdict applies it. Three parts, as a refusal has, since a model may be the reader.
fn under_agent(marker: &str, sig: &Path) -> String {
    format!(
        "jtac: this waiver was written under an agent session ({marker}).\n\
         A waiver is a human lever; an agent pulling one is recorded in the lever node and \
         flagged by `status`, `check`, the push hook, `verify` and `audit`, not forbidden: one \
         account runs the person and the agent, so a lock here would be theatre.\n\
         If no person asked for it, withdraw it before a verdict applies it: `rm {}`.\n",
        quoted(&sig.to_string_lossy(), "FILE")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use jtac_core::GitOid;
    use jtac_gate::Uncovered;

    #[test]
    fn the_note_says_what_why_and_the_next_command_for_every_reason_with_its_own_remedy() {
        let first: GitOid = format!("sha1:{:040x}", 7).parse().unwrap();
        let listed = |w: &Withheld| match w {
            Withheld::RootUntrusted
            | Withheld::AfterUncovered(_)
            | Withheld::NotPermitted
            | Withheld::UnknownSigner
            | Withheld::NoPresence
            | Withheld::FlagsUnread => {}
        };
        let every = [
            Withheld::RootUntrusted,
            Withheld::AfterUncovered(Uncovered { count: 1, first }),
            Withheld::NotPermitted,
            Withheld::UnknownSigner,
            Withheld::NoPresence,
            Withheld::FlagsUnread,
        ];
        let again = "jtac waive HEAD --reason mine";
        for why in every {
            listed(&why);
            let note = not_counted(&why, "origin/main", Path::new("/w/lever.sig"), again);
            let lines: Vec<&str> = note.lines().collect();
            assert_eq!(lines.len(), 3, "{note}");
            assert!(
                lines[0].contains(&format!("({}): {}", why.code(), why.why())),
                "{note}"
            );
            assert!(lines[1].contains("(DESIGN.md section 15.3)"), "{note}");
            assert!(lines[2].contains("`rm /w/lever.sig`"), "{note}");
            assert!(lines[2].contains(&format!("then `{again}`. ")), "{note}");
            let presence = matches!(why, Withheld::NoPresence | Withheld::FlagsUnread);
            assert_eq!(lines[1].contains("jtac-lever-v1"), !presence, "{note}");
            assert!(
                lines[2].contains("`.jtac/signers` names for jtac-lever-v1"),
                "{note}"
            );
            assert_eq!(
                lines[2].contains("hardware key that asks for a touch"),
                why == Withheld::NoPresence,
                "{note}"
            );
            assert_eq!(
                lines[2].contains("not a certificate"),
                why == Withheld::FlagsUnread,
                "{note}"
            );
            assert!(!note.contains("{shown}"), "{note}");
        }
    }
}
