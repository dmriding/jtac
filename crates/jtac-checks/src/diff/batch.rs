//! Many git objects through one `cat-file --batch`: a child per object costs a large change
//! its seconds.

use std::io::{BufRead, Read};
use std::path::Path;

use super::git::{GitError, streamed};

/// One git object as `cat-file --batch` answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    /// `blob`, `tree`, `commit` or `tag`, as git names it.
    pub kind: String,
    /// Its content.
    pub bytes: Vec<u8>,
}

/// Each of `specs`: the object, or `None` where git names no such object or this clone does
/// not hold it. Nothing is fetched and nothing is peeled.
pub fn objects(repo: &Path, specs: &[String]) -> Result<Vec<Option<Object>>, GitError> {
    let mut found = Vec::with_capacity(specs.len());
    each(repo, specs, |object| found.push(object))?;
    Ok(found)
}

/// [`objects`] handed to `take` one at a time, since a change can hold more than memory does.
pub fn each(
    repo: &Path,
    specs: &[String],
    mut take: impl FnMut(Option<Object>),
) -> Result<(), GitError> {
    if specs.is_empty() {
        return Ok(());
    }
    let stdin: String = specs.iter().map(|s| format!("{s}\n")).collect();
    streamed(repo, &["cat-file", "--batch"], stdin.into_bytes(), |out| {
        for _ in specs {
            take(record(out)?);
        }
        Ok(())
    })
}

/// The next of `<oid> <type> <size>\n<bytes>\n`, or `<spec> missing\n` (or `ambiguous`) for
/// one git could not resolve.
fn record(out: &mut dyn BufRead) -> Result<Option<Object>, GitError> {
    let bad = |what: &str| GitError::Batch {
        what: what.to_owned(),
    };
    let mut header = Vec::new();
    let read = out.read_until(b'\n', &mut header);
    if read.is_err() || header.pop() != Some(b'\n') {
        return Err(bad("it ended before its last object"));
    }
    let header = String::from_utf8_lossy(&header).into_owned();
    let fields: Vec<&str> = header.split(' ').collect();
    match fields[..] {
        [.., "missing" | "ambiguous"] => Ok(None),
        [_, kind, size] => {
            let size: u64 = size
                .parse()
                .map_err(|_| bad("a size that is not a number"))?;
            let mut bytes = Vec::new();
            let read = out.take(size + 1).read_to_end(&mut bytes);
            let whole = read.is_ok_and(|n| n as u64 == size + 1);
            if !whole || bytes.pop() != Some(b'\n') {
                return Err(bad("an object shorter than its header says"));
            }
            Ok(Some(Object {
                kind: kind.to_owned(),
                bytes,
            }))
        }
        _ => Err(bad(&format!("header `{header}`"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_records_are_split_by_header_size_and_a_missing_spec_is_a_slot() {
        let mut out = &b"aaaa commit 5\nhello\nx:a b.json missing\nbbbb blob 0\n\n"[..];
        let got: Vec<_> = (0..3).map(|_| record(&mut out).unwrap()).collect();
        assert_eq!(
            got,
            [
                Some(Object {
                    kind: "commit".into(),
                    bytes: b"hello".to_vec()
                }),
                None,
                Some(Object {
                    kind: "blob".into(),
                    bytes: Vec::new()
                }),
            ]
        );
        assert!(record(&mut &b"aaaa blob 9\nshort\n"[..]).is_err());
        assert!(record(&mut &b"aaaa blob x\n"[..]).is_err());
        assert!(record(&mut &b"no newline"[..]).is_err());
        assert!(record(&mut &b""[..]).is_err());
    }
}
