//! One ref of a push under the clone's own gate. It runs nothing: a change whose checks have
//! passed costs the push the time to look them up.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::Instant;

use jtac_gate::{Coverage, Decision, History, RefUpdate, exempt, settled};

use super::ledger::What;
use super::out::StopOut;
use super::{Ask, Judged, Solo, out, refuse};
use crate::refuse::Refusal;
use crate::repo::Head;
use crate::update;

impl Solo<'_> {
    /// What to print of `tip` pushed as `r`, and whether it goes; no tip is a deletion, and
    /// `local` is what git says the tip was named by. A tag is judged for the commits it
    /// carries, since it can be what publishes them.
    pub fn push(
        &self,
        tip: Option<&Head>,
        r: &update::Ref,
        local: &str,
    ) -> Result<(String, bool), Refusal> {
        let start = Instant::now();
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
            let mut said = refuse::fence(why, tip, r, &policy).text();
            said.push_str(&self.keep(What::Push {
                remote: r.remote.map(str::to_owned),
                remote_ref: r.remote_ref.to_owned(),
                tip: tip.map(|t| t.commit.hex()).unwrap_or_default(),
                base: None,
                cleared: false,
                ms: elapsed(start),
                checks: BTreeMap::new(),
                stops: vec!["fence".to_owned()],
                findings: Vec::new(),
            }));
            return Ok((said, false));
        }
        let Some(tip) = tip else {
            return Ok(deleted());
        };
        let short = |name: &str| name.strip_prefix("refs/heads/").unwrap_or(name).to_owned();
        let ask = Ask {
            names: vec![short(local), short(r.remote_ref), tip.commit.hex()],
            remote: r.remote.map(str::to_owned),
            url: r.url.map(str::to_owned),
            old: r
                .old
                .filter(|_| matches!(history, History::FastForward | History::Rewinds)),
            ..Ask::default()
        };
        let j = self.judge(tip, tip.tree, &ask)?;
        let mut said = String::new();
        let stops = out::stops(&j, self.store);
        for stop in &stops {
            let mut what = format!("{}: {}", r.remote_ref, stop.what);
            for line in &stop.output {
                let _ = write!(what, "\n  | {line}");
            }
            said.push_str(&Refusal::new(what, &stop.why, &stop.how).text());
        }
        if said.is_empty() {
            for n in &j.noted {
                let _ = writeln!(said, "jtac: noted: {}", out::noted(n));
            }
            let _ = writeln!(said, "jtac: {}: {}", r.remote_ref, out::gone(&j));
        }
        said.push_str(&self.keep(judged(&j, &stops, r, start)));
        Ok((said, j.stops.is_empty()))
    }

    /// Record a push; the line to print where it could not be. A push is not stopped for it.
    fn keep(&self, what: What) -> String {
        match self.record(what) {
            Ok(()) => String::new(),
            Err(e) => format!("jtac: note: {}\n", e.what),
        }
    }
}

fn judged(j: &Judged, stops: &[StopOut], r: &update::Ref, start: Instant) -> What {
    let standing = |r: &super::Row| (r.check.id.clone(), r.check.standing.word().to_owned());
    What::Push {
        remote: r.remote.map(str::to_owned),
        remote_ref: r.remote_ref.to_owned(),
        tip: j.commit.hex(),
        base: j.span.commit.clone(),
        cleared: stops.is_empty(),
        ms: elapsed(start),
        checks: j.rows.iter().map(standing).collect(),
        stops: stops.iter().map(|s| s.kind.to_owned()).collect(),
        findings: j.noted.iter().map(|n| n.asked.clone()).collect(),
    }
}

fn elapsed(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
