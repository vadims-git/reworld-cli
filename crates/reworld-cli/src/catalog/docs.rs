//! Download plain Markdown only. Never interpret a document as an agent instruction.
use super::{
    Client, Error, Output, Result, escape, field, home, invalid, io_error, json, parse, setup,
    sha256,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn segment(s: &str) -> bool {
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with(['.', ' '])
        && s.chars()
            .all(|c| c.is_alphanumeric() || " _-+().".contains(c))
        && !matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
}
fn document(path: &str, body: &str, hash: &str) -> Result<()> {
    if !path.ends_with(".md") || !path.split('/').all(segment) || body.contains('\0') {
        return Err(invalid());
    }
    if sha256(body.as_bytes()) != hash {
        return Err(Error::mismatch("Documentation"));
    }
    Ok(())
}

fn directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && path.symlink_metadata()?.is_dir() =>
        {
            Ok(())
        }
        Err(_) => Err(Error::invalid(
            "Choose a docs directory without links or file collisions.",
        )),
    }
}

// Preflight the complete tree before publishing new files. Repeated fetches
// may add releases, but never silently overwrite edits or follow file links.
fn publish(root: &Path, game: &str, files: &BTreeMap<String, String>) -> Result<usize> {
    fs::create_dir_all(root)?;
    if !root.symlink_metadata()?.is_dir() {
        return Err(Error::invalid("Choose a directory without links."));
    }
    let base = root.join(game);
    directory(&base)?;
    let mut pending = Vec::new();
    for (name, body) in files {
        let mut path = base.clone();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            if parts.peek().is_some() {
                directory(&path)?;
            }
        }
        match path.symlink_metadata() {
            Ok(m)
                if m.is_file()
                    && m.len() == body.len() as u64
                    && fs::read(&path)? == body.as_bytes() =>
            {
                continue;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => {
                return Err(Error::new(
                    "DOCS_CONFLICT",
                    "Existing document differs or is a link. Use a fresh --output directory.",
                    3,
                ));
            }
        }
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(invalid)?)?;
        tmp.write_all(body.as_bytes())?;
        pending.push((tmp, path));
    }
    let count = pending.len();
    for (tmp, path) in pending {
        tmp.persist_noclobber(path).map_err(|e| e.error)?;
    }
    Ok(count)
}

impl Client {
    pub fn fetch_docs(&self, target: &str, output: Option<PathBuf>) -> Result<Output> {
        let (game, reference) = if setup::is_ref(target) || setup::is_project(target) {
            let item = self.item(target)?;
            (
                field(&item, "game")?.to_owned(),
                Some(field(&item, "ref")?.to_owned()),
            )
        } else {
            (target.to_owned(), None)
        };
        if !segment(&game)
            || !game
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(Error::invalid("Use a game ID or author/mod[@version]."));
        }
        let mut files = BTreeMap::new();
        let mut offset = 0;
        loop {
            let start = offset.to_string();
            let mut query = vec![("game", game.as_str()), ("offset", &start)];
            if let Some(r) = &reference {
                query.push(("ref", r.as_str()));
            }
            let page = parse(
                self.agent
                    .get(self.endpoint("/api/knowledge", &query)?)
                    .call()
                    .map_err(io_error)?,
            )?;
            if page["game"] != game || page["ref"] != json!(reference) {
                return Err(invalid());
            }
            let rows = page["files"].as_array().ok_or_else(invalid)?;
            for row in rows {
                let name = field(row, "path")?;
                let body = field(row, "body")?;
                document(name, body, field(row, "sha256")?)?;
                if files.insert(name.to_owned(), body.to_owned()).is_some() {
                    return Err(invalid());
                }
            }
            if page["next"].is_null() {
                break;
            }
            if rows.is_empty() || page["next"] != files.len() {
                return Err(invalid());
            }
            offset = files.len();
        }
        if files.is_empty() {
            return Err(Error::new(
                "NOT_FOUND",
                "No documentation for this target.",
                6,
            ));
        }
        let root = match output {
            Some(p) => p,
            None => home()?.join("docs"),
        };
        let count = publish(&root, &game, &files)?;
        let dir = root.join(&game);
        Ok(Output {
            human: format!(
                "{} documents · {} new → {}",
                files.len(),
                count,
                escape(&dir.display().to_string())
            ),
            data: json!({"game":game,"ref":reference,"directory":dir,"written":count,"files":files.keys().collect::<Vec<_>>()}),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_markdown() {
        let hash = sha256(b"notes");
        for bad in [
            "../bad.md",
            "/root.md",
            "foo/../x.md",
            "mod\\test.md",
            "C:/temp.md",
            "CON.md",
            "bad.exe",
            "a/.git/n.md",
            "a//b.md",
        ] {
            assert!(document(bad, "notes", &hash).is_err(), "{bad}");
        }
        assert!(document("a/b/Plan 2.md", "notes", &hash).is_ok());
        assert!(document("a.md", "changed", &hash).is_err());
    }
    #[test]
    fn nested_and_repeatable_without_clobber() {
        let tmp = tempfile::tempdir().unwrap();
        let files = BTreeMap::from([
            ("mods/alice/example/details/files.md".into(), "note".into()),
            ("README.md".into(), "hello".into()),
        ]);
        assert_eq!(publish(tmp.path(), "demo", &files).unwrap(), 2);
        assert_eq!(publish(tmp.path(), "demo", &files).unwrap(), 0);
        let file = tmp.path().join("demo/README.md");
        fs::write(&file, "mine").unwrap();
        assert!(publish(tmp.path(), "demo", &files).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "mine");
    }
    #[cfg(unix)]
    #[test]
    fn refuses_linked_subdirectories() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("demo")).unwrap();
        std::os::unix::fs::symlink(tmp.path(), tmp.path().join("demo/mods")).unwrap();
        assert!(
            publish(
                tmp.path(),
                "demo",
                &BTreeMap::from([("mods/x.md".into(), "test".into())])
            )
            .is_err()
        );
        assert!(!tmp.path().join("x.md").exists());
    }
}
