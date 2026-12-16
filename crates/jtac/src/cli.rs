//! Arguments. clap owns `--help` and `--version`; every other refusal is the CLI's own
//! (`refuse`), so a command this release does not ship is refused in three parts.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// The `jtac` command line.
#[derive(Parser, Debug, PartialEq, Eq)]
#[command(
    name = "jtac",
    version,
    about = "Provenance and verification for AI-written code",
    disable_help_subcommand = true
)]
pub struct Cli {
    /// The command; none prints the version.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Every command the parser accepts; `init`, `check`, `ci`, `status`, `why`, `verify`,
/// `replay`, `audit`, `show`, `waive`, `because`, `ledger` and `hook` run in this release.
#[derive(Subcommand, Debug, PartialEq, Eq)]
pub enum Command {
    /// Set this repository up: signing key, local store, policy, the pre-push hook, the
    /// fetch refspec for evidence
    Init(InitArgs),
    /// Run the gate on HEAD: diff-integrity rules, the policy's checks, then the verdict;
    /// a pass writes a signed root
    Check(CheckArgs),
    /// The pull request gate: one verdict on HEAD from its merge base with the base branch,
    /// trust from the base, HEAD's root verified and compared; signs nothing, writes no root;
    /// exit 0 pass, 1 fail, 2 could not answer
    Ci(CiArgs),
    /// Whether a push would pass: HEAD's root, the unpushed commits, the last verdict
    Status(JsonArg),
    /// The last verdict's reasons, each with its rule, why it exists, and the next command
    Why(JsonArg),
    /// Signatures and chain of the roots over a range; exit 1 when a root is invalid
    Verify(VerifyArgs),
    /// Recompute one root's evidence, counts and verdict from the local nodes; exit 1 on a
    /// mismatch
    Replay(ReplayArgs),
    /// Coverage per commit over a range: covered, declared off, absent, with the totals
    Audit(RangeArgs),
    /// The root refs a push of the range would send, byte for byte
    Show(ShowArgs),
    /// The signed off-switch: waive one commit, or one rule under one path for up to 30 days
    Waive(WaiveArgs),
    /// The release gate: every commit since the previous release covered or declared off by
    /// a trusted root, attested in `jtac-release-v1`, or refused naming the commits
    Release(ReleaseArgs),
    /// The public proof: attack every control through its real path in a scratch
    /// repository; exit 1 when one does not hold
    Bench(JsonArg),
    /// What the diff-integrity rules would have said over merged history: one unit per
    /// first-parent commit, a summary of counts; writes nothing to the repository
    Backtest(BacktestArgs),
    /// Under a clone's own policy (DESIGN.md section 11.11): say why the change does what a
    /// push stopped on; the reason is kept in this clone's ledger
    Because(BecauseArgs),
    /// Under a clone's own policy: the pushes judged, the checks run and the reasons given
    /// lately
    Ledger(LedgerArgs),
    /// A git hook entry point; git runs it, `jtac init` installs it
    #[command(subcommand)]
    Hook(Hook),
    /// A command a later release ships.
    #[command(external_subcommand)]
    Other(Vec<String>),
}

/// `jtac init` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct InitArgs {
    /// Print everything init would write and write nothing
    #[arg(long)]
    pub dry_run: bool,
    /// The remote that gets the evidence refspec, when there is more than one and none is
    /// `origin`
    #[arg(long, value_name = "NAME")]
    pub remote: Option<String>,
    /// Keep a pre-push hook jtac did not write, unread: you added jtac's lines to it
    #[arg(long)]
    pub keep_hook: bool,
    /// Register the advisory tool-call hook with this agent (`claude-code`), in its
    /// per-clone settings file
    #[arg(long, value_name = "NAME")]
    pub agent: Option<String>,
    /// Write this forge's CI workflow, the first `.jtac/signers` and a CI key (`github`)
    #[arg(long, value_name = "FORGE")]
    pub ci: Option<String>,
    /// With `--ci`: a check the policy init writes reads from CI at the merge and no gate
    /// runs, as `<id>=<workflow path>[:<job>]`; once for each
    #[arg(long, value_name = "CHECK", requires = "ci")]
    pub read: Vec<String>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
    /// Print only the policy init would write for a tree that holds none, as the file's
    /// text, and write nothing: `jtac init --print-policy > FILE`; takes no other flag
    #[arg(
        long,
        conflicts_with_all = ["dry_run", "remote", "keep_hook", "agent", "ci", "read", "json"]
    )]
    pub print_policy: bool,
    /// Give this clone a gate of its own, where no commit holds a policy: nothing of it is
    /// committed, pushed or shown by `git status`
    #[arg(
        long,
        conflicts_with_all = ["remote", "keep_hook", "agent", "ci", "read", "print_policy"]
    )]
    pub solo: bool,
    /// With `--solo`: take jtac's hook out of this clone; the policy and the ledger stay
    #[arg(long, requires = "solo")]
    pub remove: bool,
}

/// The hooks git can call. Stdout is the protocol wire; diagnostics go to stderr.
#[derive(Subcommand, Debug, PartialEq, Eq)]
pub enum Hook {
    /// The push gate: git writes one `<local ref> <local oid> <remote ref> <remote oid>`
    /// line per ref to stdin
    PrePush {
        /// The remote's name, or its URL when it has none
        remote: String,
        /// The remote's URL
        url: String,
    },
    /// The advisory on an agent's proposed command: the agent's hook JSON on stdin, a
    /// note on stdout, never a block
    PreTool {
        /// Which agent's wire to speak: `claude-code`
        agent: String,
    },
}

/// `jtac check` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct CheckArgs {
    /// Under a clone's own policy (DESIGN.md section 11.11): run these checks and no others
    #[arg(value_name = "ID", conflicts_with = "from")]
    pub checks: Vec<String>,
    /// Print the verdict with its reasons and write nothing; the only mode that runs on a
    /// dirty tree
    #[arg(long)]
    pub preview: bool,
    /// Run every check, whatever an earlier run passed
    #[arg(long, conflicts_with = "from")]
    pub fresh: bool,
    /// Under a clone's own policy: run every check due, where by default the first failure
    /// that would stop the push ends the run
    #[arg(long, conflicts_with = "from")]
    pub keep_going: bool,
    /// Under a clone's own policy: then run these checks, or each that failed on this change,
    /// on origin's default branch in a work tree beside this one, to show whether they fail
    /// without the change
    #[arg(long, conflicts_with = "from")]
    pub before: bool,
    /// Diff from the merge base of REV and HEAD instead of the nearest covered ancestor,
    /// the upstream, or the default branch
    #[arg(long, value_name = "REV")]
    pub base: Option<String>,
    /// The merge job: HEAD is the commit the forge made for the pull request whose head is
    /// REV; the root records what the head had, is signed in the CI namespace, and `--base`
    /// is the branch's old tip
    #[arg(
        long,
        value_name = "REV",
        requires = "base",
        conflicts_with = "preview"
    )]
    pub from: Option<String>,
    /// With `--from`: the results file the forge adapter wrote for HEAD, from which each
    /// check the policy reads from CI takes its result
    #[arg(long, value_name = "FILE", requires = "from", requires = "branch")]
    pub results: Option<PathBuf>,
    /// With `--results`: the branch the job runs for, by the short name the forge reports
    #[arg(long, value_name = "NAME", requires = "results")]
    pub branch: Option<String>,
    /// Push the root HEAD stands with, and under `--from` the head's root when it agreed, to
    /// REMOTE through the hook's guard; a push that fails warns
    #[arg(long, value_name = "REMOTE", conflicts_with = "preview")]
    pub push: Option<String>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac because` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct BecauseArgs {
    /// The reason, in one sentence: it is kept for every finding that has none yet
    #[arg(value_name = "REASON")]
    pub reason: String,
    /// Say it of this string instead, that it is no credential: a person's to say, in a
    /// terminal no agent runs in. The place is as the push named it
    #[arg(long, value_name = "COMMIT:PATH:LINE")]
    pub secret: Option<String>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac ledger` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct LedgerArgs {
    /// How far back to go
    #[arg(long, value_name = "N", default_value_t = 7)]
    pub days: u32,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac ci` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct CiArgs {
    /// The base branch: the rules diff from its merge base with HEAD, and its `.jtac/signers`
    /// is the trust
    #[arg(long, value_name = "REV")]
    pub base: String,
    /// An allowed-signers file instead of `.jtac/signers` in REV's tree
    #[arg(long, value_name = "FILE")]
    pub signers: Option<PathBuf>,
    /// Fail when HEAD has no root, or one this gate cannot compare
    #[arg(long)]
    pub require_local_root: bool,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac waive` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct WaiveArgs {
    /// The commit to turn the gate off for; its root reads `declared_off`
    #[arg(value_name = "REV")]
    pub rev: Option<String>,
    /// The CI gate, not the local one: REV was merged without CI's root, on purpose; the root
    /// `jtac check` writes on REV carries the reason and the CI gate reads declared off
    #[arg(long, requires = "rev")]
    pub ci: bool,
    /// The rule to waive, with `--path`; the root stays `covered`
    #[arg(long, value_name = "RULE")]
    pub rule: Option<String>,
    /// The path prefix the rule is waived under, whole components
    #[arg(long, value_name = "PREFIX")]
    pub path: Option<String>,
    /// How long a rule waiver runs from now: `14d`, at most `30d`
    #[arg(long, value_name = "DAYS")]
    pub expires: Option<String>,
    /// Why, verbatim, for every reader of the root
    #[arg(long, value_name = "TEXT")]
    pub reason: String,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac release <tag>` judges the range from the previous release; `--push` attests it and
/// sends the attestation; `--verify` reads the attestation the tag already has.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct ReleaseArgs {
    /// The tag's short name.
    #[arg(value_name = "TAG")]
    pub tag: String,
    /// Where the range starts; default the nearest earlier release whose attestation the
    /// tag's tree trusts, and with none the command refuses.
    #[arg(long, value_name = "REV", conflicts_with = "verify")]
    pub from: Option<String>,
    /// A `SHA256SUMS` file whose lines the attestation names as artifacts.
    #[arg(long, value_name = "FILE", conflicts_with = "verify")]
    pub sums: Option<PathBuf>,
    /// Every first-parent commit must be covered or declared off under the CI gate.
    #[arg(long, conflicts_with = "verify")]
    pub require_ci: bool,
    /// Sign, store and push the attestation to this remote.
    #[arg(long, value_name = "REMOTE", conflicts_with = "verify")]
    pub push: Option<String>,
    /// Verify the attestation the tag has instead of writing one.
    #[arg(long)]
    pub verify: bool,
    /// Trust this file instead of `.jtac/signers` in the tag's tree; a verifier's own, so
    /// it never decides what is signed.
    #[arg(long, value_name = "FILE", conflicts_with = "push")]
    pub signers: Option<PathBuf>,
    /// Machine-readable output.
    #[arg(long)]
    pub json: bool,
}

/// `jtac verify` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct VerifyArgs {
    /// What `git rev-list` reads: `A..B`, `A...B`, a rev for its whole history; HEAD when
    /// none
    #[arg(value_name = "RANGE")]
    pub range: Vec<String>,
    /// An allowed-signers file instead of `.jtac/signers` at HEAD
    #[arg(long, value_name = "FILE")]
    pub signers: Option<PathBuf>,
    /// Exit 1 on an absent commit as well as on an invalid root
    #[arg(long)]
    pub require_coverage: bool,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac replay` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct ReplayArgs {
    /// The commit whose root, or with `--record` failure record, to replay
    #[arg(value_name = "COMMIT")]
    pub commit: String,
    /// Replay the commit's failure record, which holds when its verdict fails again
    #[arg(long)]
    pub record: bool,
    /// An allowed-signers file instead of `.jtac/signers` at HEAD
    #[arg(long, value_name = "FILE")]
    pub signers: Option<PathBuf>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac audit` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct RangeArgs {
    /// What `git rev-list` reads: `A..B`, `A...B`, a rev for its whole history; HEAD when
    /// none
    #[arg(value_name = "RANGE")]
    pub range: Vec<String>,
    /// An allowed-signers file instead of `.jtac/signers` at HEAD
    #[arg(long, value_name = "FILE")]
    pub signers: Option<PathBuf>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac show` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct ShowArgs {
    /// What `git rev-list` reads; the upstream to HEAD when none: what the next push carries
    #[arg(value_name = "RANGE")]
    pub range: Vec<String>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// `jtac backtest` flags.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct BacktestArgs {
    /// What `git rev-list` reads, walked first-parent: `A..B`, `A...B`, a rev for its whole
    /// history
    #[arg(value_name = "RANGE", required = true)]
    pub range: Vec<String>,
    /// A policy file of your own instead of `.jtac/policy.toml` in the range's newest commit;
    /// pin a range with more than one tip this way
    #[arg(long, value_name = "FILE")]
    pub policy: Option<PathBuf>,
    /// Write one JSON line per unit, with paths and messages, to FILE, which must not exist
    #[arg(long, value_name = "FILE")]
    pub rows: Option<PathBuf>,
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

/// The one flag `status`, `why` and `bench` take.
#[derive(Args, Debug, PartialEq, Eq)]
pub struct JsonArg {
    /// Print the structure the text is rendered from, as JSON
    #[arg(long)]
    pub json: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(results: Option<&str>, branch: Option<&str>) -> CheckArgs {
        CheckArgs {
            checks: Vec::new(),
            preview: false,
            fresh: false,
            keep_going: false,
            before: false,
            base: Some("def".into()),
            from: Some("abc".into()),
            results: results.map(Into::into),
            branch: branch.map(Into::into),
            push: Some("origin".into()),
            json: false,
        }
    }

    /// DESIGN.md section 15.2: the results file is the merge job's, and selection needs
    /// the branch it is read for.
    #[test]
    fn a_results_file_and_its_branch_come_together_and_only_with_from() {
        let job = ["jtac", "check", "--from", "abc", "--base", "def"];
        let with = |more: &[&'static str]| Cli::try_parse_from(job.iter().chain(more));
        let read = ["--results", "runs.json", "--branch", "main"];
        let cli = with(&[&read[..], &["--push", "origin"]].concat()).unwrap();
        let want = merge(Some("runs.json"), Some("main"));
        assert_eq!(cli.command, Some(Command::Check(want)));
        assert!(with(&read[..2]).is_err(), "--results without --branch");
        assert!(with(&read[2..]).is_err(), "--branch without --results");
        let local = ["jtac", "check"].iter().chain(&read);
        assert!(Cli::try_parse_from(local).is_err(), "no --from");
    }

    /// `--ci` needs a commit; `--push` never rides with `--preview`.
    #[test]
    fn a_ci_waiver_and_a_push_without_from_parse() {
        let cli = Cli::try_parse_from(["jtac", "waive", "HEAD", "--ci", "--reason", "x"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Waive(WaiveArgs { ci: true, .. }))
        ));
        assert!(Cli::try_parse_from(["jtac", "waive", "--ci", "--reason", "x"]).is_err());
        assert!(Cli::try_parse_from(["jtac", "check", "--preview", "--push", "origin"]).is_err());
    }

    #[test]
    fn print_policy_takes_no_other_init_flag() {
        assert!(Cli::try_parse_from(["jtac", "init", "--print-policy"]).is_ok());
        for other in [
            &["--dry-run"][..],
            &["--remote", "up"],
            &["--keep-hook"],
            &["--agent", "claude-code"],
            &["--ci", "github"],
            &["--json"],
        ] {
            let args = [&["jtac", "init", "--print-policy"], other].concat();
            assert!(Cli::try_parse_from(&args).is_err(), "{other:?}");
        }
    }

    #[test]
    fn before_names_checks_and_is_not_the_merge_jobs() {
        let cli = Cli::try_parse_from(["jtac", "check", "web", "--before", "--fresh"]).unwrap();
        let Some(Command::Check(a)) = cli.command else {
            panic!("not a check");
        };
        assert_eq!(
            (a.checks, a.before, a.fresh),
            (vec!["web".to_owned()], true, true)
        );
        let merge = ["jtac", "check", "--before", "--from=a", "--base=b"];
        assert!(Cli::try_parse_from(merge).is_err());
    }

    #[test]
    fn check_flags_parse_and_unknown_commands_land_in_other() {
        let cli = Cli::try_parse_from(["jtac", "check", "--preview", "--base", "main", "--json"])
            .unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Check(CheckArgs {
                preview: true,
                base: Some("main".into()),
                from: None,
                push: None,
                json: true,
                ..merge(None, None)
            }))
        );
        let cli = Cli::try_parse_from([
            "jtac", "check", "--from", "abc", "--base", "def", "--push", "origin",
        ])
        .unwrap();
        assert_eq!(cli.command, Some(Command::Check(merge(None, None))));
        assert!(Cli::try_parse_from(["jtac", "check", "--from", "abc"]).is_err());
        assert!(Cli::try_parse_from(["jtac", "check", "--push", "origin"]).is_ok());
        assert!(
            Cli::try_parse_from(["jtac", "check", "--from", "a", "--base", "b", "--preview"])
                .is_err()
        );
        let cli = Cli::try_parse_from(["jtac", "status", "--json"]).unwrap();
        assert_eq!(cli.command, Some(Command::Status(JsonArg { json: true })));
        let cli = Cli::try_parse_from(["jtac", "why"]).unwrap();
        assert_eq!(cli.command, Some(Command::Why(JsonArg { json: false })));
        let cli = Cli::try_parse_from(["jtac", "init", "--dry-run", "--remote", "up"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Init(InitArgs {
                dry_run: true,
                remote: Some("up".into()),
                keep_hook: false,
                agent: None,
                ci: None,
                read: Vec::new(),
                json: false,
                print_policy: false,
                solo: false,
                remove: false,
            }))
        );
        let cli = Cli::try_parse_from(["jtac", "hook", "pre-tool", "claude-code"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Hook(Hook::PreTool {
                agent: "claude-code".into()
            }))
        );
        let cli = Cli::try_parse_from(["jtac", "hook", "pre-push", "origin", "x.git"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Hook(Hook::PrePush {
                remote: "origin".into(),
                url: "x.git".into(),
            }))
        );
        assert!(Cli::try_parse_from(["jtac", "hook", "pre-push"]).is_err());
        let cli = Cli::try_parse_from(["jtac", "policy", "--reason", "x"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Other(vec![
                "policy".into(),
                "--reason".into(),
                "x".into()
            ]))
        );
        let cli = Cli::try_parse_from(["jtac", "bench", "--json"]).unwrap();
        assert_eq!(cli.command, Some(Command::Bench(JsonArg { json: true })));
        let cli =
            Cli::try_parse_from(["jtac", "waive", "HEAD", "--expires", "3d", "--reason", "x"])
                .unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Waive(WaiveArgs {
                rev: Some("HEAD".into()),
                ci: false,
                rule: None,
                path: None,
                expires: Some("3d".into()),
                reason: "x".into(),
                json: false,
            }))
        );
        let cli = Cli::try_parse_from([
            "jtac",
            "verify",
            "--require-coverage",
            "--signers",
            "s",
            "main..HEAD",
            "^v1",
        ])
        .unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Verify(VerifyArgs {
                range: vec!["main..HEAD".into(), "^v1".into()],
                signers: Some("s".into()),
                require_coverage: true,
                json: false,
            }))
        );
        let cli = Cli::try_parse_from([
            "jtac",
            "ci",
            "--base",
            "origin/main",
            "--signers",
            "s",
            "--require-local-root",
        ])
        .unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Ci(CiArgs {
                base: "origin/main".into(),
                signers: Some("s".into()),
                require_local_root: true,
                json: false,
            }))
        );
        assert!(Cli::try_parse_from(["jtac", "ci"]).is_err());
        let cli = Cli::try_parse_from(["jtac", "replay", "HEAD", "--record", "--json"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Replay(ReplayArgs {
                commit: "HEAD".into(),
                record: true,
                signers: None,
                json: true,
            }))
        );
        assert!(Cli::try_parse_from(["jtac", "replay"]).is_err());
        assert!(Cli::try_parse_from(["jtac", "audit", "--all"]).is_err());
        let cli = Cli::try_parse_from(["jtac", "show"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Show(ShowArgs {
                range: Vec::new(),
                json: false,
            }))
        );
        assert!(Cli::try_parse_from(["jtac", "check", "--nope"]).is_err());
    }

    #[test]
    fn release_takes_a_tag_and_verify_excludes_the_writing_flags() {
        let cli = Cli::try_parse_from([
            "jtac",
            "release",
            "v0.2.8",
            "--from",
            "v0.2.7",
            "--sums",
            "SHA256SUMS",
            "--require-ci",
            "--push",
            "origin",
            "--json",
        ])
        .unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Release(ReleaseArgs {
                tag: "v0.2.8".into(),
                from: Some("v0.2.7".into()),
                sums: Some("SHA256SUMS".into()),
                require_ci: true,
                push: Some("origin".into()),
                verify: false,
                signers: None,
                json: true,
            }))
        );
        let cli = Cli::try_parse_from(["jtac", "release", "v0.2.8", "--signers", "s"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Release(ReleaseArgs {
                signers: Some(_),
                ..
            }))
        ));
        assert!(
            Cli::try_parse_from(["jtac", "release", "v0.2.8", "--signers", "s", "--push", "o"])
                .is_err(),
            "an override trust file never decides what is signed"
        );
        let cli = Cli::try_parse_from(["jtac", "release", "v0.2.8", "--verify"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Release(ReleaseArgs { verify: true, .. }))
        ));
        assert!(Cli::try_parse_from(["jtac", "release"]).is_err());
        for flag in [
            &["--push", "origin"][..],
            &["--from", "x"],
            &["--sums", "f"],
            &["--require-ci"],
        ] {
            let mut args = vec!["jtac", "release", "v1", "--verify"];
            args.extend(flag);
            assert!(Cli::try_parse_from(args).is_err(), "{flag:?}");
        }
    }

    #[test]
    fn backtest_needs_a_range_and_takes_a_policy_and_a_rows_file() {
        let cli = Cli::try_parse_from([
            "jtac",
            "backtest",
            "main~50..main",
            "--policy",
            "p.toml",
            "--rows",
            "r.jsonl",
            "--json",
        ])
        .unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Backtest(BacktestArgs {
                range: vec!["main~50..main".into()],
                policy: Some("p.toml".into()),
                rows: Some("r.jsonl".into()),
                json: true,
            }))
        );
        assert!(Cli::try_parse_from(["jtac", "backtest"]).is_err());
        assert!(Cli::try_parse_from(["jtac", "backtest", "HEAD", "--rows"]).is_err());
    }

    #[test]
    fn because_needs_a_reason_and_the_ledger_goes_back_a_week() {
        let cli = Cli::try_parse_from(["jtac", "because", "gone with the feature"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Because(BecauseArgs {
                reason: "gone with the feature".into(),
                secret: None,
                json: false,
            }))
        );
        assert!(Cli::try_parse_from(["jtac", "because"]).is_err());
        let cli = Cli::try_parse_from(["jtac", "ledger"]).unwrap();
        assert_eq!(
            cli.command,
            Some(Command::Ledger(LedgerArgs {
                days: 7,
                json: false,
            }))
        );
    }

    #[test]
    fn init_ci_names_a_forge_and_needs_a_value() {
        let cli = Cli::try_parse_from(["jtac", "init", "--ci", "github"]).unwrap();
        let Some(Command::Init(a)) = cli.command else {
            panic!("init")
        };
        assert_eq!(a.ci.as_deref(), Some("github"));
        assert!(Cli::try_parse_from(["jtac", "init", "--ci"]).is_err());
    }
}
