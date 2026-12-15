//! `jtac init --solo` (DESIGN.md section 11.11): a clone's own gate where no commit holds a
//! policy, and `--remove` to take its hook out. Nothing it writes is in the work tree, so
//! `git status` shows none of it, and a hook another tool owns runs after jtac's
//! (`setup_leaves_git_status_empty_and_the_teams_hook_running`).

use std::path::{Path, PathBuf};

use jtac_checks::git::git;
use jtac_store::Store;
use serde::Serialize;

use super::{FILE, default_holds, holds};
use crate::cli::InitArgs;
use crate::hookfile::{self, CONFIG_HOOKS, CONFIG_NAME, Found, Install};
use crate::init::{slashes, write_new};
use crate::output::plain;
use crate::refuse::Refusal;
use crate::{Printed, detect, render, repo};

const V: u32 = 1;

/// Where the hook goes.
enum Place {
    /// `hook.jtac` in the clone's config; whether it is there already.
    Config(bool),
    /// The hooks directory's `pre-push`, and what to do there.
    File(PathBuf, Install),
}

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
    let head = repo::head(&repo).map_err(|e| Refusal::no_head(&e))?;
    if holds(&repo, &head)? || default_holds(&repo)? {
        return Err(teams());
    }
    let store = Store::open(&repo).map_err(Refusal::store)?;
    let exe = hookfile::exe()?;
    let done = match a.remove {
        true => remove(&repo, &store, a.dry_run)?,
        false => install(&repo, &store, &exe, a.dry_run)?,
    };
    let text = match a.json {
        true => render::json(&done)?,
        false => text(&done),
    };
    Ok(Printed::verdict(text, true))
}

fn install(repo: &Path, store: &Store, exe: &str, dry: bool) -> Result<Done, Refusal> {
    let policy = store.dir().join(FILE);
    let place = place(repo, exe)?;
    let mut steps = Vec::new();
    let at = slashes(&policy);
    match policy.exists() {
        true => steps.push(step("policy", "kept", at)),
        false => {
            if !dry {
                write_new("the clone's policy", &policy, &starter(repo)?)?;
            }
            steps.push(step("policy", "wrote", at));
        }
    }
    let config = format!("hook.{CONFIG_NAME} in this clone's git config");
    match place {
        Place::Config(true) => steps.push(step("hook", "kept", config)),
        Place::Config(false) => {
            if !dry {
                configure(repo, exe)?;
            }
            steps.push(step("hook", "wrote", config));
        }
        Place::File(path, Install::Keep) => steps.push(step("hook", "kept", slashes(&path))),
        Place::File(path, Install::Chmod) => {
            if !dry {
                hookfile::chmod(&path)?;
            }
            steps.push(step("hook", "wrote", slashes(&path)));
        }
        Place::File(path, _) => {
            if !dry {
                hookfile::write(&path, &hookfile::script(exe)?)?;
            }
            steps.push(step("hook", "wrote", slashes(&path)));
        }
    }
    let next = vec![
        format!(
            "Make the checks the ones CI runs: read `.github/workflows`, and in {} give each \
             job that can run here one `[checks.<id>]` with its whole command in `run`, the \
             paths it reads in `reads`, a workflow's `paths:` filter to start from, and what it \
             sets in `env`. Then run `jtac check`.",
            plain(&slashes(&policy))
        ),
        "To take the hook out: `jtac init --solo --remove`.".to_owned(),
    ];
    Ok(done(dry, steps, next))
}

fn remove(repo: &Path, store: &Store, dry: bool) -> Result<Done, Refusal> {
    let mut steps = Vec::new();
    let config = format!("hook.{CONFIG_NAME} in this clone's git config");
    match local(repo)? {
        true => {
            if !dry {
                let section = format!("hook.{CONFIG_NAME}");
                run(repo, &["config", "--local", "--remove-section", &section])?;
            }
            steps.push(step("hook", "removed", config));
        }
        false => steps.push(step("hook", "absent", config)),
    }
    let file = hookfile::dir(repo)?.join("pre-push");
    let mine =
        matches!(hookfile::read(&file)?, Found::File { bytes, .. } if hookfile::ours(&bytes));
    if mine {
        if !dry {
            std::fs::remove_file(&file)
                .map_err(|e| Refusal::init_io("the pre-push hook", &file, &e))?;
        }
        steps.push(step("hook", "removed", slashes(&file)));
    }
    let next = vec![format!(
        "The policy, the checks' results and the ledger stay in {}: delete it to remove them \
         too.",
        plain(&slashes(store.dir()))
    )];
    Ok(done(dry, steps, next))
}

/// Config where this git runs it, which no tool that owns the hooks directory takes back;
/// else the directory's `pre-push` where nothing else is.
fn place(repo: &Path, exe: &str) -> Result<Place, Refusal> {
    if hookfile::config_hooks(repo)? {
        let want = hookfile::command(exe);
        let there = local(repo)? && hookfile::entry(repo)? == Some((want, true));
        return Ok(Place::Config(there));
    }
    let hooks_path = repo::config(repo, "core.hooksPath").map_err(|e| Refusal::repository(&e))?;
    let path = hookfile::dir(repo)?.join("pre-push");
    let found = hookfile::read(&path)?;
    match (
        hooks_path,
        hookfile::judge(&found, &hookfile::script(exe)?, false),
    ) {
        (None, Some(install)) => Ok(Place::File(path, install)),
        _ => Err(old_git(&path)),
    }
}

/// Whether `hook.jtac` is in the clone's own config, the one `--remove` can take it from.
fn local(repo: &Path) -> Result<bool, Refusal> {
    let key = format!("hook.{CONFIG_NAME}.command");
    let args = ["config", "--local", "--get", &key];
    Ok(repo::probe(repo, &args, 1)
        .map_err(|e| Refusal::repository(&e))?
        .is_some())
}

fn configure(repo: &Path, exe: &str) -> Result<(), Refusal> {
    let key = |k: &str| format!("hook.{CONFIG_NAME}.{k}");
    run(
        repo,
        &[
            "config",
            "--local",
            &key("command"),
            &hookfile::command(exe),
        ],
    )?;
    run(
        repo,
        &[
            "config",
            "--local",
            "--replace-all",
            &key("event"),
            "pre-push",
        ],
    )
}

fn run(repo: &Path, args: &[&str]) -> Result<(), Refusal> {
    git(repo, args)
        .map(drop)
        .map_err(|e| Refusal::repository(&e.into()))
}

/// What init would write for the tree, as version 3, so a check can name what it reads.
fn starter(repo: &Path) -> Result<String, Refusal> {
    let mut policy = jtac_policy::default_policy(&detect::detect(repo, detect::Again::Init)?);
    policy.version = 3;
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

/// A git that runs no hook from config, and a hooks directory jtac cannot have to itself.
fn old_git(path: &Path) -> Refusal {
    let (major, minor) = CONFIG_HOOKS;
    Refusal::new(
        format!(
            "`{}` is another tool's, or in a directory another tool sets, and this git \
             runs no hook from config.",
            plain(&slashes(path))
        ),
        "jtac does not edit a hook it did not write, and git runs one file there: taking it \
         over would switch the other tool's checks off.",
        format!(
            "Install git {major}.{minor} or later, which runs jtac's hook from config before \
             that one, then run `jtac init --solo` again."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_has_three_parts() {
        for r in [
            teams(),
            old_git(Path::new("/workspace/example-app/.husky/pre-push")),
        ] {
            for part in [&r.what, &r.why, &r.how] {
                assert!(!part.trim().is_empty(), "{r:?}");
            }
            assert!(r.how.ends_with('.'), "{r:?}");
        }
    }
}
