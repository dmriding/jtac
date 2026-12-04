//! The human text for an `Output`: banner and plain-language reason first (DESIGN.md section
//! 7.2), then the facts, each blocking reason in three parts, the advisory findings, and the
//! checks.

use std::fmt::Write;

use crate::output::{Output, plain};
use crate::reason::{finding_line, shown, source};
use crate::refuse::Refusal;

/// `o` as JSON with `--json`, else as text.
pub fn render(o: &Output, as_json: bool) -> Result<String, Refusal> {
    if as_json { json(o) } else { Ok(text(o)) }
}

/// Any output structure, pretty-printed with a trailing newline.
pub fn json<T: serde::Serialize>(value: &T) -> Result<String, Refusal> {
    let mut s = serde_json::to_string_pretty(value).map_err(Refusal::internal)?;
    s.push('\n');
    Ok(s)
}

/// Render `o`.
pub fn text(o: &Output) -> String {
    let mut s = String::new();
    let mode = if o.preview {
        " (preview, nothing written)"
    } else {
        ""
    };
    let _ = writeln!(s, "{}{mode}: {}", o.banner, summary(o));
    let _ = writeln!(s, "  commit  {}", o.commit);
    let _ = writeln!(s, "  tree    {}", o.tree);
    let _ = writeln!(s, "  base    {} ({})", o.base.commit, o.base.from);
    let _ = writeln!(s, "  policy  {}", o.policy);
    match (&o.root, o.preview) {
        (Some(root), _) => {
            let _ = writeln!(s, "  root    {root}");
        }
        (None, false) => {
            let _ = writeln!(s, "  root    none written");
        }
        (None, true) => {}
    }
    for note in &o.notes {
        let _ = writeln!(s, "  note    {note}");
    }
    for w in o.waivers.iter().chain(&o.withheld_waivers) {
        let not = w.not_applied().map_or(String::new(), |n| format!("{n}: "));
        let _ = writeln!(s, "  waiver  {not}{}", w.line());
    }
    for (i, r) in o.reasons.iter().enumerate() {
        let _ = writeln!(s, "  {}. {}", i + 1, r.what);
        let _ = writeln!(s, "     why  {}", r.why);
        let _ = writeln!(s, "     fix  {}", r.how);
    }
    for (head, findings) in [("waived", &o.waived), ("advisory", &o.advisory)] {
        if !findings.is_empty() {
            let _ = writeln!(s, "  {head}");
        }
        for f in findings {
            let line = finding_line(&f.rule, f.severity, &f.path, f.line, &f.message);
            let _ = writeln!(s, "     {line}");
        }
    }
    let _ = writeln!(s, "  checks");
    for c in &o.checks {
        let argv = if c.argv.is_empty() {
            "diff-integrity rules".to_owned()
        } else {
            shown(&c.argv)
        };
        let cached = if c.cached_from.is_some() {
            " (cached)"
        } else {
            ""
        };
        let _ = writeln!(
            s,
            "     {} {} {}ms{cached}  {argv}",
            c.id, c.outcome, c.duration_ms
        );
    }
    for c in &o.observed {
        let _ = writeln!(
            s,
            "     {} {}  CI concluded `{}`: {}",
            plain(&c.id),
            c.outcome,
            plain(&c.observed.conclusion),
            source(&c.observed)
        );
    }
    for id in &o.unread {
        let _ = writeln!(
            s,
            "     {} unread  CI's: the merge job reads it, this gate did not",
            plain(id)
        );
    }
    match (o.added_lines, &o.tiers) {
        (Some(n), Some(tiers)) if tiers.is_empty() => {
            let _ = writeln!(s, "  added   {n} lines; tiers none");
        }
        (Some(n), Some(tiers)) => {
            let _ = writeln!(s, "  added   {n} lines; tiers {}", tiers.join(", "));
        }
        _ => {
            let _ = writeln!(s, "  added   unknown: the rules did not run");
        }
    }
    s
}

/// The banner's clause: checks passed, what blocks or was overridden, advisory count.
pub fn summary(o: &Output) -> String {
    let outcomes = (o.checks.iter().map(|c| c.outcome)).chain(o.observed.iter().map(|c| c.outcome));
    let total = outcomes.clone().count();
    let passed = outcomes.filter(|o| *o == jtac_core::Outcome::Pass).count();
    let advisory = match (o.advisory.len(), o.unread.len()) {
        (0, 0) => String::new(),
        (n, 0) => format!(", {n} advisory"),
        (0, left) => format!(", {left} left to CI"),
        (n, left) => format!(", {left} left to CI, {n} advisory"),
    };
    if o.state == jtac_core::State::DeclaredOff {
        format!(
            "declared off by a commit waiver, {} reasons overridden; {passed} of {total} checks \
             pass{advisory}",
            o.reasons.len()
        )
    } else if o.pass {
        format!("{passed} of {total} checks pass, nothing blocks{advisory}")
    } else {
        format!("{} reasons block{advisory}", o.reasons.len())
    }
}
