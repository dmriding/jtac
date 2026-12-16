# Changelog

Keep a Changelog style, semver pre-1.0 as described in `docs/RELEASING.md`. Every pull request
bumps the version and adds its entries under Unreleased, tagged with that version. A release pull
request moves them under a dated heading and bumps nothing, unless a spent tag holds the version.

## [Unreleased]

### Added

- (0.2.38) `jtac init --print-policy` prints only the policy init writes for a tree that
  holds none, as the file's text, and writes nothing (`DESIGN.md` section 11.7). It takes
  no other flag and reads no key, hook or remote, so it runs in any work tree: `jtac init
  --print-policy > ../backtest-policy.toml` is the file `jtac backtest --policy` starts
  from, and the no-policy refusal says so.
- (0.2.38) The `jtac backtest` summary gives the share that would block a second time with
  the findings marked `preexisting` left out, `blocking_not_preexisting` and its per mille
  in `--json` (section 11.10): the rate an existing tree needs before a cap gates it.
- (0.2.49) Policy version 3 (`DESIGN.md` section 10.4): `reads` names the files a check
  reads, and `jtac check` reruns it only when one of them changed, on any branch or
  worktree of the clone; `files.unchecked` names the files that are no check's; `env`
  sets a check's variables. CI takes no such pass, and `jtac check --fresh` takes none.
  Version 1 and 2 files read as they did; a gate older than 0.2.49 refuses a version 3
  file, so move every gate first. A pass kept before 0.2.49 is not taken: each check runs
  once after the upgrade.
- (0.2.50) A clone may hold a gate of its own (`DESIGN.md` section 11.11): where no commit
  holds a policy, `<git common dir>/jtac/policy.toml` is one. The `pre-push` hook then
  stops a push that carries a secret, or whose change touches the files of a required
  check that failed or has not run. `jtac check` runs what is left to run on what is on
  disk, before or after the commit, and `jtac check <id>` runs one check. It needs no key,
  signs nothing and sends nothing.
- (0.2.50) `jtac because "<reason>"` says why a change does what a clone's own gate
  stopped its push on, a test gone or a warning silenced; with `--secret`, that one
  string is no credential, which a person runs: an agent session is refused, on its
  marker alone. `jtac ledger` counts the pushes judged, the checks run and the reasons
  given in that clone.
- (0.2.51) `jtac init --solo` sets up a clone's own gate (`DESIGN.md` section 11.11):
  the policy from what detection finds, and the hook in the clone's config, git 2.54 or
  later, where a tool that owns `core.hooksPath` keeps its own hook; setup says it is in
  only once `git hook list` names it. `git status` shows none of it;
  `jtac init --solo --remove` takes the hook out.
- (0.2.52) Under a clone's own gate, `jtac check` runs first the checks whose last run
  failed, then the quickest, and ends at the first failure that would stop the push, naming
  what did not run; `--keep-going` runs them all (`DESIGN.md` section 11.11).
- (0.2.54) Policy version 3 takes `[install]` (`DESIGN.md` section 10.4): `run` installs and
  `makes` names the paths that exist once it has. In a work tree that lacks one, no check
  runs: under the clone's own gate `jtac check` refuses and the push names the install, and
  the team gate, the pull request job and the merge job refuse. `jtac init --solo` writes the
  install a JavaScript lockfile implies.
- (0.2.55) Under a clone's own gate, `jtac check --before [id]...` runs each check named, or
  each that failed on this change, on origin's default branch too, in a work tree beside the
  clone that jtac installs and keeps; a failure there lets the push through, for this change
  alone (`DESIGN.md` section 11.11). A check's `before_env` hands that run `{base}` and
  `{head}` (section 10.4).
- (0.2.56) Under a clone's own gate, the stop of a check that keeps failing, over runs and
  edits to what it reads, says so and starts its fix with `jtac check --before <id>`
  (`DESIGN.md` section 11.11); it still stops the push. In `jtac ledger --json` a run here
  gains `check` and `files`, and a check line what `--before` came to on main (`main`) and
  at which commit (`base`).

### Changed

- (0.2.38) A refusal of `jtac backtest`'s own names the run again with every flag it was
  given, `--policy`, `--rows` and `--json`, the unreadable range's among them; before, the
  command it printed dropped them. A shallow cut refuses before any unit is judged, not
  after the rest of the range ran.
- (0.2.39) Dependencies: clap 4.6.10, regex 1.13.2, globset 0.4.22, toml 1.2.3, shuck-ast
  and shuck-parser 0.2.11. With toml 1.2.3 the refusal of a policy key nested too deep
  names its line and column from the second level past the parser's limit; before, it
  never named a position.
- (0.2.40) Dependencies: jiff 1.0.3.
- (0.2.41) A debug build compiles `sha2` optimized, which takes seconds off each run of a
  debug binary that signs.
- (0.2.42) CI: the Windows test run is split over four runners with `cargo nextest`, behind
  the required `test-windows` job.
- (0.2.43) Design: signer roles, `DESIGN.md` section 15.3 and decisions 70 to 74. No code
  changes.
- (0.2.44) Signer roles, first half (M23a): `jtac check` and `jtac status` judge a stored
  waiver's signer with the `.jtac/signers` of the commit `origin/HEAD` names, and withhold a
  waiver whose key that file does not let sign in `jtac-lever-v1`. A withheld waiver is
  printed with its reason and carried in no root; where its finding blocks, `check` fails.
  With no such file, or no `origin/HEAD`, waivers apply as before, with a note. Every reader
  that judges a waiver, `ci`, the merge job, `verify`, `audit` and `release` among them,
  judges it one way. Waiver rows in `--json` gain `counted` and `withheld` (a code,
  `root-untrusted`, `after-uncovered`, `not-permitted` or `unknown-signer`, and the reason);
  `release` prints its waivers. Expired stored waivers are skipped before any signature
  check. A refusal of `.jtac/signers` names the commit it was read at, not HEAD.
- (0.2.45) Signer roles, second half (M23b): `jtac waive` signs with the key
  `jtac.waivekey` names in git config, spelled as `jtac.signingkey` is, and with the root's
  key where it is unset. It judges the waiver it signed as `check` would, under the
  `.jtac/signers` of the commit `origin/HEAD` names; where that file does not let the key
  waive, it prints a three-part note on stderr and `counts  no` on stdout, and `--json`
  gains `counted` and `withheld`. The waiver is kept either way. A hardware key signs a
  waiver through the agent alone, from a copy of its `.pub` with no handle file beside it;
  named by a file without the `.pub` suffix, it is refused, naming `ssh-add`. A signing
  refusal names the git config entry that named the key, the command to run again, and
  ssh-keygen's last line, which says why; before, every one named `jtac.signingkey`, `jtac
  check`, and ssh-keygen's first line, a progress line when the signing itself failed.
- (0.2.46) The presence flag (M24): a waiver signed by a hardware key counts only where its
  signature carries the user-presence flag, read by jtac from the one armored block
  ssh-keygen verified, since ssh-keygen checks the signature and not the flags. A key is a
  token's where ssh-keygen names its type `ED25519-SK` or `ECDSA-SK`. Every reader that
  judges a waiver withholds one without the flag as `no-presence`, and one whose flags it
  cannot read as `flags-unread`: a signature type other than the two, text after the END
  line, or a certificate. Waiver rows in `--json` gain `touched`, and text rows print
  `(touched)` beside the signer. `jtac waive`'s note names the rule and the key to sign
  with for each reason. Test signatures come from OpenSSH's test authenticator
  through `crates/jtac/tests/fixtures/presence.sh`.
- (0.2.47) Dependencies: base64 0.23.1, jiff 1.1.0, process-wrap 11.0.0, serde 1.0.230,
  serde_json 1.0.157 (RUSTSEC-2026-0649, 0650 and 0659), sha2 0.11.3, shuck-ast and
  shuck-parser 0.2.12.
- (0.2.53) Dependencies: jiff 1.1.1, process-wrap 11.1.0, similar 3.3.0. CI: the tests run
  on macOS too, in the `test-macos` job, which the merge job reads as `rust-test-macos`.
- (0.2.55) Under a clone's own gate, a run on main's files that did not run to its end, a
  timeout, a signal or a program that did not start, lets no failure of the change through.

### Fixed

- (0.2.48) `jtac init` prints other lines for a `pre-push` hook it did not write: they share
  git's ref lines with the rest of the hook. **If a hook of yours carries the old `exec`
  line, remove it and put these at the top:** after something that reads stdin, jtac had
  nothing left to judge and every push passed. Such a push now prints `judged nothing`.
- (0.2.48) `jtac check` no longer refuses the settings file `jtac init --agent claude-code`
  hides.
- (0.2.48) `jtac status` notes a clone where no `pre-push` hook runs, or one jtac did not
  write; before, it said a push would be refused where nothing would refuse it.
- (0.2.48) `jtac status` and `jtac why` print the last verdict of the work tree they run in;
  linked worktrees shared one.
- (0.2.50) `JT-SEC-001` knows GitLab, Hugging Face and PyPI tokens. A finding that quotes
  the line it is of, `JT-SUP-001`'s or `JT-CI-001`'s, no longer quotes one that holds a
  credential-shaped string.

## [0.2.37] - 2026-11-19

Policy version 2: a check is run by the gate or read from the repository's own CI. The
action in this release reads CI results, and `docs/CI.md` has the steps to adopt it. Each
entry describes the tree at its own version: a "yet" or a "not ready to adopt" in one is
closed by a later entry. Several change what a repository on a version 1 policy sees,
0.2.27 (readings that move), 0.2.31 (a failed merge is recorded) and 0.2.35 (the local
gate's base, and no root on a commit the default branch already holds) among them.

### Added

- (0.2.34) `jtac init --ci github --read <id>=<workflow path>[:<job>]`, once for each check,
  writes a version 2 policy that reads the named checks from CI (`DESIGN.md` section 15.2,
  M21, decision 68). init proposes none. The workflow it writes takes its trigger from the
  policy the tree will hold: where that reads a check from CI, the root job starts on
  `workflow_run` for each file the policy names, by the `name:` the file gives, with
  `actions: read`, and init prints the jobs to require, the tag rule and the every-push
  rule. Refused before any write: a named file not in the work tree, a workflow whose name
  init cannot write as it stands, and a policy already in the tree that lacks a named
  check, with the lines to add. `docs/CI.md` now says how to adopt with checks read from
  CI and how to move an adopted repository.
- (0.2.24) The pure half of reading a check from CI (`DESIGN.md` section 15.2, M20, decision
  61). No command reads a result yet, and every gate still refuses a policy that holds a
  `ci` check. `jtac-core` gains node version 3, a check node that holds `observed` in place
  of a run's fields; the results file, version 1, with its reader; and selection, which
  picks a `ci` check's result from the file: pending while any matching run is, missing
  when none matches or one lacks the job, else the worst outcome. The verdict counts a
  version 3 node only for its check's pin and commit, and a check node its check does not
  count now fails the verdict as `UncountedCheck`.
- (0.2.21) Policy version 2 is read (DESIGN.md section 15.2, M19). A check has `run`, as
  before, or `ci = { workflow = "<path>", job = "<name>" }`, which names the CI definition
  file and job its result is read from. No gate reads a CI result yet: `check`, `jtac ci`
  and `check --from` refuse to judge under a policy that holds a `ci` check, naming it. A
  version 1 file is read as before and keeps its hash. Refused with the three parts: `run`
  and `ci` together, neither, `timeout_secs` on a `ci` check, `ci` in a version 1 file, a
  `workflow` that is not one protected path spelled in full, and a `job` that is empty,
  past 255 bytes or not printable ASCII.

### Changed

- (0.2.37) README lists checks read from a repository's own CI among what works, where it
  stood under what is planned, and sends `check`'s base to `DESIGN.md` section 10.3 and its
  withheld root to section 11.1. README and `docs/CI.md` name exit 3 of
  `check --from --results`.
- (0.2.37) Three developer-facing texts (issues 138, 185, 187).
  - `jtac check`'s note for a clone that names no default branch has one command per
    state: `set-head` as before, the fetch that brings the branch first where the clone
    tracks single branches, and the rename where no remote is named `origin`, which got no
    note.
  - The `pre-push` refusal of a tip with no root names a pruning fetch as a cause: with
    the evidence refspec, `git fetch --prune` deletes a root the remote does not hold yet.
    `README.md` and `DESIGN.md` section 9.6 say so.
  - A commit pushed around the gate is described as absent unless a later root reaches
    it, which no rule promises, in the same refusal, `README.md` and `DESIGN.md`, where it
    read as absent for good.
- (0.2.36) Three leftovers of policy version 2 (issues 177, 182, 183).
  - `jtac replay <commit> --record` replays a failure record as `replay` does a root, and
    holds it when its verdict fails again. The output gains `document`; a root replayed
    beside a record, and the refusal for a commit that holds a record and no root, name
    `--record`.
  - `jtac show` prints the failure records the range's commits hold, apart from the refs a
    push sends; JSON gains `records`. The merge job's refusal of a standing record names
    `jtac show`.
  - `jtac init --ci github` reads a workflow that opens with one `---` line, and notes a
    kept `jtac.yml` that does not hold the `workflows:` line it would write under
    `workflow_run:`, where it tested for the text `workflow_run:` alone.
- (0.2.35) The local gate's base (`DESIGN.md` section 10.3, M22, decision 69). `jtac check`
  diffs from the merge base with the remote's default branch, the one `origin/HEAD` names,
  unless a covered ancestor of the branch's own is nearer the tip: a branch cut from a
  merge whose root has not landed is judged on its own commits, and so is one that merged
  the default branch in. `check` writes no root on a commit that branch already holds
  unless a commit waiver names it, and says how to go on; such a root made the merge job
  refuse. A clone whose `origin` names no default branch keeps the old base, with a note.
- (0.2.33) This repository's own policy is version 2 (M21). `rust-test` and
  `rust-test-windows` are read at the merge from the `coverage` and `test-windows` jobs of
  `.github/workflows/ci.yml`; the local gate and the pull request job run the other checks
  and name those two as CI's. The change touches `.jtac/`, so its own pull request and
  merge are judged under the version 1 policy; the next merge is the first to read a
  result. The binary is unchanged, and the action but for its version pin.
- (0.2.32) The GitHub action reads CI results (`DESIGN.md` section 15.2, M21, decision 67).
  Started by a `workflow_run` trigger, when a workflow the policy reads completes, the
  root job writes the results file from the forge's runs and passes it to
  `jtac check --from`. It judges the completed commit, a re-run's result among them, and
  every merge above the newest the CI gate reads, oldest first, and waits behind a result
  still running, so each merge root names its parent. The old tip of each push is the forge's push list's. The step
  that holds the CI key starts only for a push run of the default branch whose commit is
  on the fetched branch's first-parent line. The job needs `actions: read`.
  - `jtac check --from --results` exits 3, not 2, while a result it reads is still running,
    whatever else is missing; with none running, a missing result and every other
    refusal stay 2.
  - The action refuses while the remote holds a tag of the branch's name.
  - The action copies a `binary` input out of the work tree before it runs.
  - `jtac init --ci github` still writes the push trigger, so `docs/CI.md` keeps "not
    ready to adopt"; this repository's workflow is on the new one.

- (0.2.31) A failed merge verdict is recorded (`DESIGN.md` section 15.2, M20, decision 66;
  issue 161 note 13). `jtac check --from` whose verdict fails writes a failure record, the
  root it would have written with the state `failed`, signed by the CI key at
  `refs/jtac/failed/<xx>/<commit>` and sent by `--push` as a merge root is. It covers
  nothing. `--json` gains `record`. **Changed reading:** a merge CI failed, and every
  first-parent commit back to its old tip, reads CI `failed` where it read absent, and
  that merge takes no tree match from its head's root (decision 63), so one that read
  covered by tree reads absent.
  - `jtac audit` prints `ci failed:` with the check, the forge's word and the run, and
    `ci note:` beside a reading that outranks the record; `--json` rows gain `ci_record`.
    `jtac release` lists such a commit under `failed`. `jtac waive <merge> --ci` ships over
    it.
  - A re-run that passes writes the merge root and leaves the record; a re-run that fails
    after a root stands writes the record beside it.
  - A record on the tip that is not CI's own for this head is exit 2 with the ref named,
    from a job whose verdict failed and no other command. The remote's own, when it refuses
    the push, gets the same test.
  - `jtac check --from` refuses a tip whose first-parent line above the old tip holds a
    commit of the pull request's own, as a merge pushed with the pull request as its first
    parent leaves it, and names `jtac ci`; the action routes that push to `jtac ci` as it
    does a fast-forward.
  - The store's reason for a root or a failure record that does not read is one line, so
    the document's own text adds no line to a note or a refusal.
  - A ref on the tip that holds no root is refused as a standing root is, with the ref to
    delete; it was a store error.
- (0.2.30) The merge job reads a check from CI (`DESIGN.md` section 15.2, M20, decision 65;
  issue 161). `jtac check --from` takes `--results <file>`, the results file a forge adapter
  writes for the commit, and with it `--branch <name>`, the branch's short name as the forge
  reports it. Each check the policy reads from CI takes its result from that file and its
  node into the merge root, which is root version 3 with `observed`; the output lists each
  one with the forge's word and the run, as `observed` in `--json`. The merge and the pull
  request's commits then read covered. A failed verdict still writes nothing.
  **Still not ready to adopt:** the action passes no `--results` until the adapter that
  writes the file ships.
  - Every result is read before anything runs. A check that is missing or pending, a file
    that does not read, no file at all, or a `workflow` that is no regular file in the
    commit's tree answers 2 with the job's own command and writes nothing. Under a policy
    with no `ci` check the file is not opened.
  - A pull request whose head is itself a forge's merge under such a policy holds a CI root
    with results for its own commit. It compares `unverifiable` at both gates; before, it
    compared `disagreed` and failed the pull request job.
  - Under `--require-local-root`, `jtac ci`'s refusal of an unverifiable head root now takes
    its next step from the cause. For a merge job's root, one with `from` that a trusted CI
    key signed, it no longer says to delete the ref and run `jtac check`, which would have
    put a developer's root in its place.
  - A failed check read from CI is explained by the forge's word and the run, and names
    `jtac waive <merge> --ci` as the way to ship over it.
  - `jtac replay` holds a merge root's `observed` to the nodes read from CI in its store.
- (0.2.29) The local gate and `jtac ci` judge under a policy that reads a check from CI
  (`DESIGN.md` section 15.2, M20; issues 161 and 168). They run the `run` checks and the
  rules, count no `ci` check, and name each one: `unread` in `--json`, a line under
  `checks`, and `N left to CI` in the banner. `jtac check` writes root version 3 with those
  ids in `unread`; under a policy with no `ci` check the root stays version 2, byte for
  byte. Such a root is partial: `audit` prints `covered, ci unread`, and the hook, `status`
  and a commit waiver's carry take it as any developer root. **Not ready to adopt:**
  `check --from` reads no CI result yet, so under such a policy it answers 2 and writes no
  merge root, and no commit reads covered until it does.
  - `jtac replay` builds its facts by the root's shape, the `run` checks for a root
    without `from`, and holds that root to the policy in the tree it names: a CI result
    planted among its nodes fails the replay, and an `unread` that is not the tree's `ci`
    checks is a mismatch.
  - `replay`, `jtac ci` and `check --from` now answer 2 with the fetch named when a root's
    policy file is not in a partial clone, as `verify` and `release` do. The refusal names
    only the objects the answer turns on.
  - A policy file is read from a blob and nothing else, by the gate and by every reader:
    a tree entry that names a tag of a blob loaded a policy at the gate and read
    unreadable elsewhere, and is now refused as not a regular file.
  - `GIT_ICASE_PATHSPECS` and `GIT_GLOB_PATHSPECS` in the environment reach no git call.
    They made `audit`, `verify` and `release` name a fetch for a policy the clone held.
  - A policy is called not held only where git reports the object missing; a tree git
    cannot walk is unreadable.
- (0.2.28) `jtac release` reads a pull request merged around CI through the waiver on its
  merge (`DESIGN.md` section 16.3, decision 64, issue 169). A partial commit, one whose
  policy reads a check from CI and that holds the local gate's root alone, now passes and
  is listed as waived when it came in through a first-parent commit of the range whose own
  root carries a trusted CI waiver. Until now only the merge commit passed, and no command
  recovered the commits it brought in. A waiver on a merge off the first-parent line
  recovers nothing, and a tag on a pull request's own commit is refused as before. No
  repository holds a partial root yet, so no reading of an existing one moves. The output
  names the merge each such commit was read through, `through` in `--json`, and the `fix`
  line for a partial commit names the merge to waive. Stated limit: where the branch is
  fast-forwarded to a merge whose first parent is not its old tip, as a direct push or a
  forge that merges by fast-forward can land, the branch's own earlier partial commits
  read as the side that merge brought in, and its waiver reaches them; the fence is the
  forge making every commit on the branch.
- (0.2.27) The readers of root version 3 (`DESIGN.md` sections 9.5 and 15.2, M20, decisions
  58, 62 and 63). No gate writes one yet: every gate still refuses a policy that holds a
  `ci` check. `audit`, `verify` and `release` read each commit through the first root in
  section 9.5's order, where the order of the refs chose before, and the CI gate through
  its own documents: the commit's own root, then a CI root that reaches it. Readings that
  move in a repository of version 1 and 2 roots: of two roots that bear by one route the
  covered one is read before the declared off one; a trusted root is read before an unknown
  key's; a CI root stands for the CI gate only on its own first-parent line, so
  `release --require-ci` refuses a commit it covers by `covers` or by tree alone and passes
  one in its reach that holds a developer's root; and where no trust file is read the CI
  gate reads nothing. A root without `from` whose `unread` is not the `ci` checks of the
  policy in the tree it names is invalid; one under a `ci` check is partial: `audit` prints
  `covered, ci unread`, `verify --require-coverage` and `release` refuse it. A policy file
  a partial clone does not hold makes `verify` and `release` exit 2 naming the fetch, and
  `audit` print `policy not held`. `audit --json` rows carry `ci` wherever the CI gate
  reads the commit, with `ci_by` and `ci_note`; `verify` gains `partial` and
  `partial_commits`; `release` gains `partial` and `failed`.
- (0.2.26) `DESIGN.md` only, no behaviour (#159): decision 62, six readings of the CI gate
  settled before M20 builds its reader. The CI gate reads a commit's own root first, so a
  CI waiver signed on a commit stays its reading when a later tip's CI root reaches it. A
  failure record reaches the first-parent line a CI root does, so every commit of a failed
  rebase reads `failed`. A root counts for the CI gate only when its signer and every
  waiver it carries are trusted. A commit waiver's carry takes a partial root's tree match.
  Decision 58 names its third moved reading, a direct push whose tree a CI root judged.
- (0.2.25) Repository CI only, no behaviour (#163). The `signoff` check runs on
  `pull_request` from its own workflow, `signoff.yml`, with a read-only token. GitHub blocks
  `pull_request_target` from 2026-12-02 on a public repository with no Actions event policy;
  `accept` still runs on it. A changed base branch now re-runs the check.
- (0.2.23) `DESIGN.md` only, no behaviour (#156, #157): decisions 58 to 60, settled before
  M20 builds a reader. One order picks the root a commit is read through, for every reader;
  open question 15 is closed. The CI gate reads its own roots, a CI root covering its
  first-parent line back to its base, and never the root picked for the row. A CI check
  with two runs for one push takes the worst of them instead of refusing. A policy a
  partial clone lacks makes every command that judges a root answer 2 with the fetch
  named, where decision 57 read the root partial. Open question 16: a tag named as the
  branch.
- (0.2.22) `DESIGN.md` only, no behaviour (#153): section 15.2 gave a developer root that
  leaves a `ci` check out of `unread` two readings, and decided one of them from fields the
  signer writes. Decision 57: a reader asks the policy file in the tree the root names which
  checks are `ci`. A developer root under a policy with a `ci` check is partial, and one
  whose `unread` is not that list is invalid. A commit whose own policy holds a `ci` check
  is covered by a merge root alone, whatever developer root lists it. Which root a commit
  is read through when several bear on it is open question 15 (#156).
- (0.2.20) `DESIGN.md` only, no behaviour: section 5 states that the gate blocks the party
  that cannot get around it and records the party that can; section 15.2 and decisions 53 to
  56 design policy version 2, where a check is run by jtac or read from the team's own CI for
  the exact commit, node and root version 3, which carry where a result came from and which
  checks a gate did not read, and the failure record, which tells a merge whose checks
  failed from one never judged. Milestones M19 to M22 and open questions 11 to 14.

### Fixed

- (0.2.19) README links to the repository's own files by absolute URL. crates.io resolves a
  relative link against `crates/jtac`, so nine links on the 0.2.18 page are dead and the
  license link opens a symlink; that page stays as published, the next version's is right.

## [0.2.18] - 2026-11-14

### Added

- (0.2.15) `jtac backtest <range>` (DESIGN.md section 11.10, decision 51): the diff-integrity
  rules over merged history, one unit per first-parent commit judged against its first
  parent, under `--policy <file>` or the newest commit's `.jtac/policy.toml`, with no waiver,
  no adoption and no check run. The summary names the policy by hash and source, and beside
  that holds counts and rule ids only: units judged and skipped, the share that would block
  and the share with no finding, findings by rule and severity, units blocked by one rule
  alone, and the same by language. A `JT-SIZE-001`, `JT-SIZE-002` or `JT-CMT-001` finding
  says whether the before side already broke the same cap. `--rows <file>` writes each
  unit's findings as JSON lines and never replaces a file. Writes nothing to the repository;
  exit 0 when it ran, 2 when it could not.

### Changed

- (0.2.10) The release workflow names no start: `refs/jtac/releases/` holds v0.2.9, so
  `jtac release` chains from the previous attestation, and with none left refuses the tag
  rather than falling back to `--from v0.2.7`.
- (0.2.11) README states what v0.2.9 shipped and how this repository gates itself;
  `docs/RELEASING.md` states the admin bypass on the tag and `main` rulesets (#122); README
  and `docs/CI.md` claim only that pull request runs cannot reach the CI key, since `jtac init
  --ci github` keeps a local copy (#130).
- (0.2.12) README leads with what the gate does and records, not a slogan; defines a root
  and points at DESIGN 9.5 for the coverage states; says to commit what a check writes before the first
  `jtac check`; names the first-push rejection (#113); links its docs. README and
  `install.sh` send a source build to a release tag, since `jtac init --ci github` pins the
  action to the binary's version. README and `docs/CI.md` list the forge settings the CI gate
  needs. `SECURITY.md` and `SUPPORT.md` agree on what is a public issue. `jtac release --help`
  names the default start the code uses; #131 keeps its test.
- (0.2.14) README opens with the problem and what the gate does, then what works today
  beside what does not yet (unmeasured rates, a local root as a claim, platforms and forges),
  then where it is going; the reference sections follow with their text unchanged, but for
  the paragraph that defines the terms, which moves to the head of "What it is today".
- (0.2.17) The workspace is ready for crates.io, and nothing is published by this change
  (DESIGN.md decision 52). The six library crates are publishable beside `jtac`, each
  shipping `LICENSE.md` and a README that says it is internal with no API stability
  promise, and requiring the others at exactly its own version; `jtac-testkit` stays unpublished and is a dev-dependency by path alone, where
  its version failed the upload. Each library's crate docs link `DESIGN.md`.
  `docs/RELEASING.md` gains the publish step, by hand after the release workflow, and
  `scripts/release-check.sh` packages every crate and holds its `LICENSE.md` to the root
  file before the tag. README
  gains release and license badges. DESIGN.md section 8.1 no longer says the binary
  re-exports the library crates: it has no library target.
- (0.2.18) README sends a source build to crates.io (`cargo install --locked jtac`), where
  0.2.12 sent it to a release tag, and says nothing checks that build against the release
  attestation: the install script is the verified path. README gains crates.io and MSRV
  badges.

### Fixed

- (0.2.16) Tests that failed on a loaded runner, tests only. A child whose pid the test
  reads back gets two seconds to start and print before the deadline kills it, not 300 ms
  (#144). A test that pipes stdin to `jtac` takes a closed pipe as the child's early exit,
  through one `jtac-testkit` helper, where three harnesses unwrapped the write (#145).
- (0.2.18) `JT-SIZE-002` judged a function only when the line diff put an added line inside
  it. It now judges every function past the cap that the file's old version does not hold
  line for line. Newly reported: a function made by removing what separated two (#140), one
  still past the cap after a line left it, one whose surrounding comment or test attribute
  was removed, and a second copy of one. No longer reported: a function moved within its
  file and otherwise untouched. A Rust function with a `;` in its signature's parentheses
  or brackets, as in `[u8; 32]`, was read as a bodiless declaration and never measured
  (#141).

### Security

- (0.2.13) `install.sh` verifies the signed release attestation with `ssh-keygen` against the
  CI key line it carries, and installs only the archive that document names at its digest;
  it no longer reads `SHA256SUMS`, which anyone who can edit the release page can swap with
  the archive (#126). It refuses a release with no attestation (v0.2.7 and older), another
  version's attestation under `--version`, and a host without `ssh-keygen`.

## [0.2.9] - 2026-11-03

### Added

- (0.2.8) `jtac release <tag>` (DESIGN.md section 16.3, decision 50, M18): the range from
  the previous trusted attestation (`--from` for the first) judged, every commit covered or declared off by a root the tag's
  own `.jtac/signers` trusts, else refused naming each; `--require-ci` holds the
  first-parent line to the CI gate, so a tag cut on a pull request commit is named;
  `--push <remote>` signs `release.json` in `jtac-release-v1` at
  `refs/jtac/releases/<tag>` under a signers line that names the namespace, the `--sums`
  artifacts inside; `--verify` re-derives it in any clone. The release workflow attests
  under the CI key before it publishes.

### Changed

- (0.2.9) Version bump alone: `v0.2.8` was tagged before its release pull request, so its
  workflow refused the missing changelog section and published nothing. The tag is immutable
  and stays unused. `scripts/release-check.sh vX.Y.Z` replays that job on the commit before
  `git tag` and the job runs it too; the release gates now wait for it, so a spent tag costs one
  short job, not the matrix.

## [0.2.7] - 2026-11-03

### Added

- (0.2.7) The GitHub action (`action.yml`): `jtac ci` on a pull request, a CI-signed merge
  root on a push to the default branch, the evidence store as an artifact. `jtac init --ci
  github` writes the workflow, the first `.jtac/signers` and a CI key, and prints the
  operator's steps (`docs/CI.md`). Locally a fresh repository's adoption commit, the policy and the
  first `.jtac/signers` together, clears with every protected-path finding minor
  (decision 45); a repository gated locally first adds CI under one waiver. This
  repository runs the action on itself; `scripts/action-version.sh` holds the action's
  version to the workspace's. The merge job keeps a root already on the tip, at its fetch or
  on the remote when its push is refused, only as CI's own for this head. (M17, decision 49)
- (0.2.5) The CI waiver (DESIGN.md section 15, decision 48, M16c): `jtac waive <commit> --ci
  --reason` records that a commit was merged without CI's root, on purpose. It is a commit
  waiver whose scope names the gate, node version 2 with a version 1 reader, carried unapplied
  by the root `jtac check` writes on that commit, and read by `audit` as the CI gate's
  `declared_off` beside the local state. `jtac check --push <remote>` now works without
  `--from` and sends HEAD's root. `--ci` is refused with `--rule`, `--path` or `--expires`,
  and when this clone already holds a root for the commit.

- (0.2.3) `jtac check --from <head> --base <old tip> [--push <remote>]` (`DESIGN.md`
  section 15, M16b): the merge job. HEAD is the commit the forge made; the rules diff from
  the old tip under its trust, the head's chain offers its trusted waivers in the pull
  request's scope, the head's root is compared again with its checks run on its own tree, and
  the root, signed in the CI namespace with `covers` from the old tip and the old tip's root
  as its parent, records in `from` the head, its root and what the comparison made of it.
  `--push` sends the merge root and, when the head agreed, the head's root outside the hook.
  `jtac audit` reads a merge root's head: `verified`, `absent`, `unverified`, `disagreed`,
  `lied` or `invalid`, with the head root's signer when its ref holds the root `from` names
  and `root not held` when not. A root push's "not sent" note prints once per push.

- (0.2.2) The CI namespace `jtac-ci-root-v1` (`DESIGN.md` sections 11.8 and 15, M16a): a
  root with `from` is signed and verified in it, and trusted only under a `.jtac/signers`
  line whose `namespaces` option names it, which jtac reads itself before ssh-keygen sees
  the file, so a developer's line, which names none, trusts no CI root and a CI key signs
  no ordinary root and no waiver. The pre-push hook and `status` accept a root with `from`
  at a tip only under a signer the remote's default branch tip's signers, or the branch's
  old tip's, name for that namespace; a clone holding neither refuses naming `git fetch`
  and `git remote set-head`, or a named remote for a push that named a URL.

- (0.2.1) `jtac ci --base <rev> [--signers <file>] [--require-local-root]` (`DESIGN.md`
  section 15, M15b): one verdict on HEAD from its merge base with the base branch, under the
  base's policy when the diff touches `.jtac/**` or HEAD carries no readable policy, with
  trust from the base rev's tree, the
  chain's waivers offered when base trusts the lever's signer and the root carrying it and,
  for a commit waiver on an earlier commit, every commit after it is covered by a trusted root,
  the withheld ones named with why and what they would have covered, the pull request's
  commits as the commit-waiver scope, and every protected-path finding minor when the base
  holds no signers file (decision 45). HEAD's root is verified as
  a document and compared with this gate's run of its own diff: invalid, lied, or disagreed
  fails with both sides' counts; missing or unverifiable is reported and passes unless
  `--require-local-root`. Signs nothing, writes no root and no `state.json`; evidence nodes go
  to the store.

- (0.2.0) Root version 2 (`DESIGN.md` section 15, M15a): `check` writes `base`, the commit
  the rules diffed from, absent on a parentless tip, and the reader refuses a root whose base
  is not an ancestor of its tip, whose `covers` reaches at or below it, or whose version 1
  form carries a version 2 field. The `from` field and its five `compared` outcomes are read
  and validated; nothing writes one before M16. The verdict takes the commits a commit waiver
  may name as a fact, and `compare` in `jtac-core` is the pure comparison `jtac ci` (M15b)
  will call. A 0.1.x reader sees a version 2 root as unreadable, which is why this is the
  minor bump `docs/RELEASING.md` names for an evidence format change.

### Changed

- (0.2.6) CI: the Linux `test` job is gone; `coverage` already runs every test once,
  instrumented, and a second uninstrumented build proved nothing more. Debuginfo is off for
  CI builds (`CARGO_PROFILE_DEV_DEBUG=0` in the workflow, local builds unchanged). The
  ruleset's required checks lose `test`; `coverage` and the rest stand.

- (0.2.4) shuck-parser and shuck-ast 0.2.4 to 0.2.7, which bound their own nesting, chain
  length and stack. The command reader refuses brackets past twelve deep instead of sixteen,
  under the depth a debug build of the parser reads for bare `$(`, so that shape answers alike
  in debug and release; an operator chain past 1000 links or keywords past 100 deep are
  unreadable with the parser's reason. Supersedes dependabot pull request #98.
- (0.2.4) What the parser drops under a clean status is unreadable: shuck's nested reparse of a
  `${…}` operand, a subscript, a pattern or an arithmetic body stops at a cumulative depth of its
  own and hands back a substitution with an empty body, an operand or pattern as plain text
  holding an unescaped backtick, a `$` that opens an expansion, or a `<(` where bash runs one
  (unquoted, or in a `${…}` pattern, replacement, case operand or subscript even inside `"…"`),
  or an arithmetic command or expansion with no expression, so
  `x=${a:-$(git push; <eight nested ifs>)}`, `echo "${PWD/x/<(git push)}"`, `(( $(git push) 1 ))`
  and `$((true) && git push)` read as nothing. A backslash before a dollar or a backslash in a
  backtick body is unreadable like one before a backtick: bash cooks all three before it parses
  the body, and the parser's spans no longer match the source. Found by the review rounds; 0.2.4
  of shuck did the same a little deeper, and never built a process substitution inside an operand.
- (0.2.4) The command reader holds four invariants in place of a rule per finding (`DESIGN.md`
  section 11): line continuations joined once before the parser runs, a part that can run a
  command laid where the source has it, a heredoc read only in its plain shape, and stdin kept
  only as one heredoc or here-string on descriptor 0. Twenty review rounds on this bump each
  found a hole in one of those families; their rows stay as the tests of the invariant that
  closes each. The price, until shuck lays a cooked literal at its source width: a `"…"` with an
  escaped quote, dollar or backslash before a `$(…)` in it (`curl -d "{\"text\":\"$(cat f)\"}"`)
  is unreadable, as is a continuation inside a quoted heredoc body, and a shell whose stdin is a
  dup, a closed descriptor or a file (`bash <&0`, `bash <&-`, `bash < run.sh`) fails closed;
  `${BRANCH//\//-}`, `"${N:-\$HOME}"` and `${x//\\/\\\\}` read, `gi\<newline>t push` reads as
  the push it is, and `bash -c '# c\<newline>git push'` hands the inner shell the text as
  written, where the comment rule refuses it.

- (0.2.2) `replay` judges a root's signature in the namespace its shape picks, as `verify`
  and `audit` do (issue 88, item 1); the M15 reader's rule that every root with `from` is an
  unknown signer's is gone with the namespace that replaces it.

- (0.2.1) `DESIGN.md` section 15 and decision 40: `--signers` is an override; trust defaults
  to the base rev's `.jtac/signers`, and no file there is the adoption fact. Section 15 also
  states that a lever is offered only from a root base trusts and that a commit waiver carries
  forward only across commits a trusted root covers (red team, M15b round 1).
- (0.2.0) `DESIGN.md` section 10.3 states that `--base` overrides the nearest covered
  ancestor and that the root records it (#84).
- (0.1.7) `DESIGN.md` section 15 is the v0.2 plan: milestones M15 to M18 with done-whens,
  decisions 40 to 46, open question 7 closed; the README roadmap follows it.
- (0.1.6) `docs/RELEASING.md` names the release branch `rel/vX.Y.Z`, outside the default
  `release/*` fence (#81).
- (0.1.5) The README is written for a reader who has never seen jtac: the install, the quick
  start, a real block with its three parts, and how a clone checks someone else's evidence,
  every command and line of output taken from the v0.1.2 release binary.
- (0.1.4) The Windows test job runs on every pull request and is a required check, so a
  Windows-only break stops at the pull request instead of landing on `main`. It skipped pull
  requests while the repository was private, where Windows minutes bill double.

### Fixed

- (0.2.4) Command-reader holes older than the shuck bump, found by its review rounds and closed
  by the invariants above: a quoted word bash reads again as a subscript
  (`let 'm[${a:-<(git push)}]=1'`, `unset`, `[[ -v`) ran the `<(` in its `${…}` operand unseen;
  a backslash shuck drops from a `${…}` operand or pattern shifted every span inside it, so
  `${PWD/\/$(git push)/y}` read as nothing; a line continuation split a `$`, `{`, keyword, `[[`,
  `((`, `<<-` or delimiter line and the parser read the pieces; an unquoted heredoc handed to a
  shell was passed on uncooked, so `bash <<EOF` with `\$(git push)` in the body ran unseen; a
  heredoc was read other than bash reads it (a trailing blank on the delimiter line, a `)` after
  it inside a substitution, a second heredoc on a line the parser took as quoted, a backslash or
  brace in the delimiter, a digit before `<<` lexed as a word); and stdin was resolved other than
  bash does (a numberless output redirect taken as stdin, `0>&0` clearing it, a substitution in
  a later redirect target running with the heredoc on stdin, `> >(bash)` and `bash < <(…)` read
  as nothing, stdin of a compound command or a function not reaching the commands inside).
- (0.1.3) The `signoff` CI job failed every pull request after GitHub's "Update branch" button:
  the merge commit it writes carries no `Signed-off-by` trailer. A merge whose tree is exactly
  the clean merge of its two parents is now exempt, proven with `git merge-tree` on the runner;
  any other merge can carry content of its own and is checked like any commit. The job walks
  the commits with git instead of the API, which listed at most 250 and passed the rest unseen.

## [0.1.2] - 2026-10-19

### Fixed

- (0.1.2) `jtac hook pre-tool` compared a push's URL with each configured remote's as text,
  and on Windows git opens `C:\srv\app`, `C:/srv/app` and `c:/srv/app` as one directory: a
  push by the forward-slash spelling, which bash passes through where a backslash is an
  escape, or through an `insteadOf` base ending in the other separator, found no old tip and
  reported no fence. The three pre-tool tests that push by URL failed on every Windows run of
  `main`; they also wrote the backslash path straight into the bash script. On Windows a path
  by drive letter or UNC share now compares forward-slashed in lower case; the tests spell the
  path as bash does, and one row keeps the backslashes in quotes.

## [0.1.1] - 2026-10-19

### Fixed

- (0.1.1) `jtac hook pre-tool` gives up at its one-second cap with no note on a machine where
  git starts slowly: one push judgment is thirty-odd git processes, which the Windows runner
  cannot finish in time, so the pre-tool tests failed on every push to `main` since 0.0.21 and
  the v0.1.0 tag built no release (issue 64). `JTAC_PRETOOL_CAP_MS` in the hook's environment
  now sets the cap, under the two seconds the agent's settings allow; the tests run under a
  minute and fail with the reason on a hit instead of reading silence as a verdict. Two tests
  cover the cap: its parse, and the hook giving up.

## [0.1.0] - 2026-10-19

### Fixed

- (0.0.15) `JT-SUP-001` and `JT-TEST-002` count the copies of a multi-line attribute per item
  it decorates, so a copy moved to another item is new (issue 17). The scanner follows `${ }`
  depth in a JS template and `/* */` depth in a Rust block comment, so a closer inside either
  no longer leaves the rest of the file in the wrong state (issue 18). A column-0 `#[cfg(test)]
  mod` inside a test tail nests instead of resetting the tail's depth, as `scripts/loc-cap.sh`
  reads it (issue 19). `JT-CI-001` reads a `#` line continuing a `"` or `'` scalar as text,
  not a comment (issue 20).
- (0.0.14) A ref under `refs/jtac/roots/` that is not `<xx>/<commit>` is skipped with a note
  instead of refusing `check`, `status`, and the hook in every clone that fetched it (issue
  30; DESIGN.md 9.6). Every git child jtac spawns runs without `GIT_CONFIG`, which steers
  `git config` alone, so a config read can no longer differ from what `git push` sees (issue
  32). The mirror refusal names `--file <origin> --unset-all` per file the key is set in
  (issue 33). A remote, branch, ref, key or path that enters a refusal's command is rendered
  by one `sh` word renderer: plain as is, quoted otherwise, a placeholder when no code span
  can show it; the gate printed them bare since M10.
- (0.0.5, issue #6) `jtac-policy` globs: a branch pattern git could never name (`HEAD`,
  `main.lock`, `.hidden`, `v1..2`, a space, `~`, `^`, `:`) is refused like an unmatchable path;
  `?` is documented as one byte; the refusal table covers control characters, DEL, and lone
  brackets.

### Changed

- (0.1.0, M14) The commit that adds `.jtac/policy.toml` where no parent's history held one
  had nothing in force under `.jtac/`, so `JT-PROT-001` there is minor and says so; adopting jtac no longer needs a
  waiver (DESIGN.md decision 38). `jtac policy` and `jtac scope` move to v0.2 (7.2). The
  release workflow publishes `SHA256SUMS` over the archives. Open question 5 is closed:
  Windows runs the test suite, the hooks are unverified there, the install script is `sh`.
- (0.0.18) The README says what the gate does today, command by command, how to adopt it,
  and the roadmap by version; the preview-only status is gone.
- (0.0.16) The Windows test job runs on a push to `main`, a release tag and a manual
  dispatch, not on a pull request, so a pull request bills one Ubuntu test leg; the required
  check is `test`.

### Added

- (0.1.0, M14) `jtac bench`: the public proof. In a lab under the temp directory with its
  own home, global git config and generated key, one throwaway repository with a bare origin
  per control, attacked through the binary and `git push` through the installed hook: a
  clean change lands with its root; no root, a replaced `root.sig`, a `root.json` naming
  another tree, a deleted `#[test]`, a new `#[allow]`, a policy that does not parse, a check
  naming a missing tool and a `--force` rewind of a protected branch are refused; every
  bypass spelling in the classifier's table classifies as one, and the advisory names what
  lands where one is due. Each row quotes the
  gate's line; `--json` carries the rows; exit 0, 1 when a row did not hold, 2 when git or
  `ssh-keygen` cannot start (DESIGN.md section 13). `install.sh` fetches the release
  archive named by `SHA256SUMS`, verifies it, installs under `~/.local/bin` or `--to`, and
  never edits PATH (decision 39). The README has the install line, the quick start without a
  waiver, and the numbers: what is measured, and the method for what is not.
- (0.0.21, M13) `jtac hook pre-tool claude-code`: Claude Code's `PreToolUse` hook reads the
  proposed Bash command through the classifier, judges each push where it would run with the
  decision the `pre-push` hook asks, and returns a note as `additionalContext`: no root names
  `jtac check`, a rewind or deletion of a protected branch is named as a fence, a bypass is
  told what lands and what `jtac verify` shows, an unreadable or unplaced push names
  `jtac status`. It never blocks: every failure and a one-second cap print nothing and exit
  0 (DESIGN.md 11.3, decision 37). `jtac init --agent claude-code` registers it in
  `.claude/settings.local.json` and lists that file in `.git/info/exclude`; without the flag
  a clone that shows the agent gets the command in a note (DESIGN.md 11.7 step 5). The
  classifier's push gained `tags` (`--tags`) and a `:dst` deletion keeps its slot among the
  sources.
- (0.0.20, M10b) `jtac-gate` shell command classifier: a script's pushes (remote, refspecs,
  force form, deletions, the directory each runs in), hook bypasses in every spelling of
  `--no-verify` and `core.hooksPath`, directory changes, and what it cannot read, with the
  reason. The grammar comes from `shuck-parser` behind one adapter module; a parse that is
  not clean is unreadable (DESIGN.md 11.4, decision 36). Every spelling is a row of one table
  test. Nothing calls it yet; M13 wires `jtac hook pre-tool`.
- (0.0.19) This repository is gated by jtac: `.jtac/policy.toml` runs the fmt, clippy, test,
  doc and loc-cap bars with CI's flags and protects `scripts/**`, `.cargo/**`, the rustfmt and
  clippy config in every directory and the legacy `rust-toolchain` file beside the defaults;
  `.jtac/signers` trusts the maintainer's key. `.cargo/config.toml` denies rustdoc warnings as
  CI does, since the check runner passes no `RUSTDOCFLAGS`. The adoption commit trips
  `JT-PROT-001` on `.jtac/` and `.cargo/`, so its root carries a one-day rule waiver on each.
- (0.0.18, M12) `jtac waive`: a signed `lever` node scoped to one commit (`declared_off`)
  or to one rule under one path for `--expires <days>d`, at most 30, kept in the store
  until a verdict applies it. `check` offers every stored waiver to the verdict and embeds
  the applied ones in the root as `levers`, leaves and all; `verify` judges each
  `levers[].sig` and lists the waivers with their trust; `audit` totals them; `status`
  prints the waivers a check on HEAD would apply; the push hook names the waivers behind a
  passing ref; `replay` recomputes with them. Under an agent session the command runs,
  records the marker in the lever node's new optional `agent` field, warns on stderr with
  the file that withdraws it, and every reader flags it (DESIGN.md 9.2, 11.6, 11.9). The
  adoption commit of this repository, which trips `JT-PROT-001` on `.jtac/`, is the first
  rule waiver's use.
- (0.0.17, M11) Reading evidence. `jtac verify` judges every root that bears on a range:
  shape, tree, signature against `.jtac/signers` at HEAD or `--signers`, each `covers` entry
  on the chain, each parent id against the clone; exit 1 on an invalid root or, with
  `--require-coverage`, an absent commit. `jtac audit` prints the coverage table, tree
  fallback included. `jtac replay` recomputes a root's Merkle root, counts and verdict from
  the local nodes and the stored resolved policy. `jtac show` prints the root refs a push
  would send, byte for byte. A range is a `rev-list` expression. `check` keeps the resolved
  policy in the store by its hash (DESIGN.md 11.9, decision 35). Closes issue 25.
- (0.0.13, M10) The push gate goes live. `jtac_gate::decide` is the one push decision: delete,
  tag, and `refs/jtac/` pass; a non-fast-forward update or a deletion of a protected branch
  is the fence, judged from the tip's policy joined with the branch's old tip's; an old oid
  the clone lacks refuses naming `git fetch`; then the tip needs a root whose signature
  holds, or a root for the same tree. `jtac hook pre-push` gathers git's stdin
  lines into facts, renders the decision on stderr, and pushes the root refs ahead of the
  code with `JTAC_HOOK=1` as the recursion guard; a root push that fails warns. `jtac init`
  finds the remote, resolves or generates the signing key (ed25519 under the user config
  directory, named by the global `jtac.signingkey`), creates the store, writes the detected
  policy, installs the hook (refusing a file it did not write), adds the fetch refspec, and
  records an `init` lever node; `--dry-run`; idempotent. `jtac status` asks the same
  decision, tree fallback included. A root ref is created, never replaced (issue 27).
  DESIGN.md 11.1, 11.3, 11.7, 11.9, 14 edited; decision 34; the shell classifier is M10b.
- (0.0.12, M9) `jtac check` writes: on a clean tree it resolves the signing identity, diffs
  from the nearest covered ancestor, runs the checks through the file cache, and on a pass
  assembles the root (`covers` from the diff base, `parents` by commit), signs it, and
  points its ref at it; a block keeps the nodes and writes no root; a covered HEAD is
  checked again and keeps its root. `state.json` holds the last verdict; `jtac status` says
  whether a push would pass and lists the unpushed commits by their roots; `jtac why`
  renders the last verdict with a note when HEAD moved. `jtac_core::counts`,
  `jtac_checks::run_cached`, `Store::put_state`/`state`. DESIGN.md 9.4, 9.6, 11.1, 11.9
  edited; decision 33.
- (0.0.11, M8) `jtac-sign`: SSHSIG through `ssh-keygen`. `resolve` decides the key, principal
  and binary from git config (pure); `identity` asks `ssh-keygen -l` for the fingerprint;
  `sign` signs bytes in a `Namespace` over stdin and refuses a signature from any other key;
  `verify` answers trusted, unknown, or invalid against `.jtac/signers` judged at the
  document's `ts`, with ssh-keygen run in UTC. Never prompts for a passphrase. DESIGN.md 11.7
  and 11.8 edited; decision 32; open question 2 closed.
- (0.0.10, M7) `jtac-store`: the local store under the git common dir (`objects/`, `roots/`
  with a per-root `nodes.json` manifest, `cache/` as the file-backed `Cache`) and the ref
  layer: `put_root` writes a parentless, git-unsigned, fixed-author commit holding `root.json`
  and `root.sig` at `refs/jtac/roots/<xx>/<commit>`; `root` reads one back from a ref and
  refuses non-canonical bytes, a failed `validate`, or a root for another commit; `roots`
  lists them; `push` sends them unforced and reports each ref. Every local read re-hashes
  the file. `jtac_checks::git` gains stdin and env; `Cache::put` returns a result.
  `jtac-testkit` gains `bare` and `clone_of`. `scripts/ref-scale.sh` measures open question
  1. DESIGN.md 9.6 edited; decision 31.
- (0.0.9, M6) `jtac check --preview`: the first verdict. The binary reads HEAD and its policy,
  diffs from `--base`, the upstream, or the default branch (the last commit when that is HEAD), runs the diff-integrity rules into
  an in-memory `integrity` check node, runs every policy check, calls `gate`, and prints
  `CLEARED HOT` or `ABORT` with each reason in three parts; `--json` prints the structure the
  text is rendered from. Exit 0, 1, or 2; nothing is written; a shallow boundary refuses. `--help` and `--version` through
  clap. `jtac-testkit` holds the throwaway-repository helper for every crate's integration
  tests. `Rule::from_id`, `diff::git::git`, and `Display` for `Outcome` and `Severity` support
  the rendering. DESIGN.md 10.3 and 11.1 edited; decision 30.
- (0.0.8, M5) `jtac-checks::diff`: the eleven diff-integrity rules of DESIGN.md section 10.3 as
  pure functions over a change set (`report(integrity, matchers, changes)`), with per-language
  pattern tables for Rust, Python, Go, and JavaScript/TypeScript, and `diff::git` to gather the
  changes from `git diff --raw -M`. `jtac-policy` reserves the check id `integrity`, which
  `facts` lists first and required, and protects every CI definition path by default (the
  design example's hash moves). DESIGN.md 9.2, 10.2, 10.3, 11.2 edited; open question 4 closed;
  decision 29.
- (0.0.7, M4) `jtac-checks` runner: `run(spec, ctx)` spawns a policy check from its argv in its
  own process group (job object on Windows), with stdin closed, an allowlisted environment, a
  1 MiB head capture per stream marked when cut, and a group kill at the deadline, whether the
  check still runs or left a descendant holding its output. Exit 0 is
  `pass`, a positive code `fail`, a timeout, spawn failure, or negative code `error`.
  `tool_version` comes from a per-tool probe table (Node-hosted tools probe Node); `cache::store` keeps only a fresh pass with a
  known version and `cache::lookup` re-issues it with `cached_from`. `specs` maps a policy to
  runner inputs. DESIGN.md 10.2 and 11.1 edited; decision 28.
- (0.0.6, M3) `jtac-core` verdict function: `gate(facts, nodes, now)` decides pass, fail, or
  `declared_off` from struct-literal facts and returns ordered reasons plus the waivers it
  applied. Waiver scope (expiry, 30-day cap, written-after-`now`, commit match, path prefix by
  component) lives once in `waiver.rs` and `Root::validate` shares it. `jtac_policy::facts`
  builds the inputs from a resolved policy. DESIGN.md 11.2 rewritten; decision 27.

- (0.0.4, M2) `jtac-policy`: parse `.jtac/policy.toml`, refuse unknown keys, floats, and
  integers past 2^53, validate check ids, argv, timeouts, and globs (literals, `?`, `*`, `**` only; a pattern that
  can match no repository path is refused), hash the resolved policy
  (defaults filled in, `.jtac/**` always protected), and build per-language default policies
  from detected facts. `design_example_parses_validates_and_hashes` pins DESIGN.md 10.2 to the
  code. DESIGN.md decisions 25 and 26: the hash covers the resolved policy; `when` is gone and
  a missing policy file refuses; `integrity.block_at` is the blocking severity 11.2 names.
- (0.0.3) Size and comment discipline, decision 24. `scripts/loc-cap.sh` enforces the
  `AGENTS.md` file cap and comment ratio in CI; `scripts/loc-cap-test.sh` is its bypass
  table. `DESIGN.md` section 10.3 adds `JT-SIZE`, `JT-CMT`, and `JT-ADD` for any project
  the gate guards; a marker added in the same diff counts under `JT-SUP-001`.
- (0.0.2, M1) `jtac-core`: `sha256:` digests, git object ids, and whole-second `ts` values
  with one spelling each; RFC 8785 canonical bytes that refuse floats and integers past 2^53;
  a reader that accepts only canonical bytes and refuses unknown fields and versions; evidence
  node and root types; the RFC 6962 Merkle tree with inclusion proofs. Known answers from
  DESIGN.md sections 9.2, 9.3, and 9.4 are asserted by `node_id_known_answer`,
  `merkle_known_answers`, and `root_id_known_answer`.
- (0.0.2, M1) DESIGN.md decisions 14 to 23: root `ts` and a `now` argument to the verdict,
  applied waivers embedded in the root with their signatures, signer principal plus
  fingerprint, integers only, pinned Merkle leaves, replay recomputes counts, preview before
  store and sign, canonical-only readers, one `ts` spelling, error contract at the user
  surface. `AGENTS.md` is the public working agreement.
- (0.0.1, M0) Cargo workspace with the seven crates from DESIGN.md section 8.1 as documented
  stubs. The `jtac` binary prints its version and refuses every other argument with a non-zero
  exit, so an unbuilt gate can never read as a pass.
- (0.0.1, M0) Toolchain pinned to Rust 1.98.0. Workspace lints forbid unsafe code and warn on
  missing docs. Clippy function-length threshold 150.
- (0.0.1, M0) CI: fmt, clippy, test on Linux and Windows, docs, line coverage at or above 80%,
  cargo-deny. Release workflow on `v*` tags checks the tag is on main and matches the manifest,
  builds static Linux, macOS, and Windows binaries, and publishes a GitHub release from the
  changelog section.
