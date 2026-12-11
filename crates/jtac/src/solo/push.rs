//! One ref of a push under the clone's own gate. It runs nothing: a change whose checks have
//! passed costs the push the time to look them up.

use std::fmt::Write;

use jtac_gate::{Coverage, Decision, RefUpdate, exempt, settled};

use super::{Solo, out, refuse};
use crate::refuse::Refusal;
use crate::repo::Head;
use crate::update;

impl Solo<'_> {
    /// What to print of `tip` pushed as `r`, and whether it goes; no tip is a deletion. A tag
    /// is judged for the commits it carries, since it can be what publishes them.
    pub fn push(&self, tip: Option<&Head>, r: &update::Ref) -> Result<(String, bool), Refusal> {
        let deleted = || (format!("jtac: {}: a deletion\n", r.remote_ref), true);
        match (exempt(r.remote_ref, tip.is_none()), tip) {
            (Some(_), None) => return Ok(deleted()),
            (Some(_), Some(_)) if r.remote_ref.starts_with("refs/jtac/") => {
                return Ok((refuse::own_ref(r.remote_ref).text(), false));
            }
            _ => {}
        }
        let (protected, deny_force) = update::fence(&self.loaded, r.remote_ref);
        let history = update::history(self.repo, r.old.as_ref(), tip.map(|t| &t.commit))?;
        let tag = r.remote_ref.starts_with("refs/tags/");
        let decided = settled(&RefUpdate {
            remote_ref: r.remote_ref.to_owned(),
            delete: tip.is_none(),
            protected,
            deny_force,
            history,
            tip: Coverage::Absent,
        });
        if let (Some(Decision::Refuse(why)), false) = (&decided, tag) {
            let policy = self.store.dir().join(super::FILE);
            return Ok((refuse::fence(why, tip, r, &policy).text(), false));
        }
        let Some(tip) = tip else {
            return Ok(deleted());
        };
        let j = self.judge(tip, tip.tree, &[], &left_out(r.remote))?;
        let mut said = String::new();
        for stop in out::stops(&j, self.store) {
            let mut what = format!("{}: {}", r.remote_ref, stop.what);
            for line in &stop.output {
                let _ = write!(what, "\n  | {line}");
            }
            said.push_str(&Refusal::new(what, stop.why, stop.how).text());
        }
        if said.is_empty() {
            for f in &j.noted {
                let line = format!("{} {}: {}", f.rule.id(), f.path, f.message);
                let _ = writeln!(said, "jtac: noted: {}", crate::output::plain(&line));
            }
            let _ = writeln!(said, "jtac: {}: {}", r.remote_ref, out::gone(&j));
        }
        Ok((said, j.stops.is_empty()))
    }
}

/// The `rev-list` words that leave out what `remote` already holds; a push that names a URL
/// has no tracking refs, so what any remote holds is left out.
fn left_out(remote: Option<&str>) -> Vec<String> {
    let on = remote.map_or("--remotes".to_owned(), |name| format!("--remotes={name}"));
    vec!["--not".to_owned(), on]
}
