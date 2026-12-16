//! The clone's own gate (DESIGN.md section 11.11): the policy is `<git common dir>/jtac/
//! policy.toml`, where no commit holds one. It reads no key, signs nothing and writes no ref,
//! so nothing of it can leave this machine.

mod before;
mod ledger;
mod out;
mod push;
mod refuse;
mod run;
mod secrets;
pub mod setup;

use std::collections::BTreeMap;
use std::path::Path;

use jtac_checks::diff::git::changes;
use jtac_checks::diff::{Adoption, Finding, Rule, made_up, report};
use jtac_checks::{CAPTURE_CAP, Context, Files, Proof, ProofKey, Spec, files, specs, tool_version};
use jtac_core::{GitOid, Outcome, Ts};
use jtac_gate::solo::{Check, Standing, Stop, stops};
use jtac_policy::POLICY_PATH;
use jtac_store::Store;
use serde::Serialize;

use crate::Printed;
use crate::install::Uninstalled;
use crate::policy::Loaded;
use crate::refuse::Refusal;
use crate::repo::{self, Entry, Head, RepoError};

use ledger::{Asked, Reasons, Streak};
pub use secrets::Secret;

/// The clone's policy, under its store.
const FILE: &str = "policy.toml";

/// The gate of one clone.
pub struct Solo<'a> {
    repo: &'a Path,
    store: &'a Store,
    format: String,
    loaded: Loaded,
    ctx: Context,
}

/// What a change is measured from.
struct Span {
    /// The tree it started as.
    tree: GitOid,
    /// The commit that holds it; `None` when origin holds nothing of this history.
    commit: Option<String>,
    /// Where it came from, for people.
    from: String,
}

/// One check of the clone's policy against one change.
struct Row {
    check: Check,
    /// `None` for a check CI runs.
    spec: Option<Spec>,
    /// The last run on these files.
    proof: Option<Proof>,
    /// The run on main's commit for this change, where `jtac check --before` made one.
    main: Option<Proof>,
    /// The change leaves what it reads as it was: it ran because it was named.
    same: bool,
}

/// A finding someone answers for.
#[derive(Clone, Debug, Serialize)]
pub struct Noted {
    #[serde(flatten)]
    finding: Finding,
    /// Why, once someone has said.
    reason: Option<String>,
    #[serde(skip)]
    asked: Asked,
}

/// One change, judged.
struct Judged {
    commit: GitOid,
    span: Span,
    rows: Vec<Row>,
    secrets: Vec<Secret>,
    noted: Vec<Noted>,
    notes: Vec<String>,
    stops: Vec<Stop>,
    /// Checks were named, and nothing else was asked.
    named: bool,
    /// HEAD is what was judged, so `jtac check` here answers for it.
    here: bool,
    /// What was judged is on disk, and a push of HEAD would stop.
    loose: bool,
    /// The checks that cannot run in this work tree, with the files they read that it lacks.
    missing: BTreeMap<String, String>,
    /// The install this work tree has not run, where HEAD is what was judged.
    uninstalled: Option<Uninstalled>,
    /// The checks that keep failing here, read where one stops the push.
    failing: BTreeMap<String, Streak>,
}

/// What is asked of a change.
#[derive(Default)]
struct Ask {
    /// The checks named; none is every one.
    only: Vec<String>,
    /// The remote it would go to, where it has a name.
    remote: Option<String>,
    /// The URL it goes to, where the hook was told.
    url: Option<String>,
    /// What the ref there holds now, when this clone has it.
    old: Option<GitOid>,
    /// What the change goes by there: a reason given under it holds.
    names: Vec<String>,
}

/// What a remote is known to hold.
struct There {
    /// Commits of it.
    held: Vec<String>,
    /// Its name, where this clone's branches of that name are its.
    remote: Option<String>,
}

impl There {
    /// The `rev-list` words that leave it out.
    fn not(&self) -> Vec<String> {
        let mut words = vec!["--not".to_owned()];
        words.extend(self.held.iter().cloned());
        words.extend(self.remote.as_ref().map(|name| format!("--remotes={name}")));
        words
    }
}

fn git(e: impl Into<RepoError>) -> Refusal {
    Refusal::repository(&e.into())
}

/// What `run` says under this clone's own gate; a refusal of `command` where it has none.
pub fn own(
    cwd: &Path,
    command: &str,
    run: impl FnOnce(&Solo, &Head) -> Result<Printed, Refusal>,
) -> Result<Printed, Refusal> {
    let repo = repo::root(cwd).map_err(git)?;
    let head = repo::head(&repo).map_err(|e| Refusal::no_head(&e))?;
    let store = Store::open(&repo).map_err(Refusal::store)?;
    match Solo::open(&repo, &store, &[&head])? {
        Some(solo) => run(&solo, &head),
        None => Err(refuse::not_own(command)),
    }
}

/// Whether `head`'s tree holds the team's policy.
fn holds(repo: &Path, head: &Head) -> Result<bool, Refusal> {
    let entry = repo::entry_at(repo, &head.tree.hex(), POLICY_PATH).map_err(git)?;
    Ok(entry != Entry::None)
}

/// Whether origin's default branch holds the team's policy.
fn default_holds(repo: &Path) -> Result<bool, Refusal> {
    let format = repo::format(repo).map_err(git)?;
    match repo::default_tip(repo, &format).map_err(git)? {
        Some((head, _)) => holds(repo, &head),
        None => Ok(false),
    }
}

fn now() -> Result<Ts, Refusal> {
    Ts::from_timestamp(jiff::Timestamp::now()).map_err(Refusal::internal)
}

impl<'a> Solo<'a> {
    /// This clone's gate, `None` where the team's is: in a tree that holds
    /// `.jtac/policy.toml`, be it one of `heads`, the commits at hand, or origin's default
    /// branch, so a file in `.git` turns no team's gate off
    /// (`a_policy_in_a_commit_outranks_the_clones_own`).
    pub fn open(
        repo: &'a Path,
        store: &'a Store,
        heads: &[&Head],
    ) -> Result<Option<Self>, Refusal> {
        for head in heads {
            if holds(repo, head)? {
                return Ok(None);
            }
        }
        let path = store.dir().join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(refuse::unreadable(&path, &e)),
        };
        if default_holds(repo)? {
            return Ok(None);
        }
        let format = repo::format(repo).map_err(git)?;
        if let Some(path) = repo::grafted(repo).map_err(git)? {
            return Err(Refusal::grafted(&path));
        }
        let loaded = jtac_policy::parse(&text)
            .and_then(|policy| {
                Ok(Loaded {
                    matchers: policy.matchers()?,
                    policy,
                    differs_on_disk: false,
                })
            })
            .map_err(|e| refuse::policy(&path, &e))?;
        let ctx = Context {
            cwd: repo.to_path_buf(),
            capture_cap: CAPTURE_CAP,
        };
        Ok(Some(Self {
            repo,
            store,
            format,
            loaded,
            ctx,
        }))
    }

    /// What `tip` adds to origin's default branch: all of it when origin holds none of this
    /// history, and a refusal when the clone cannot say.
    fn span(&self, tip: &Head) -> Result<Span, Refusal> {
        if let Some(l) = repo::landed(self.repo, tip).map_err(git)? {
            let base = repo::peel(self.repo, &self.format, &l.commit).map_err(git)?;
            return Ok(Span {
                tree: base.tree,
                commit: Some(l.commit),
                from: l.shown,
            });
        }
        if repo::shallow(self.repo).map_err(git)? {
            return Err(git(RepoError::Shallow {
                what: "the commit this branch left origin's default branch at is not in this \
                       clone"
                    .to_owned(),
            }));
        }
        if let Some(unnamed) = repo::unnamed(self.repo).map_err(git)? {
            return Err(refuse::no_default(&unnamed));
        }
        let hex = secrets::empty_tree(self.repo).map_err(git)?;
        Ok(Span {
            tree: repo::oid(&self.format, &hex).map_err(git)?,
            commit: None,
            from: "nothing: origin holds none of this history".to_owned(),
        })
    }

    /// Where each check stands on `tree` for a change from `base`. `only` limits it to the
    /// checks named, and counts each as touched.
    fn rows(
        &self,
        base: GitOid,
        tree: GitOid,
        only: &[String],
        notes: &mut Vec<String>,
    ) -> Result<Vec<Row>, Refusal> {
        let reads = &self.loaded.matchers.reads;
        let (was, is) = (self.listing(base)?, self.listing(tree)?);
        let mut runs: BTreeMap<String, Spec> = specs(&self.loaded.policy)
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect();
        let named = |id: &String| only.contains(id);
        let wanted =
            (self.loaded.policy.checks.iter()).filter(|(id, _)| only.is_empty() || named(id));
        let mut rows = Vec::new();
        for (id, check) in wanted {
            let spec = runs.remove(id);
            let mut same = false;
            let (standing, proof, main) = match &spec {
                None => (Standing::Elsewhere, None, None),
                Some(spec) => {
                    let (before, _) = files(reads, id, base, &was);
                    let (after, dead) = files(reads, id, tree, &is);
                    notes.extend(
                        (dead.iter()).map(|i| crate::judge::unmatched(&self.loaded, id, *i)),
                    );
                    same = before == after;
                    match same && !named(id) {
                        true => (Standing::Untouched, None, None),
                        false => self.standing(spec, before, after)?,
                    }
                }
            };
            rows.push(Row {
                check: Check {
                    id: id.clone(),
                    required: check.required,
                    standing,
                },
                spec,
                proof,
                main,
                same,
            });
        }
        Ok(rows)
    }

    /// Where `spec` stands on `after`, its last run there, and its run on main's commit for
    /// this change. A failure main's commit shares, on its own files or in a run for this
    /// change, is not this change's; a run cut short, there or here, shows nothing
    /// (`a_run_on_main_cut_short_lets_nothing_through`).
    fn standing(
        &self,
        spec: &Spec,
        before: Files,
        after: Files,
    ) -> Result<(Standing, Option<Proof>, Option<Proof>), Refusal> {
        let now = now()?;
        let version = tool_version(spec, &self.ctx);
        let kept =
            |key: ProofKey| (self.store.proof(&key)).filter(|p| p.stands(&key, &version, now));
        let failed = |p: &Proof| matches!(p.body.outcome, Outcome::Fail | Outcome::Error);
        let proof = kept(ProofKey::of(spec, after));
        let main = kept(ProofKey::before(spec, before, after));
        let fail = |p: &Proof| p.body.outcome == Outcome::Fail;
        let shared = || {
            main.as_ref().is_some_and(fail)
                || kept(ProofKey::of(spec, before)).is_some_and(|p| fail(&p))
        };
        let standing = match &proof {
            None => Standing::Unproved,
            Some(p) if p.body.outcome == Outcome::Pass => Standing::Passed,
            Some(p) if !failed(p) => Standing::Elsewhere,
            Some(p) if fail(p) && before != after && shared() => Standing::FailedBefore,
            Some(_) => Standing::Failed,
        };
        Ok((standing, proof, main))
    }

    /// Judge `tree`, `tip`'s own or what is on disk over it.
    fn judge(&self, tip: &Head, tree: GitOid, ask: &Ask) -> Result<Judged, Refusal> {
        let span = self.span(tip)?;
        let mut notes = Vec::new();
        let rows = self.rows(span.tree, tree, &ask.only, &mut notes)?;
        let there = self.there(&span, ask)?;
        let mut left = secrets::leaving(self.repo, tip, &tree, &there.not()).map_err(git)?;
        for s in left.iter_mut().filter(|s| s.again) {
            if let (Some(back), Some(base)) = (&s.back, &span.commit)
                && repo::is_ancestor(self.repo, back, base).map_err(git)?
            {
                (s.back, s.again) = (Some(base.clone()), false);
            }
        }
        let here = repo::head(self.repo).map_err(git)?.commit == tip.commit;
        let integrity = &self.loaded.policy.integrity;
        let changed = changes(self.repo, &span.tree.hex(), &tree.hex()).map_err(git)?;
        let found = report(integrity, &self.loaded.matchers, &changed, Adoption::None).findings;
        let asks = |f: &Finding| {
            f.severity <= integrity.block_at
                && f.preexisting != Some(true)
                && f.rule != Rule::Sec001
        };
        let mut names = ask.names.clone();
        if here {
            names.push(self.name(tip)?);
        }
        let found: Vec<Finding> = found.into_iter().filter(asks).collect();
        let reasons = match found.is_empty() && left.is_empty() {
            true => Reasons::default(),
            false => self.reasons()?,
        };
        let mut noted: Vec<Noted> = Vec::new();
        for finding in found {
            let asked = Asked::of(&finding);
            noted.push(Noted {
                reason: reasons.of(&asked, &names),
                finding,
                asked,
            });
        }
        let mut secrets = Vec::new();
        for s in left {
            let asked = Asked::secret(&s);
            let known = || {
                let known = s.known(self.repo, &there.held, there.remote.as_deref());
                known.then(|| "the remote holds this line already".to_owned())
            };
            let reason = reasons.of(&asked, &names).or_else(known);
            if reason.is_none() && !made_up(&s.finding) {
                secrets.push(s);
                continue;
            }
            noted.push(Noted {
                finding: s.finding,
                reason,
                asked,
            });
        }
        let unsaid = match ask.only.is_empty() {
            true => noted.iter().filter(|n| n.reason.is_none()).count(),
            false => 0,
        };
        let checks: Vec<Check> = rows.iter().map(|r| r.check.clone()).collect();
        let stops = stops(secrets.len(), &checks, unsaid);
        let failing = match stops.iter().any(|s| matches!(s, Stop::Failed(_))) {
            true => self.failing(span.commit.as_deref(), &[], &[]),
            false => BTreeMap::new(),
        };
        Ok(Judged {
            commit: tip.commit,
            stops,
            failing,
            span,
            rows,
            secrets,
            noted,
            notes,
            named: !ask.only.is_empty(),
            here,
            loose: false,
            missing: BTreeMap::new(),
            uninstalled: here
                .then(|| crate::install::uninstalled(self.repo, &self.loaded.policy))
                .flatten(),
        })
    }

    /// What the remote is known to hold: origin's default branch, whatever the remote, since
    /// nobody rewrites that, what the ref pushed to was, and the remote's own branches. What
    /// only some other remote holds is not there
    /// (`a_secret_only_another_remote_holds_stops_a_push_elsewhere`).
    fn there(&self, span: &Span, ask: &Ask) -> Result<There, Refusal> {
        let default = span.commit.is_some();
        let mut held: Vec<String> = Vec::new();
        held.extend(default.then(|| "refs/remotes/origin/HEAD".to_owned()));
        held.extend(ask.old.map(|o| o.hex()));
        let mut remote = ask.remote.clone();
        if let Some(name) = &remote
            && !repo::one_place(self.repo, name, ask.url.as_deref()).map_err(git)?
        {
            remote = None;
        }
        Ok(There { held, remote })
    }

    /// The branch checked out, `None` where HEAD is a commit.
    fn branch(&self) -> Result<Option<String>, Refusal> {
        let args = ["symbolic-ref", "--quiet", "--short", "HEAD"];
        repo::probe(self.repo, &args, 1).map_err(git)
    }

    /// What a reason for `head`, the commit checked out, is kept under.
    fn name(&self, head: &Head) -> Result<String, Refusal> {
        Ok(self.branch()?.unwrap_or_else(|| head.commit.hex()))
    }

    /// `tree`'s files, where a check's list makes them matter.
    fn listing(&self, tree: GitOid) -> Result<Vec<u8>, Refusal> {
        match self.loaded.matchers.reads.any() {
            true => repo::listing(self.repo, &tree).map_err(git),
            false => Ok(Vec::new()),
        }
    }

    /// The paths that differ between two trees.
    fn changed(&self, from: &GitOid, to: &GitOid) -> Result<Vec<String>, Refusal> {
        let args = [
            "diff-tree",
            "-r",
            "--name-only",
            "--no-renames",
            "-z",
            &from.hex(),
            &to.hex(),
        ];
        let out = jtac_checks::git::git(self.repo, &args).map_err(git)?;
        let path = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
        Ok((out.split(|b| *b == 0))
            .filter(|p| !p.is_empty())
            .map(path)
            .collect())
    }
}
