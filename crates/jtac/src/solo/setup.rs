//! `jtac init --solo` (DESIGN.md section 11.11): a clone's own gate where no commit holds a
//! policy, and `--remove` to take its hook out. Nothing it writes is in the work tree, so
//! `git status` shows none of it, and a hook another tool owns runs after jtac's
//! (`setup_leaves_git_status_empty_and_the_teams_hook_running`).

use std::path::Path;

use jtac_checks::git::git;
use jtac_policy::Install;
use jtac_store::Store;
use serde::Serialize;

use super::{FILE, default_holds, holds};
use crate::cli::InitArgs;
use crate::hookfile::{self, CONFIG_HOOKS, CONFIG_NAME};
use crate::init::{slashes, write_new};
use crate::output::plain;
use crate::refuse::Refusal;
use crate::{Printed, detect, render, repo};

const V: u32 = 1;

#[derive(Serialize)]
struct Done {
    v: u32,
    command: &'static str,
    mode: &'static str,
    dry_run: bool,
    steps: Vec<Step>,
    next: Vec<String>,
}

#[derive(Serialize)]
struct Step {
    /// `policy` or `hook`.
    what: &'static str,
    /// `wrote`, `kept`, `removed` or `absent`.
    did: &'static str,
    at: String,
}

/// Set this clone's gate up, or take its hook out.
pub fn setup(a: &InitArgs, cwd: &Path) -> Result<Printed, Refusal> {
    let repo = repo::root(cwd).map_err(|e| Refusal::repository(&e))?;
    let store = Store::open(&repo).map_err(Refusal::store)?;
    let done = match a.remove {
        true => remove(&repo, &store, a.dry_run)?,
        false => install(&repo, &store, a.dry_run)?,
    };
    let text = match a.json {
        true => render::json(&done)?,
        false => text(&done),
    };
    Ok(Printed::verdict(text, true))
}

/// Refused where the repository has a gate; `--remove` is not, and reads no commit, so a
/// clone whose team took jtac up can still take its own hook out
/// (`remove_works_after_the_repository_gains_a_gate`).
fn install(repo: &Path, store: &Store, dry: bool) -> Result<Done, Refusal> {
    let head = repo::head(repo).map_err(|e| Refusal::no_head(&e))?;
    if holds(repo, &head)? || default_holds(repo)? {
        return Err(teams());
    }
    let want = hookfile::command(&hookfile::exe()?)?;
    let there = placed(repo, &want)?;
    let policy = store.dir().join(FILE);
    let mut steps = Vec::new();
    let at = slashes(&policy);
    match policy.exists() {
        true => steps.push(step("policy", "kept", at)),
        false => {
            let text = starter(repo)?;
            if !dry {
                write_new("the clone's policy", &policy, &text)?;
            }
            steps.push(step("policy", "wrote", at));
        }
    }
    let config = format!("hook.{CONFIG_NAME} in this clone's git config");
    match there {
        true => steps.push(step("hook", "kept", config)),
        false => {
            if !dry {
                configure(repo, &want)?;
                if !live(repo, &want)? {
                    return Err(unrun());
                }
            }
            steps.push(step("hook", "wrote", config));
        }
    }
    let next = vec![
        format!(
            "Make the checks the ones CI runs: read `.github/workflows`, and in {} give each \
             job that can run here one `[checks.<id>]` with its whole command in `run`, the \
             paths it reads in `reads`, a workflow's `paths:` filter to start from, and what it \
             sets in `env`; in `[install]`, the install CI runs and a path it makes. Then run \
             `jtac check`.",
            plain(&slashes(&policy))
        ),
        "To take the hook out: `jtac init --solo --remove`.".to_owned(),
    ];
    Ok(done(dry, steps, next))
}

/// Takes out the config entry, the one hook setup writes.
fn remove(repo: &Path, store: &Store, dry: bool) -> Result<Done, Refusal> {
    let mut next = Vec::new();
    let local = hookfile::commands(repo, true)?;
    let did = if local.iter().any(|c| hookfile::foreign(c)) {
        next.push(format!(
            "`hook.{CONFIG_NAME}` in this clone's git config runs something other than jtac, \
             so it was left as it is."
        ));
        "kept"
    } else if local.is_empty() {
        "absent"
    } else {
        if !dry {
            let section = format!("hook.{CONFIG_NAME}");
            run(repo, &["config", "--local", "--remove-section", &section])?;
        }
        "removed"
    };
    next.push(format!(
        "The policy, the checks' results and the ledger stay in {}: delete it to remove them \
         too.",
        plain(&slashes(store.dir()))
    ));
    let config = format!("hook.{CONFIG_NAME} in this clone's git config");
    Ok(done(dry, vec![step("hook", did, config)], next))
}

/// Whether `want` is in the clone's config and git runs it. Config only: the hooks
/// directory's `pre-push` is its owners', the repository's gate among them, whose `jtac init`
/// writes the same bytes setup would, so setup never writes or deletes one. A `hook.jtac`
/// that runs anything else is someone's own, by that name.
fn placed(repo: &Path, want: &str) -> Result<bool, Refusal> {
    if !hookfile::config_hooks(repo)? {
        return Err(old_git());
    }
    let every = hookfile::commands(repo, false)?;
    if let Some(other) = every.iter().find(|c| hookfile::foreign(c)) {
        return Err(taken(other));
    }
    Ok(!hookfile::commands(repo, true)?.is_empty() && live(repo, want)?)
}

/// Whether git runs `want` at a push: it lists the hook, and the command it takes for it,
/// the last one it reads, is `want`.
fn live(repo: &Path, want: &str) -> Result<bool, Refusal> {
    let last = hookfile::commands(repo, false)?.pop();
    Ok(hookfile::listed(repo)? && last.as_deref() == Some(want))
}

fn configure(repo: &Path, want: &str) -> Result<(), Refusal> {
    for (k, value) in [("command", want), ("event", "pre-push")] {
        let key = format!("hook.{CONFIG_NAME}.{k}");
        run(repo, &["config", "--local", "--replace-all", &key, value])?;
    }
    Ok(())
}

fn run(repo: &Path, args: &[&str]) -> Result<(), Refusal> {
    git(repo, args)
        .map(drop)
        .map_err(|e| Refusal::repository(&e.into()))
}

/// What init would write for the tree, as version 3, so a check can name what it reads.
fn starter(repo: &Path) -> Result<String, Refusal> {
    let detected = detect::detect(repo, detect::Again::Init)?;
    let mut policy = jtac_policy::default_policy(&detected);
    policy.version = 3;
    let text = |name: &str| std::fs::read_to_string(repo.join(name)).ok();
    policy.install =
        (detected.javascript.as_ref()).and_then(|js| Install::for_tree(js.runner, &text));
    Ok(format!(
        "# This clone's own gate: no commit holds it, and nothing of it leaves this machine.\n\
         # The checks are what jtac found in the tree; make them the ones CI runs.\n{}",
        jtac_policy::to_toml(&policy)
    ))
}

fn step(what: &'static str, did: &'static str, at: String) -> Step {
    Step { what, did, at }
}

fn done(dry: bool, steps: Vec<Step>, next: Vec<String>) -> Done {
    Done {
        v: V,
        command: "init",
        mode: "solo",
        dry_run: dry,
        steps,
        next,
    }
}

fn text(d: &Done) -> String {
    let mut s = String::new();
    let would = |did: &'static str| match (d.dry_run, did) {
        (true, "wrote") => "would write",
        (true, "removed") => "would remove",
        (_, did) => did,
    };
    for step in &d.steps {
        let at = plain(&step.at);
        s.push_str(&format!("{:<12} {:<6} {at}\n", would(step.did), step.what));
    }
    for line in &d.next {
        s.push_str(&format!("next: {line}\n"));
    }
    s
}

/// The repository has a gate; this one would be read by nothing.
fn teams() -> Refusal {
    Refusal::new(
        "this repository holds `.jtac/policy.toml`, so its own gate runs here.",
        "A clone's own policy is read only where no commit holds one, so a file in `.git` \
         turns no team's gate off.",
        "Run `jtac init` for the repository's gate, or `jtac check` to use it.",
    )
}

/// Someone's own hook named `jtac` in git config.
fn taken(command: &str) -> Refusal {
    Refusal::new(
        format!(
            "`hook.{CONFIG_NAME}` in git config runs `{}`, which is not jtac's hook.",
            plain(command)
        ),
        "jtac does not take a hook over: replacing that command would switch its owner's \
         check off.",
        format!(
            "Rename it where `git config --show-origin --get-regexp '^hook\\.{CONFIG_NAME}\\.'` \
             says it is, as `git config --local --rename-section hook.{CONFIG_NAME} hook.mine` \
             does in this clone's config, then run `jtac init --solo` again."
        ),
    )
}

/// jtac's entry is written, and git does not run it.
fn unrun() -> Refusal {
    Refusal::new(
        format!(
            "jtac's hook is in this clone's git config as `hook.{CONFIG_NAME}`, and git does \
             not run it at a push."
        ),
        "Config elsewhere can switch a hook off or reset its events, and a worktree's \
         config can give it another command; a gate git does not run is not there, so setup \
         does not say it is.",
        "Run `git hook list --show-scope pre-push` and `git config --show-origin \
         --get-regexp '^hook\\.'`, remove the line that stops it, then run `jtac init --solo` \
         again.",
    )
}

/// A git that runs no hook from config.
fn old_git() -> Refusal {
    let (major, minor) = CONFIG_HOOKS;
    Refusal::new(
        "this git runs no hook from its config, where `jtac init --solo` puts the clone's hook.",
        "The hooks directory is its owners': a tool that sets `core.hooksPath`, a person's own \
         `pre-push`, or the repository's gate, whose `jtac init` writes a file there. A clone's \
         setup leaves it to them.",
        format!("Install git {major}.{minor} or later, then run `jtac init --solo` again."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_has_three_parts() {
        for r in [teams(), taken("make lint"), unrun(), old_git()] {
            for part in [&r.what, &r.why, &r.how] {
                assert!(!part.trim().is_empty(), "{r:?}");
            }
            assert!(r.how.ends_with('.'), "{r:?}");
        }
    }
}
