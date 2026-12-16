//! What the clone's own gate refuses to answer, in three parts (DESIGN.md section 12).

use std::path::Path;

use jtac_checks::git::quoted;
use jtac_gate::Refuse;
use jtac_policy::PolicyError;

use crate::output::plain;
use crate::refuse::Refusal;
use crate::repo::{Head, Unnamed};
use crate::update::Ref;

const ITS_OWN: &str = "No commit holds a policy here, so this clone is judged by its own file; \
                       one that cannot be read is no gate, and a push with no gate must not \
                       look like one that passed.";

fn at(path: &Path) -> String {
    plain(&path.to_string_lossy().replace('\\', "/"))
}

/// The clone's policy file is there and cannot be read.
pub fn unreadable(path: &Path, err: &std::io::Error) -> Refusal {
    Refusal::new(
        format!("{}: {err}.", at(path)),
        ITS_OWN,
        format!("Make {} a readable UTF-8 file, or delete it.", at(path)),
    )
}

/// The clone's policy does not read.
pub fn policy(path: &Path, err: &PolicyError) -> Refusal {
    let [what, why, how] = err.parts_in(&at(path));
    Refusal::new(what, why, format!("{how}, then run the command again."))
}

/// The ledger cannot be read, or a line cannot be added to it.
pub fn ledger(path: &Path, err: &std::io::Error) -> Refusal {
    Refusal::new(
        format!("{}: {err}.", at(path)),
        "The ledger is where a reason is kept and what `jtac ledger` counts.",
        format!(
            "Make {} a file you can read and write, then run the command again.",
            at(path)
        ),
    )
}

/// `jtac because` with nothing said.
pub fn no_reason() -> Refusal {
    Refusal::new(
        "the reason is blank.",
        "It is what a reader of the change is told, so it has to say something.",
        "Run `jtac because \"<reason>\"` with one sentence that says why the change does this.",
    )
}

/// An agent saying a string is no credential.
pub fn a_persons(at: &str, marker: &str) -> Refusal {
    Refusal::fence(
        format!(
            "`jtac because --secret` is for a person, and this is an agent session (`{marker}` is set)."
        ),
        "Whether a string opens something is known to whoever it belongs to, and a key cannot \
         be taken back once it is pushed.",
        format!(
            "Ask them to run `jtac because --secret {} \"<reason>\"` in a terminal of their own, \
             or take the string out.",
            quoted(at, "<commit>:<path>:<line>")
        ),
    )
}

/// `--secret` names no string found there.
pub fn no_secret(at: &str) -> Refusal {
    Refusal::new(
        format!("no secret was found at `{}`.", plain(at)),
        "A reason is kept for one string, so it has to name one that was found, in the commit \
         that adds it: a later commit can put another on the same line.",
        "Copy the place from what stopped the push: `jtac because --secret \
         <commit>:<path>:<line> \"<reason>\"`, or `<path>:<line>` for a line not committed.",
    )
}

/// A command of the clone's own gate where it has none.
pub fn not_own(command: &str) -> Refusal {
    Refusal::new(
        format!("`jtac {command}` is for a clone with a gate of its own, and this is not one."),
        "It keeps its record beside the clone's policy. Where a commit holds the policy, a \
         reason is a signed waiver and the record is the signed roots.",
        "Run `jtac waive --rule <rule> --path <path> --expires <days> --reason \"<reason>\"` \
         for a reason, or `jtac audit <range>` for the record.",
    )
}

/// git cannot name everything on disk.
pub fn unnamed(err: &jtac_store::StoreError) -> Refusal {
    Refusal::new(
        format!("git cannot read every file here: {err}."),
        "A check's result stands for the files it read, so each of them needs a name.",
        "Make the file git names one it can read, or list it in `.git/info/exclude`, which \
         keeps that to this clone; then run the command again.",
    )
}

/// The clone does not say what origin's default branch is.
pub fn no_default(unnamed: &Unnamed) -> Refusal {
    Refusal::new(
        "jtac cannot tell what this change is.",
        "A push is judged on what it adds to origin's default branch. With no such branch to \
         measure from, every file would count as changed, or none would.",
        format!(
            "{}.",
            crate::check::default_note(unnamed, "so there is nothing to measure from")
        ),
    )
}

/// A `check` flag that means nothing here.
pub fn flag(flag: &str) -> Refusal {
    Refusal::new(
        format!("`{flag}` does nothing under this clone's own policy."),
        "It belongs to the gate that writes signed roots. Here a check runs on what is on \
         disk, measured from origin's default branch, and nothing is sent.",
        "Run `jtac check`, or `jtac check <id>` for one check.",
    )
}

/// `jtac check <id>` names no check of the policy.
pub fn unknown<'a>(id: &str, known: impl Iterator<Item = &'a String>) -> Refusal {
    let known: Vec<&str> = known.map(String::as_str).collect();
    Refusal::new(
        format!("the policy names no check `{}`.", plain(id)),
        "A run of a check nobody wrote down proves nothing a push needs.",
        match known.is_empty() {
            true => "Write one in the policy: it names none yet.".to_owned(),
            false => format!("Run `jtac check` with one of: {}.", known.join(", ")),
        },
    )
}

/// A push of jtac's own refs from a clone that has kept jtac to itself.
pub fn own_ref(remote_ref: &str) -> Refusal {
    Refusal::new(
        format!("`{}` is jtac's own ref.", plain(remote_ref)),
        "This clone keeps jtac to itself: no commit holds its policy, so nothing of jtac's \
         belongs on the remote.",
        "Push the branches you mean by name, `git push origin <branch>`.",
    )
}

/// A ref the clone's own fence stops; `policy` is the file that sets it.
pub fn fence(why: &Refuse, tip: Option<&Head>, r: &Ref, policy: &Path) -> Refusal {
    let name = quoted(r.remote_ref, "<ref>");
    let remote = r
        .remote
        .map_or("<remote>".to_owned(), |n| quoted(n, "<remote>"));
    let old = r.old.map(|o| o.hex()).unwrap_or_default();
    let tip = tip.map(|t| t.commit.hex()).unwrap_or_default();
    let clears = format!("What clears it is `[fences]` in {}.", at(policy));
    const SHARED: &str = "Others have pulled a protected branch, so its history is added to and \
                          never taken back.";
    match why {
        Refuse::Unknown | Refuse::Absent => Refusal::new(
            format!("`{name}`: the remote's tip {old} is not in this clone."),
            "Whether this push throws away a commit cannot be told against one this clone has \
             never seen.",
            format!("Run `git fetch {remote} {name}`, then push again."),
        ),
        Refuse::Delete => Refusal::fence(
            format!("`{name}`: this push deletes a protected branch at {old}."),
            SHARED,
            clears,
        ),
        Refuse::Rewind => Refusal::fence(
            format!("`{name}`: this push takes back {old}, which {tip} does not hold."),
            SHARED,
            format!(
                "Push the work to a branch of its own: `git push {remote} {}`. {clears}",
                quoted(&format!("{tip}:{}-rework", r.remote_ref), "<tip>:<branch>")
            ),
        ),
    }
}

/// `jtac check --before` where origin holds none of this history.
pub fn no_main() -> Refusal {
    Refusal::new(
        "there is no commit of origin's default branch to run a check on: origin holds none of \
         this history.",
        "A check run on main says whether it fails without the change; here all of it is the \
         change.",
        "Fix what `jtac check` reports. Once origin's default branch holds a commit of this \
         history, `jtac check --before <id>` has one to run on.",
    )
}

/// The path for main's work tree holds something jtac did not make.
pub fn not_side(path: &Path) -> Refusal {
    Refusal::new(
        format!(
            "{} is there, and is no work tree jtac made for this clone.",
            at(path)
        ),
        "jtac resets and cleans the tree it runs main in, so it only takes one it made.",
        format!(
            "Move {} aside, or name another path: `git config jtac.beforetree <dir>`; then \
             `jtac check --before` again.",
            at(path)
        ),
    )
}

/// git would not add main's work tree at `path`.
pub fn side_taken(path: &Path, why: &str) -> Refusal {
    let shown = path.to_string_lossy().replace('\\', "/");
    Refusal::new(
        format!("{} could not be made main's work tree: {why}.", at(path)),
        "A work tree git already knows of may hold someone's work, so jtac takes over none.",
        format!(
            "If jtac made it and it holds nothing of yours, `git worktree remove --force {}`; \
             else name another path: `git config jtac.beforetree <dir>`. Then `jtac check \
             --before` again.",
            quoted(&shown, "<dir>")
        ),
    )
}

/// Another `jtac check --before` of this clone holds main's work tree.
pub fn busy() -> Refusal {
    Refusal::new(
        "another `jtac check --before` of this clone is running checks on main.",
        "Every work tree of a clone runs main in one tree, and a reset or clean under a running \
         check would be kept as main's failure.",
        "Run `jtac check --before` again once that one ends. Deleting the lock file ends \
         nothing: the lock lasts as long as that run, and a new file only lets the two collide.",
    )
}

/// The install did not leave main's work tree ready for a check.
pub fn side_install(run: &str, side: &Path, why: &str) -> Refusal {
    Refusal::new(
        format!(
            "main's tree is not ready for a check: `{}` in {} {why}.",
            plain(run),
            at(side)
        ),
        "A check run on main without its install fails for want of it, and that failure would \
         be taken for main's.",
        format!(
            "Run `{}` in {} to see why and fix it, or fix `[install]` in this clone's policy; \
             then `jtac check --before` again.",
            plain(run),
            at(side)
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_refusal_has_three_parts_and_ends_in_a_next_step() {
        let path = Path::new("/workspace/example-app/.git/jtac/policy.toml");
        let bad = jtac_policy::parse("version = 1\nnope = 1\n").unwrap_err();
        let ids = ["web".to_owned(), "api".to_owned()];
        let none: [String; 0] = [];
        let r = Ref {
            remote: Some("origin"),
            url: None,
            remote_ref: "refs/heads/main",
            old: None,
        };
        let fences = [Refuse::Unknown, Refuse::Delete, Refuse::Rewind];
        let fences = fences.map(|why| fence(&why, None, &r, path));
        let rows = [
            unreadable(path, &std::io::ErrorKind::PermissionDenied.into()),
            policy(path, &bad),
            unnamed(&jtac_store::StoreError::Output {
                what: "nothing".into(),
            }),
            ledger(path, &std::io::ErrorKind::PermissionDenied.into()),
            no_reason(),
            no_secret("a.py:1"),
            no_secret("0123456789ab:a.py:1"),
            a_persons("a.py:1", "CLAUDECODE"),
            not_own("because"),
            no_main(),
            not_side(path),
            side_taken(path, "it is registered"),
            busy(),
            side_install("npm ci", path, "exited 1"),
            no_default(&Unnamed::Head),
            no_default(&Unnamed::Narrow),
            no_default(&Unnamed::Remote(None)),
            flag("--preview"),
            unknown("wbe", ids.iter()),
            unknown("wbe", none.iter()),
            own_ref("refs/jtac/roots/ab/abc"),
        ];
        for r in rows.iter().chain(&fences) {
            for part in [&r.what, &r.why, &r.how] {
                assert!(!part.trim().is_empty(), "{r:?}");
            }
            assert_eq!(r.code, 2, "{r:?}");
            assert!(r.how.ends_with('.'), "{r:?}");
        }
        let r = policy(path, &bad);
        assert!(r.text().contains(".git/jtac/policy.toml"), "{}", r.text());
        assert!(!r.text().contains("commit"), "{}", r.text());
    }
}
