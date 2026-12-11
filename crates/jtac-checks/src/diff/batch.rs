//! Many git objects through one `cat-file --batch`: a child per object costs a large change
//! its seconds.

use std::path::Path;

use super::git::{GitError, git_with};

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
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let stdin: String = specs.iter().map(|s| format!("{s}\n")).collect();
    let out = git_with(repo, &["cat-file", "--batch"], Some(stdin.as_bytes()), &[])?;
    let found = records(&out)?;
    if found.len() != specs.len() {
        return Err(GitError::Batch {
            what: format!("{} records for {} requests", found.len(), specs.len()),
        });
    }
    Ok(found)
}

/// `<oid> <type> <size>\n<bytes>\n` per object, `<spec> missing\n` (or `ambiguous`) for
/// one git could not resolve.
fn records(out: &[u8]) -> Result<Vec<Option<Object>>, GitError> {
    let bad = |what: &str| GitError::Batch {
        what: what.to_owned(),
    };
    let mut found = Vec::new();
    let mut rest = out;
    while !rest.is_empty() {
        let nl = rest
            .iter()
            .position(|b| *b == b'\n')
            .ok_or_else(|| bad("a header without a newline"))?;
        let header = String::from_utf8_lossy(&rest[..nl]).into_owned();
        rest = &rest[nl + 1..];
        let fields: Vec<&str> = header.split(' ').collect();
        match fields[..] {
            [_, "missing"] | [_, "ambiguous"] => found.push(None),
            [_, kind, size] => {
                let size: usize = size
                    .parse()
                    .map_err(|_| bad("a size that is not a number"))?;
                if rest.len() < size + 1 || rest[size] != b'\n' {
                    return Err(bad("an object shorter than its header says"));
                }
                found.push(Some(Object {
                    kind: kind.to_owned(),
                    bytes: rest[..size].to_vec(),
                }));
                rest = &rest[size + 1..];
            }
            _ => return Err(bad(&format!("header `{header}`"))),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_records_are_split_by_header_size_and_a_missing_spec_is_a_slot() {
        let out = b"aaaa commit 5\nhello\nx:root.json missing\nbbbb blob 0\n\n";
        let got = records(out).unwrap();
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
        assert!(records(b"aaaa blob 9\nshort\n").is_err());
        assert!(records(b"aaaa blob x\n").is_err());
        assert!(records(b"no newline").is_err());
    }
}
