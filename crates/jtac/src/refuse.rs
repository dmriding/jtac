//! What the CLI refuses and how it says so: what, why, how (DESIGN.md section 12), on stderr
//! with exit 2, or 3 while the forge still runs a result the command waits for (`not_yet`).
//! A refusal is never a verdict: the gate could not answer. Every refusal here is a
//! negotiation; the hooks build the fences with `fence`.

use jtac_checks::diff::git::{GitError, quoted};
use jtac_policy::{POLICY_PATH, PolicyError};
use jtac_sign::TRUST_CAP;
use serde::Serialize;

use crate::repo::RepoError;
use crate::trust::TRUST_PATH;

/// The three parts, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refusal {
    /// `negotiation`: there is a path to yes, and `how` is it.
    pub kind: &'static str,
    /// What happened or was refused.
    pub what: String,
    /// Why the rule exists.
    pub why: String,
    /// The exact next command.
    pub how: String,
    /// The exit code: 2, or 3 for `not_yet`.
    #[serde(skip)]
    pub code: u8,
}

const FAIL_CLOSED: &str = "A gate that cannot read the repository refuses rather than passes: \
                           a check that did not run must never look like one that passed.";

impl Refusal {
    pub(crate) fn new(
        what: impl Into<String>,
        why: impl Into<String>,
        how: impl Into<String>,
    ) -> Self {
        Self {
            kind: "negotiation",
            what: what.into(),
            why: why.into(),
            how: how.into(),
            code: 2,
        }
    }

    /// The same refusal under exit 3: nothing is wrong but the time, so an adapter waits
    /// for the forge and runs the command again where every other refusal fails its job.
    #[must_use]
    pub fn not_yet(self) -> Self {
        Self { code: 3, ..self }
    }

    /// A fence: no command clears it from here. `how` says what would, elsewhere.
    pub fn fence(what: impl Into<String>, why: impl Into<String>, how: impl Into<String>) -> Self {
        Self {
            kind: "fence",
            ..Self::new(what, why, how)
        }
    }

    /// A command a later release ships.
    pub fn not_built(command: &str) -> Self {
        Self::new(
            format!("`{command}` is not a command in this release."),
            format!(
                "jtac {} ships `init`, `check`, `ci`, `status`, `why`, `verify`, `replay`, `audit`, \
                 `show`, `waive`, `release`, `bench`, `backtest`, `because`, `ledger`, and \
                 `hook`; exiting zero on \
                 anything else would let a hook treat \"not built\" as \"passed\".",
                env!("CARGO_PKG_VERSION")
            ),
            "Run `jtac check` for a verdict, `jtac check --preview` for one that writes \
             nothing, or `jtac --help`.",
        )
    }

    /// The directory is not inside a git work tree, or git could not answer.
    pub fn repository(err: &RepoError) -> Self {
        let how = match err {
            RepoError::Git(GitError::Spawn { .. }) => {
                "Install git and put it on PATH, then run `jtac check` again.".to_owned()
            }
            RepoError::NotAFile { path } => {
                format!("Make `{path}` a regular file, commit, and run `jtac check` again.")
            }
            RepoError::Shallow { .. } => {
                "Run `git fetch --unshallow` (or `git fetch --deepen=1` for one more commit), \
                 then `jtac check` again; do not pass `--base HEAD` to skip the \
                 history, that judges nothing."
                    .to_owned()
            }
            RepoError::Missing { id, .. } => format!(
                "Run `git fetch origin {id}`, or name the remote this partial clone was made \
                 from, then the same jtac command again; jtac fetches no object itself."
            ),
            _ => "Run `git status` here; once git answers, run `jtac check` again.".to_owned(),
        };
        Self::new(err.to_string(), FAIL_CLOSED, how)
    }

    /// HEAD could not be read: no commit yet, or not a commit.
    pub fn no_head(err: &RepoError) -> Self {
        Self::new(
            err.to_string(),
            "The gate judges a commit and its tree; before the first commit there is nothing \
             to judge, and preview never invents a tree for uncommitted files.",
            "Make a commit on this branch, then run `jtac check` again.",
        )
    }

    /// `--base` named something git could not resolve or share history with HEAD.
    pub fn base(rev: &str, err: &RepoError) -> Self {
        let rev = quoted(rev, "REV");
        Self::new(
            format!("`--base {rev}`: {err}"),
            "The diff-integrity rules read the commits between the base and HEAD, so the base \
             must be a commit that shares history with HEAD.",
            "Run `jtac check --base HEAD~1` to judge the last commit, or name a \
             branch this one forked from; `--base HEAD` judges the last commit too, never \
             nothing.",
        )
    }

    /// `--from` names HEAD itself: the forge made no commit of its own (a fast-forward).
    pub fn from_self(from: &str, base: &str) -> Self {
        let (from, base) = (quoted(from, "<head>"), quoted(base, "<old tip>"));
        Self::new(
            format!(
                "`--from {from}` is HEAD itself: the forge made no commit for this merge, and a \
                 root with `from` stands for a head other than its tip."
            ),
            "A merge root records what the pull request's head had beside CI's verdict of what \
             the merge added; a tip that is the head keeps its developer root (decision 33) and \
             gets no CI root, so a fast-forwarding forge has developer evidence and CI's verdict, \
             never a merge root.",
            format!(
                "Run `jtac ci --base {base}` on the tip instead; it writes nothing. Do not write \
                 a root over the head's own."
            ),
        )
    }

    /// `--base` is not on HEAD's first-parent line: a rewind, another line, or the head's own
    /// history.
    pub fn from_base(base: &str, head: &str, from: &str) -> Self {
        let (base, from) = (quoted(base, "<old tip>"), quoted(from, "<head>"));
        Self::new(
            format!("`--base {base}` is not on the first-parent line of HEAD ({head})."),
            "The merge root's rules diff from the branch's old tip to the tip, what the push \
             added, and a merge, a squash and a rebase all leave that old tip on the tip's \
             first-parent line; a base off it is the pull request's own side, a rewind or \
             another line, and a merge root over any of those would sign over what it did not \
             judge.",
            format!(
                "Pass the old tip the forge reported for this push: `jtac check --from {from} \
                 --base <old tip>`; a rewind gets no CI root, and `jtac ci --base <old tip>` \
                 still judges it."
            ),
        )
    }

    /// `--from` is reachable from `--base`: the head is already on the branch.
    pub fn from_behind(from: &str, base: &str) -> Self {
        let (from, base) = (quoted(from, "<head>"), quoted(base, "<old tip>"));
        Self::new(
            format!(
                "`--from {from}` is reachable from `--base {base}`: that head is already on the \
                 branch, and no pull request has that shape."
            ),
            "A merge root stands for what the pull request added above the old tip; a head \
             behind it added nothing, and recording it in `from` would let a stale head stand as \
             the merge's evidence while the real head is never recorded, since the tip's root \
             stands once written.",
            format!(
                "Pass the pull request's head commit: `jtac check --from <head> --base {base}`."
            ),
        )
    }

    /// `--from` and `--base` share no history.
    pub fn from_unrelated(from: &str, base: &str) -> Self {
        let (from, base) = (quoted(from, "<head>"), quoted(base, "<old tip>"));
        Self::new(
            format!("`--from {from}` and `--base {base}` share no history."),
            "The head's chain is walked down to its merge base with the old tip for the waivers \
             it offers, and the pull request's commits are that range; with no merge base there \
             is no pull request here.",
            format!(
                "Check that `--from` is the pull request's head and `--base` the branch's old \
                 tip: `git merge-base {from} {base}` must name a commit."
            ),
        )
    }

    /// The head's tree could not be checked out for its checks.
    pub fn worktree(err: &str, from: &str, base: &str) -> Self {
        let from = quoted(from, "<head>");
        let base = quoted(base, "<old tip>");
        Self::new(
            format!("the head's tree could not be checked out for its checks: {err}."),
            "The head's checks run again on its own tree, since the pull request job's result \
             is not durable and a root may arrive after it ran; without them there is nothing \
             to compare the head's root with.",
            format!(
                "Run `git worktree prune`, make sure the store under `.git/jtac/` is writable, \
                 then run `jtac check --from {from} --base {base}` again."
            ),
        )
    }

    /// `jtac check` is running inside a policy check.
    pub fn nested() -> Self {
        Self::new(
            format!(
                "`jtac check` is running inside a jtac check: `{}=1` is set.",
                jtac_checks::NESTED_VAR
            ),
            "A policy check that runs the gate would run the gate's checks, which run it again, \
             until the timeout kills the tree; the runner marks every check's environment so \
             the inner run stops here.",
            format!(
                "Remove the check that runs `jtac` from `{POLICY_PATH}` and commit, or unset \
                 `{}` in the shell that exported it, then run `jtac check`.",
                jtac_checks::NESTED_VAR
            ),
        )
    }

    /// No policy file in the tree under test.
    pub fn no_policy() -> Self {
        Self::new(
            format!("HEAD has no `{POLICY_PATH}`."),
            "Built-in defaults are what `jtac init` writes, never what `check` assumes: a gate \
             that judged by rules nobody chose would be a gate nobody can answer for. The tree \
             under test carries its own rules, so an uncommitted file does not count.",
            format!(
                "Run `jtac init` to write `{POLICY_PATH}` from what the tree holds, commit it, \
                 and run `jtac check` again."
            ),
        )
    }

    /// The policy file is not one this build runs.
    pub fn policy(err: &PolicyError) -> Self {
        let [what, why, how] = err.three_parts();
        Self::new(
            format!("{POLICY_PATH} at HEAD: {what}"),
            why,
            format!("{how}, commit it, and run `jtac check` again."),
        )
    }

    /// A reading turns on a `.jtac/policy.toml` this partial clone does not hold (decision 60).
    pub fn policy_not_held(command: &str, objects: &[&str], remote: Option<&str>) -> Self {
        let remote = quoted(remote.unwrap_or("origin"), "REMOTE");
        Self::new(
            format!(
                "`jtac {command}` cannot read the policy file of a commit or a root in this \
                 range: this clone does not hold {}.",
                objects.join(", ")
            ),
            "Whether a root covers a commit turns on the policy in the tree it names, which is \
             read from git and never fetched; a file this clone lacks is a fact about the \
             clone, so the answer is neither covered nor absent.",
            format!(
                "Run `git fetch {remote} {}`, then `jtac {command}` again; an id that named a \
                 tree may ask for one more fetch. `jtac audit` prints the rows it could not \
                 read as `policy not held`.",
                objects.join(" ")
            ),
        )
    }

    /// The policy blob is not UTF-8.
    pub fn policy_bytes() -> Self {
        Self::new(
            format!("`{POLICY_PATH}` at HEAD is not UTF-8."),
            "A policy that does not parse denies and never falls back to defaults.",
            format!("Rewrite `{POLICY_PATH}` as UTF-8 TOML, commit, and run `jtac check`."),
        )
    }

    /// `check` on a work tree that differs from HEAD.
    pub fn dirty(why: &str) -> Self {
        Self::new(
            format!("the work tree is not HEAD's tree: {why}."),
            "A root vouches for HEAD's tree, and the checks run on the work tree; with the two \
             apart, a pass would be evidence about a tree nobody committed.",
            "Commit or stash the changes (`git stash -u`), clear the bit (`git update-index \
             --no-skip-worktree --no-assume-unchanged <path>`), or move the pattern from the \
             local exclude into `.gitignore` and commit; then run `jtac check` again, or `jtac \
             check --preview` for a verdict that writes nothing.",
        )
    }

    /// The repository has a grafts file.
    pub fn grafted(path: &std::path::Path) -> Self {
        let path = path.to_string_lossy().replace('\\', "/");
        Self::new(
            format!("the repository has a grafts file, `{path}`."),
            "A graft changes the parents git reports, so the base, the diff, and `covers` \
             would describe a history the root does not name; replace refs are ignored for \
             the same reason, but a grafts file cannot be.",
            format!(
                "Remove `{path}` (`git replace --convert-graft-file` keeps it as replace refs, \
                 which jtac ignores; unset `GIT_GRAFT_FILE` if that named it), then run the \
                 command again."
            ),
        )
    }

    /// A writing `check` in a shallow repository.
    pub fn shallow() -> Self {
        Self::new(
            "the history is shallow: `.git/shallow` marks commits whose parents this clone \
             does not walk.",
            "A root's base and `covers` come from walking history, and a shallow mark cuts \
             the walk where git cannot tell a depth-limited clone from a file written by hand; \
             a root here could vouch for commits it never judged.",
            "Run `git fetch --unshallow` (remove `.git/shallow` if it was written by hand), \
             then `jtac check` again; `jtac check --preview` answers here and writes nothing.",
        )
    }

    /// `jtac check <id>` where the checks go into one root.
    pub fn one_check(id: &str) -> Self {
        Self::new(
            format!(
                "`jtac check {}` names one check, and a root needs them all.",
                quoted(id, "<id>")
            ),
            "A root says every check the policy requires passed on one tree; a run of one of \
             them leaves nothing a reader could count.",
            "Run `jtac check`.",
        )
    }

    /// `jtac check --before` under the team's gate.
    pub fn before() -> Self {
        Self::new(
            "`jtac check --before` is for a clone with a gate of its own, and this clone's gate \
             is the team's.",
            "A root judges one tree. Whether a failure is the change's or main's is asked before \
             a push from a clone's own gate; here a check main fails too takes a waiver.",
            "Run `jtac check`; for a check that fails on main too, `jtac waive --rule <rule> \
             --path <path> --expires <days> --reason \"<reason>\"`.",
        )
    }

    /// HEAD or the work tree changed between the preflight and the write.
    pub fn moved(dirty: Option<&str>) -> Self {
        let what = match dirty {
            Some(why) => format!("the work tree changed while the checks ran: {why}."),
            None => "HEAD changed while the checks ran.".to_owned(),
        };
        Self::new(
            what,
            "The checks read the work tree as it was during the run; a root and a cache entry \
             name HEAD's tree only when the tree stayed HEAD's from start to end. A check that \
             writes into the tree is the usual cause.",
            "Add what a check writes to `.gitignore` and commit, or leave the tree alone while \
             `jtac check` runs; then run it again.",
        )
    }

    /// No signing key, or no principal, in git config.
    pub fn no_identity(err: &jtac_sign::ResolveError, command: &str) -> Self {
        let how = match err {
            jtac_sign::ResolveError::NoKey => format!(
                "Run `jtac init`, which keeps an SSH `user.signingkey` or generates a dedicated \
                 key and names it in `jtac.signingkey`, then `{command}`."
            ),
            jtac_sign::ResolveError::NoPrincipal => {
                format!("Run `git config user.email <you@example.com>`, then `{command}`.")
            }
        };
        Self::new(
            format!("cannot sign: {err}."),
            "A root is signed so a reader can tell whose gate ran; without a key there is \
             nothing to write, and the checks are not run for a root that cannot exist.",
            how,
        )
    }

    /// ssh-keygen could not run, read the key, or signed with another key.
    pub fn sign(err: &jtac_sign::SignError, from: &str, command: &str) -> Self {
        Self::new(
            format!("cannot sign: {err}."),
            "jtac never prompts for a passphrase and never writes evidence it could not sign; a \
             key that needs one must be in the agent and named by its `.pub` file.",
            format!(
                "Fix the key git config names (`git config {from}`), or add it to the agent \
                 (`ssh-add <key>`) and name its `.pub` file, then run `{command}` again."
            ),
        )
    }

    /// The local store could not be read or written.
    pub fn store(err: impl std::fmt::Display) -> Self {
        Self::new(
            format!("the local store could not answer: {err}."),
            "Evidence that cannot be written is a check that did not happen, and a store that \
             cannot be read may hold a root this run would contradict.",
            "Check free space and permissions under `.git/jtac/`, then run `jtac check` again.",
        )
    }

    /// This binary could not be read to digest it.
    pub fn exe(err: &std::io::Error) -> Self {
        Self::new(
            format!("cannot read the jtac binary to name it in the root: {err}."),
            "A root names the gate build that wrote it by digest, so a reader can tell which \
             rules ran.",
            "Run `jtac check` from an installed binary on a readable path.",
        )
    }

    /// `why` before any check.
    pub fn no_state() -> Self {
        Self::new(
            "no verdict has been recorded in this work tree.",
            "`jtac why` explains the last `jtac check`; nothing has run here yet.",
            "Run `jtac check`, then `jtac why`.",
        )
    }

    /// `state.json` this build cannot read.
    pub fn stale_state() -> Self {
        Self::new(
            "the recorded verdict was written in a shape this build does not read.",
            "A verdict shown from a file another version wrote could name reasons this \
             build would not; the file is per clone and is replaced by the next check.",
            "Run `jtac check` again, then `jtac why`.",
        )
    }

    /// A range git could not list.
    pub fn range(command: &str, specs: &[String], err: &GitError) -> Self {
        let spec: Vec<String> = specs.iter().map(|w| quoted(w, "RANGE")).collect();
        let spec = spec.join(" ");
        let said = match err {
            GitError::Failed { stderr, .. } => stderr.clone(),
            e => e.to_string(),
        };
        Self::new(
            format!("`{spec}` is not a range git can list: {said}"),
            "`verify`, `audit`, `show`, and `backtest` walk exactly the commits git names, so \
             a range git cannot resolve is refused rather than read as empty.",
            format!(
                "Run `git rev-list {spec}` to see what git says, then `jtac {command}` with a \
                 range it lists."
            ),
        )
    }

    /// A rev that does not name a commit. The rev is rendered as a shell word, never raw
    /// (`every_refusal_has_three_non_empty_parts_and_names_the_next_command` forges a
    /// line with one).
    pub fn rev(command: &str, rev: &str) -> Self {
        let rev = quoted(rev, "REV");
        Self::new(
            format!("`{rev}` does not name a commit."),
            format!(
                "`jtac {command}` acts on one commit; a rev git cannot resolve names none, and \
                 guessing one would act on a commit nobody named."
            ),
            format!(
                "Run `git rev-parse {rev}` to see what git says, then `jtac {command}` with a \
                 commit it names."
            ),
        )
    }

    /// `jtac waive` was given neither a commit nor a rule with a path.
    pub fn waive_scope() -> Self {
        Self::new(
            "`jtac waive` needs a scope: a commit, or `--rule` with `--path`.",
            "A waiver with no scope would turn the gate off for everything; every waiver names \
             exactly what it covers, and that is what every reader of the root sees.",
            "Run `jtac waive HEAD --reason <text>` for this commit, or `jtac waive --rule \
             <JT-RULE> --path <prefix> --expires 14d --reason <text>` for one rule under one \
             path.",
        )
    }

    /// `--expires` is missing on a rule waiver, or is not `Nd` with N in 1..=30.
    pub fn waive_expires(rule: &str, path: &str, reason: &str, given: Option<&str>) -> Self {
        let what = match given {
            Some(g) => format!(
                "`--expires {}` is not a number of days from 1 to 30.",
                quoted(g, "DAYS")
            ),
            None => "a rule waiver needs `--expires`.".to_owned(),
        };
        Self::new(
            what,
            "A rule waiver with an unstated life is the silent kind: DESIGN.md decision 12 caps \
             every waiver at 30 days from when it was written, and the verdict refuses a longer \
             one on every machine.",
            format!(
                "Run `jtac waive --rule {} --path {} --expires 14d --reason {}`, with a number \
                 of days up to 30.",
                quoted(rule, "RULE"),
                quoted(path, "PREFIX"),
                quoted(reason, "TEXT")
            ),
        )
    }

    /// `--expires` on a commit waiver.
    pub fn commit_expires(rev: &str, reason: &str) -> Self {
        Self::new(
            "a commit waiver takes no `--expires`.",
            "A commit waiver covers one commit and nothing after it, so it has no life to cap; \
             an expiry on it would read as a promise the verdict does not keep.",
            format!(
                "Run `jtac waive {} --reason {}` without `--expires`, or waive a rule under a \
                 path with `jtac waive --rule <JT-RULE> --path <prefix> --expires 14d --reason {1}`.",
                quoted(rev, "REV"),
                quoted(reason, "TEXT")
            ),
        )
    }

    /// `--ci` beside `--rule`, `--path` or `--expires`.
    pub fn ci_flags(rev: Option<&str>, reason: &str) -> Self {
        Self::new(
            "`--ci` takes a commit alone: no `--rule`, `--path` or `--expires`.",
            "A CI waiver says one merge went in without CI's root; it covers no rule, and an \
             explanation does not expire (DESIGN.md section 15).",
            format!(
                "Run `jtac waive {} --ci --reason {}`.",
                quoted(rev.unwrap_or("<merge>"), "REV"),
                quoted(reason, "TEXT")
            ),
        )
    }

    /// `--ci` names a commit this clone already holds a root for.
    pub fn ci_root_stands(rev: &str, reason: &str, commit: &jtac_core::GitOid) -> Self {
        let rev = quoted(rev, "REV");
        Self::new(
            format!(
                "{rev} already has a root, and only the root written on a commit carries its CI waiver."
            ),
            "A root stands once written (decision 33), so a waiver written after it has nothing \
             to travel in and no other clone would ever see the reason.",
            format!(
                "If that root is yours and unpushed, run `git update-ref -d {}`, then `jtac waive \
                 {rev} --ci --reason {}` and `jtac check --push <remote>`; a pushed root stands, \
                 and the reason goes in the next merge's message.",
                jtac_store::ref_name(commit),
                quoted(reason, "TEXT")
            ),
        )
    }

    /// `--reason`, `--rule` or `--path` is blank or holds a control character, which a
    /// terminal would act on.
    pub fn waive_text(flag: &str) -> Self {
        Self::new(
            format!("`{flag}` is blank or holds a control character."),
            "Every word of a waiver travels in the root verbatim and is printed by every \
             reader; a blank one names nothing, and a carriage return or escape in one could \
             overwrite the line that flags the waiver.",
            format!("Run `jtac waive` again with `{flag}` as plain text on one line."),
        )
    }

    /// `--path` has an empty, `.`, or `..` component or a backslash.
    pub fn waive_path(rule: &str, path: &str, reason: &str) -> Self {
        let path = quoted(path, "PREFIX");
        Self::new(
            format!("`--path {path}` is not a clean repository-relative prefix."),
            "A prefix with `..`, `.`, an empty component, or a backslash covers nothing in the \
             verdict (DESIGN.md section 11.2), so the waiver would be recorded and never apply.",
            format!(
                "Run `jtac waive --rule {} --path <dir/under/repo> --expires 14d --reason {}` \
                 with forward slashes and whole components.",
                quoted(rule, "RULE"),
                quoted(reason, "TEXT")
            ),
        )
    }

    /// `--signers` names a file that could not be read as a trust file.
    pub fn signers_file(command: &str, path: &std::path::Path, err: &jtac_sign::SignError) -> Self {
        let path = quoted(&path.to_string_lossy(), "FILE");
        Self::new(
            format!("`--signers` could not be read: {err}."),
            "A trust file that cannot be read must not read as empty trust: a root whose \
             signer nobody could look up would otherwise pass as unknown.",
            format!(
                "Give `--signers` a plain allowed-signers file, or drop it to read `{TRUST_PATH}` \
                 at HEAD: `jtac {command} --signers {path}` named this one."
            ),
        )
    }

    /// `show` with no range and no upstream.
    pub fn no_upstream() -> Self {
        Self::new(
            "HEAD has no upstream, so what the next push carries is not known.",
            "`jtac show` prints the roots a push would send; without an upstream there is no \
             push to describe.",
            "Run `git push -u origin HEAD` once, or `jtac show main..HEAD` with the range to \
             describe.",
        )
    }

    /// `.jtac/signers` in the tree of `commit`, `shown` as the command named it, is not a
    /// readable trust file.
    pub fn trust(shown: &str, commit: &str, what: &str) -> Self {
        let shown = quoted(shown, "<rev>");
        Self::new(
            format!("`{TRUST_PATH}` at {shown} is {what}."),
            "Trust is read from a commit's tree, never the work tree, so a link or an edit \
             there cannot change who is trusted; a file that cannot be read must not read as \
             empty trust.",
            format!(
                "Run `git show {commit}:{TRUST_PATH}` to see what is there; the branch it came \
                 from takes a plain file under {TRUST_CAP} bytes in its place, and a jtac \
                 command that takes `--signers FILE` reads a file of your own instead."
            ),
        )
    }

    /// `.jtac/signers` at `shown` is object `id`, which a partial clone does not hold: the
    /// fetch, naming the commit it was read at.
    pub fn trust_missing(shown: &str, id: &str) -> Self {
        let (shown, path) = (quoted(shown, "<rev>"), TRUST_PATH.to_owned());
        Self {
            what: format!(
                "`{TRUST_PATH}` at {shown} is object {id}, which this clone does not hold."
            ),
            ..Self::repository(&RepoError::Missing {
                path,
                id: id.to_owned(),
            })
        }
    }

    /// `jtac release` on a name that is not a tag (DESIGN.md section 16.3).
    pub fn not_a_tag(tag: &str) -> Self {
        let tag = quoted(tag, "<tag>");
        Self::new(
            format!("`{tag}` is not a tag in this repository."),
            "A release is a tag: the attestation names the tag object, so a re-tag reads as \
             another release, and a branch or commit name would attest nothing a tag ruleset \
             protects.",
            format!(
                "Run `git tag -l 'v*'` to see the tags, `git fetch <remote> --tags` to bring \
                 them, then `jtac release {tag}`."
            ),
        )
    }

    /// No earlier attested release to start the range from.
    pub fn no_from(tag: &str) -> Self {
        let tag = quoted(tag, "<tag>");
        Self::new(
            format!("No attested release is an ancestor of {tag}, so the range has no start."),
            "A release attests the commits since the previous attestation, so releases chain \
             and no commit falls between two; a tag never attested, a lightweight tag or any \
             other name would let a start be planted that nothing judged.",
            format!(
                "For the first attested release run `jtac release {tag} --from <commit>` \
                 naming the commit to start after, usually the previous release's; `git fetch \
                 <remote> '+refs/jtac/*:refs/jtac/*'` brings attestations this clone lacks."
            ),
        )
    }

    /// `--from` names a rev the tag does not descend from.
    pub fn release_from(tag: &str, from: &str) -> Self {
        let (tag, from) = (quoted(tag, "<tag>"), quoted(from, "<start>"));
        Self::new(
            format!("`{from}` is not an ancestor of {tag}."),
            "The range runs from the start to the tag along the history that joins them; a \
             start the tag does not descend from names commits the release does not build on.",
            format!(
                "Run `jtac release {tag} --from <commit>` with what `git merge-base {from} \
                 {tag}` prints, the nearest ancestor."
            ),
        )
    }

    /// The start is the tag's own commit: nothing would be judged.
    pub fn empty_range(tag: &str, from: &str) -> Self {
        let (tag, from) = (quoted(tag, "<tag>"), quoted(from, "<start>"));
        Self::new(
            format!("The start {from} is {tag}'s own commit, so the range holds no commit."),
            "A release attests the commits from the previous attestation up to and including \
             the tag's; a range that holds none would attest the tag's commit unjudged.",
            format!(
                "Run `jtac release {tag} --from <commit>` naming the commit to start after, \
                 usually the previous release's; a tag on an already attested commit needs no \
                 attestation of its own."
            ),
        )
    }

    /// The signing key's line does not name the release namespace.
    pub fn release_untrusted(tag: &str, signer: &jtac_core::Signer, shown: &str) -> Self {
        let tag = quoted(tag, "<tag>");
        Self::new(
            format!(
                "The signing key {} ({}) is not trusted for jtac-release-v1 by {shown}.",
                signer.fingerprint, signer.principal
            ),
            "A release attestation is trusted only under a signers line whose `namespaces` \
             option names jtac-release-v1, the CI key's line; a developer's line names none, \
             so an attestation it signed would read as an unknown signer's in every clone, and \
             a `namespaces` option added to a developer's own line would confine it, so its \
             roots and waivers would stop being trusted.",
            format!(
                "Run `jtac release {tag} --push <remote>` from the release job, where the CI \
                 key signs. To attest by hand, give a separate key its own line in \
                 .jtac/signers with `namespaces=\"jtac-release-v1\"` in a reviewed commit the \
                 tag descends from, and name it with `git config jtac.signingkey`."
            ),
        )
    }

    /// `--sums` names a file that is not `sha256sum` output.
    pub fn sums(tag: &str, path: &std::path::Path, why: &str) -> Self {
        let tag = quoted(tag, "<tag>");
        let path = quoted(&path.to_string_lossy(), "<file>");
        Self::new(
            format!("`{path}` is not a SHA256SUMS file: {why}."),
            "The attestation names each artifact by the digest the installer verifies; a line \
             it cannot read would name nothing.",
            format!(
                "Write it with `sha256sum -- * > SHA256SUMS` in the artifacts directory, then \
                 `jtac release {tag} --sums SHA256SUMS` again."
            ),
        )
    }

    /// Something this binary should have been able to do, and could not.
    pub fn internal(what: impl std::fmt::Display) -> Self {
        Self::new(
            format!("jtac could not finish: {what}"),
            FAIL_CLOSED,
            "Run `jtac check` again; if it repeats, report it with this output.",
        )
    }

    /// clap refused the arguments.
    pub fn arguments(err: &clap::Error) -> Self {
        let what = err
            .to_string()
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches("error: ")
            .to_owned();
        Self::new(
            what,
            "jtac takes only the flags it documents, so a misspelled flag cannot silently change \
             what a verdict judged.",
            "Run `jtac check --help` for the flags this release takes.",
        )
    }

    /// The text for stderr: what, why, then the kind and the next command.
    pub fn text(&self) -> String {
        format!(
            "jtac: {}\n{}\n{}: {}\n",
            self.what, self.why, self.kind, self.how
        )
    }

    /// The same three parts for `--json`, under `error`.
    pub fn json(&self) -> String {
        #[derive(Serialize)]
        struct Wire<'a> {
            v: u32,
            error: &'a Refusal,
        }
        let mut text = serde_json::to_string_pretty(&Wire { v: 1, error: self })
            .expect("a refusal is three strings");
        text.push('\n');
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signing_refusal_names_the_config_entry_and_the_command_to_run_again() {
        let other = jtac_sign::SignError::KeyMismatch {
            expected: "a".into(),
            found: "b".into(),
        };
        let waive = Refusal::sign(&other, "jtac.waivekey", "jtac waive HEAD --reason ok");
        assert!(
            waive.how.contains("`git config jtac.waivekey`"),
            "{waive:?}"
        );
        assert!(
            waive
                .how
                .contains("run `jtac waive HEAD --reason ok` again"),
            "{waive:?}"
        );
        let none = Refusal::no_identity(&jtac_sign::ResolveError::NoKey, "jtac waive HEAD");
        assert!(none.how.ends_with("then `jtac waive HEAD`."), "{none:?}");
    }

    #[test]
    fn every_refusal_has_three_non_empty_parts_and_names_the_next_command() {
        let parse = jtac_policy::parse("version = 99\n").unwrap_err();
        let uninstalled = crate::install::Uninstalled {
            absent: vec!["node_modules".into()],
            run: "npm ci".into(),
        };
        let spawn = RepoError::Git(GitError::Spawn {
            argv: vec!["git".into()],
            source: std::io::Error::other("nope"),
        });
        let git_failed = || GitError::Failed {
            argv: vec!["git".into(), "rev-list".into()],
            status: Some(128),
            stderr: "fatal: bad revision".into(),
        };
        let failed = RepoError::Git(GitError::Failed {
            argv: vec!["git".into(), "status".into()],
            status: Some(128),
            stderr: "fatal: not a git repository".into(),
        });
        use clap::Parser;
        let args = crate::cli::Cli::try_parse_from(["jtac", "check", "--nope"]).unwrap_err();
        let rows = [
            Refusal::not_built("status"),
            Refusal::dirty("x"),
            Refusal::grafted(std::path::Path::new("/workspace/.git/info/grafts")),
            Refusal::shallow(),
            Refusal::moved(None),
            Refusal::moved(Some("y")),
            Refusal::no_identity(&jtac_sign::ResolveError::NoKey, "jtac check"),
            Refusal::no_identity(&jtac_sign::ResolveError::NoPrincipal, "jtac waive HEAD"),
            Refusal::sign(
                &jtac_sign::SignError::KeyMismatch {
                    expected: "a".into(),
                    found: "b".into(),
                },
                "jtac.waivekey",
                "jtac waive HEAD --reason ok",
            ),
            Refusal::store("disk full"),
            Refusal::exe(&std::io::Error::other("gone")),
            Refusal::no_state(),
            Refusal::stale_state(),
            Refusal::repository(&spawn),
            Refusal::repository(&failed),
            Refusal::no_head(&failed),
            Refusal::base("nope", &failed),
            Refusal::nested(),
            Refusal::no_policy(),
            Refusal::policy(&parse),
            Refusal::policy_bytes(),
            uninstalled.refusal(false),
            uninstalled.refusal(true),
            Refusal::before(),
            Refusal::policy_not_held("verify", &["abc123"], None),
            Refusal::policy_not_held("release", &["abc123"], Some("up\nnegotiation: forged")),
            Refusal::internal("hash"),
            Refusal::arguments(&args),
            Refusal::range("audit", &["main..HEAD".into(), "a b".into()], &git_failed()),
            Refusal::range("backtest", &["nope..HEAD".into()], &git_failed()),
            Refusal::rev("replay", "no such\nnegotiation: forged"),
            Refusal::waive_scope(),
            Refusal::waive_expires("JT-SUP-001", "src", "x", None),
            Refusal::waive_expires("JT-SUP-001", "src", "x", Some("31d\nnegotiation: forged")),
            Refusal::commit_expires("HEAD~1", "base only\nnegotiation: forged"),
            Refusal::waive_text("--reason"),
            Refusal::not_a_tag("v0.2.8\nnegotiation: forged"),
            Refusal::no_from("v0.2.8"),
            Refusal::release_from("v0.2.8", "-rf"),
            Refusal::empty_range("v0.2.8", "abc"),
            Refusal::release_untrusted(
                "v0.2.8",
                &jtac_core::Signer {
                    principal: "dev@example.com".into(),
                    fingerprint: "SHA256:AAAA".into(),
                },
                "v0.2.8:.jtac/signers",
            ),
            Refusal::sums(
                "v0.2.8",
                std::path::Path::new("/workspace/SHA256SUMS"),
                "line 2 has no digest",
            ),
            Refusal::waive_path("JT-SUP-001", "../x", "x"),
            Refusal::ci_flags(None, "x"),
            Refusal::ci_flags(Some("HEAD\nnegotiation: forged"), "x"),
            Refusal::ci_root_stands(
                "HEAD\nnegotiation: forged",
                "x",
                &"sha1:0000000000000000000000000000000000000001"
                    .parse()
                    .unwrap(),
            ),
            Refusal::signers_file(
                "verify",
                std::path::Path::new("/workspace/s"),
                &jtac_sign::SignError::Trust {
                    path: "/workspace/s".into(),
                    what: "not a plain file",
                },
            ),
            Refusal::no_upstream(),
            Refusal::trust("origin/main", "0123456789ab", "not a regular file"),
            Refusal::trust_missing("origin/main", "abc123"),
            Refusal::from_self("HEAD\nnegotiation: forged", "main"),
            Refusal::from_base("main", "abc", "x\nnegotiation: forged"),
            Refusal::from_unrelated("abc", "def\nnegotiation: forged"),
            Refusal::worktree("fatal: nope", "abc", "main\nnegotiation: forged"),
            Refusal::from_behind("abc\nnegotiation: forged", "main"),
        ];
        for r in &rows {
            assert!(!r.what.is_empty() && !r.why.is_empty(), "{r:?}");
            assert!(r.how.contains("jtac ") || r.how.contains("git "), "{r:?}");
            assert!(r.text().starts_with("jtac: "), "{r:?}");
            assert!(r.text().contains("\nnegotiation: "), "{r:?}");
            assert_eq!(r.text().lines().count(), 3, "{r:?}: a value forged a line");
            assert!(!r.how.contains("<rev>"), "{r:?}: unfilled value");
            assert!(r.json().contains("\"error\""), "{r:?}");
        }
        assert!(Refusal::repository(&spawn).how.contains("PATH"));
        let link = RepoError::NotAFile { path: "x".into() };
        assert!(Refusal::repository(&link).how.contains("`x`"));
        let at = Refusal::trust_missing("origin/main", "abc123");
        assert!(at.what.contains("at origin/main") && at.how.contains("git fetch origin abc123"));
        let old = Refusal::trust("the old tip 0123456789ab", "0123456789ab", "x");
        assert!(
            old.what.contains("the old tip 0123456789ab' is x"),
            "{}",
            old.what
        );
        assert!(
            old.how.contains("`git show 0123456789ab:.jtac/signers`"),
            "{}",
            old.how
        );
        assert!(
            Refusal::trust("a\nb", "0123", "x")
                .what
                .contains("at <rev> is x")
        );
        let shallow = RepoError::Shallow { what: "x".into() };
        assert!(Refusal::repository(&shallow).how.contains("--unshallow"));
        let (path, id) = ("x".to_owned(), "abc123".to_owned());
        let missing = Refusal::repository(&RepoError::Missing { path, id });
        assert!(missing.what.contains("`x`") && missing.how.contains("git fetch origin abc123"));
        assert!(Refusal::policy(&parse).how.contains("commit it"));
        assert!(Refusal::arguments(&args).what.contains("--nope"));
    }
}
