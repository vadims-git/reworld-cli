//! Verify individual transfers against member pins. Local archives are checked in full.
mod transfer;
use super::{
    Client, Output, display_ref, escape, field, home, invalid, io_error, parse, persist_bytes,
    providers,
};
use reworld_core::{Error, Result, sha256};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Cursor, Read},
    path::PathBuf,
};

const FILE_LIMIT: u64 = 128 << 20;
const TOTAL_LIMIT: u64 = 512 << 20;
const TEXT_LIMIT: u64 = 256 << 10;
const COUNT_LIMIT: usize = 10000;

#[derive(clap::Args, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    /// Omit the release with --query to search indexed paths across mods.
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    /// Original package name, for releases with several downloads.
    #[arg(long)]
    pub file: Option<String>,
    /// Folder or file within the selected package.
    #[arg(long)]
    pub path: Option<String>,
    /// Match part of the path, ignoring case.
    #[arg(long, short)]
    pub query: Option<String>,
    #[arg(long, short)]
    #[serde(default)]
    pub recursive: bool,
    #[arg(long, default_value_t = 0)]
    #[serde(default)]
    pub offset: u32,
}

#[derive(clap::Args, Default)]
pub struct Source {
    /// Choose an original when the mod offers several downloads.
    #[arg(long)]
    pub file: Option<String>,
    /// Read a local copy of the exact original instead of fetching it.
    #[arg(long, requires = "path")]
    pub archive: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Index {
    notices: Option<String>,
    #[serde(rename = "ref")]
    reference: String,
    artifacts: Vec<Artifact>,
}
#[derive(Deserialize)]
struct Artifact {
    name: String,
    size: u64,
    sha256: String,
    format: String,
    storage: Option<String>,
    entries: Vec<Member>,
}
#[derive(Deserialize)]
struct Member {
    span: Option<[u64; 3]>,
    path: String,
    size: u64,
    sha256: String,
}
struct Contents {
    source_archive: Value,
    notices: Option<String>,
    transfer: Value,
    reference: String,
    artifact: Artifact,
    data: BTreeMap<String, Vec<u8>>,
}

struct Transfer {
    data: BTreeMap<String, Vec<u8>>,
    source: &'static str,
    bytes: u64,
}
fn bad_archive() -> Error {
    Error::invalid("Unsafe, corrupt or unsupported package, or archive limit exceeded.")
}
fn safe_path(s: &str) -> Result<String> {
    if s.len() > 2048
        || s.split('/').count() > 64
        || s.chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return Err(bad_archive());
    }
    let path = rar_reader::sanitize_path(s).map_err(|_| bad_archive())?;
    if path != s {
        return Err(bad_archive());
    }
    Ok(path)
}
fn clean(raw: &str) -> Result<String> {
    let s = raw.replace('\\', "/");
    safe_path(s.trim_start_matches("./"))
}
fn hash_ok(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
fn bounded(mut input: impl Read, size: u64) -> Result<Vec<u8>> {
    if size > FILE_LIMIT {
        return Err(bad_archive());
    }
    let mut b = Vec::new();
    (&mut input).take(size + 1).read_to_end(&mut b)?;
    if b.len() as u64 != size {
        return Err(Error::mismatch("File size"));
    }
    Ok(b)
}

impl Artifact {
    fn wanted(&self, path: &str, text: bool) -> Result<BTreeMap<String, &Member>> {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let mut wanted = BTreeMap::new();
        let mut seen = HashSet::new();
        let mut total = 0;
        if self.entries.len() > COUNT_LIMIT {
            return Err(bad_archive());
        }
        for e in &self.entries {
            if !seen.insert(safe_path(&e.path)?.to_lowercase())
                || e.size > FILE_LIMIT
                || !hash_ok(&e.sha256)
            {
                return Err(bad_archive());
            }
            if e.path == path || (!text && e.path.starts_with(&prefix)) {
                total += e.size;
                if total > TOTAL_LIMIT || (text && total > TEXT_LIMIT) {
                    return Err(bad_archive());
                }
                wanted.insert(e.path.clone(), e);
            }
        }
        if wanted.is_empty() {
            return Err(Error::invalid("No matching indexed path."));
        }
        Ok(wanted)
    }
    fn select(&self, bytes: &[u8], path: &str, text: bool) -> Result<BTreeMap<String, Vec<u8>>> {
        if bytes.len() as u64 != self.size || sha256(bytes) != self.sha256 {
            return Err(Error::mismatch("Original package"));
        }
        let wanted = self.wanted(path, text)?;
        let mut out = BTreeMap::new();
        let mut names = HashSet::new();
        let mut visit =
            |name: String, size: u64, read: &mut dyn FnMut() -> Result<Vec<u8>>| -> Result<()> {
                if !names.insert(name.to_lowercase()) || names.len() > COUNT_LIMIT {
                    return Err(bad_archive());
                }
                if let Some(e) = wanted.get(&name) {
                    if e.size != size {
                        return Err(Error::mismatch("Member size"));
                    }
                    let content = read()?;
                    if content.len() as u64 != size || sha256(&content) != e.sha256 {
                        return Err(Error::mismatch("Member"));
                    }
                    out.insert(name, content);
                }
                Ok(())
            };
        match self.format.as_str() {
            "zip" => {
                let mut zip =
                    zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad_archive())?;
                if zip.len() > COUNT_LIMIT {
                    return Err(bad_archive());
                }
                for i in 0..zip.len() {
                    let mut e = zip.by_index(i).map_err(|_| bad_archive())?;
                    if e.is_symlink() || e.encrypted() {
                        return Err(bad_archive());
                    }
                    if e.is_dir() {
                        continue;
                    }
                    let raw = std::str::from_utf8(e.name_raw()).map_err(|_| bad_archive())?;
                    if raw.ends_with('\\') && e.size() == 0 {
                        continue;
                    }
                    let name = clean(raw)?;
                    let size = e.size();
                    if !e.is_file() {
                        return Err(bad_archive());
                    }
                    visit(name, size, &mut || bounded(&mut e, size))?;
                }
            }
            "tar.gz" => {
                let dec = flate2::read::GzDecoder::new(bytes).take(TOTAL_LIMIT);
                let mut tar = tar::Archive::new(dec);
                for (i, e) in tar.entries()?.enumerate() {
                    if i >= COUNT_LIMIT {
                        return Err(bad_archive());
                    }
                    let mut e = e?;
                    let kind = e.header().entry_type();
                    if kind.is_dir() {
                        continue;
                    }
                    if !kind.is_file() {
                        return Err(bad_archive());
                    }
                    let name =
                        clean(std::str::from_utf8(&e.path_bytes()).map_err(|_| bad_archive())?)?;
                    let size = e.size();
                    visit(name, size, &mut || bounded(&mut e, size))?;
                }
            }
            "rar" => {
                let mut limits = rar_reader::Limits::default();
                limits.max_entries = COUNT_LIMIT as u32;
                limits.max_entry_size = FILE_LIMIT;
                limits.max_total_size = TOTAL_LIMIT;
                limits.max_memory = FILE_LIMIT;
                let mut rar = rar_reader::Archive::with_limits(Cursor::new(bytes), limits)
                    .map_err(|_| bad_archive())?;
                for i in 0..rar.entries().len() {
                    let e = &rar.entries()[i];
                    if e.is_dir() {
                        continue;
                    }
                    if !e.is_file() || e.is_link() {
                        return Err(bad_archive());
                    }
                    visit(clean(&e.name)?, e.size, &mut || {
                        rar.extract_to_vec(i).map_err(|_| bad_archive())
                    })?;
                }
            }
            "plain" => visit(
                safe_path(&self.name)?,
                self.size,
                &mut || Ok(bytes.to_vec()),
            )?,
            _ => return Err(bad_archive()),
        }
        if out.len() != wanted.len() {
            return Err(Error::mismatch("Package contents"));
        }
        Ok(out)
    }
}

impl Client {
    fn file_query(&self, pairs: &[(&str, &str)]) -> Result<Value> {
        parse(
            self.agent
                .get(self.endpoint("/api/files", pairs)?)
                .call()
                .map_err(io_error)?,
        )
    }
    pub fn files(&self, q: Listing, other: Option<&str>, paged: bool) -> Result<Output> {
        let mut params = vec![];
        if let Some(r) = &q.reference {
            params.push(("ref", r.as_str()))
        }
        if let Some(f) = &q.file {
            params.push(("file", f.as_str()))
        }
        if let Some(p) = &q.path {
            params.push(("path", p.as_str()))
        }
        if let Some(s) = &q.query {
            params.push(("q", s.as_str()))
        }
        if q.recursive {
            params.push(("recursive", "1"))
        }
        if let Some(b) = other {
            params.push(("other", b))
        }
        if !paged {
            params.push(("limit", "1000"))
        }
        let offset = q.offset.to_string();
        params.push(("offset", &offset));
        let data = self.file_query(&params)?;
        let mut lines = vec![];
        for row in data["items"].as_array().ok_or_else(invalid)? {
            let path = escape(field(row, "path")?);
            let mode = escape(field(row, "type")?);
            let size = row["size"]
                .as_u64()
                .map(|n| format!("{n} B"))
                .unwrap_or_default();
            let origin = if q.reference.is_none() {
                format!("{}  ", escape(field(row, "ref")?))
            } else {
                String::new()
            };
            let file = if q.reference.is_none()
                || data["artifacts"].as_array().is_some_and(|a| a.len() > 1)
            {
                format!("{}  ", escape(field(row, "file")?))
            } else {
                String::new()
            };
            lines.push(format!("{origin}{file}{mode:9} {size:>12}  {path}"))
        }
        if lines.is_empty() {
            lines.push(
                if other.is_some() {
                    "No differences."
                } else {
                    "No matching paths."
                }
                .into(),
            )
        }
        if let Some(n) = data["next"].as_u64() {
            lines.push(format!("More results with --offset {n}"))
        }
        Ok(Output {
            human: lines.join("\n"),
            data,
        })
    }

    fn selected(
        &self,
        r: &str,
        src: &Source,
        path: &str,
        pin: Option<&str>,
        text: bool,
    ) -> Result<Contents> {
        safe_path(path.strip_suffix('/').unwrap_or(path))?;
        let mut item = self.item(r)?;
        let index: Index = serde_json::from_value(
            self.file_query(&[("ref", field(&item, "ref")?), ("view", "manifest")])?,
        )
        .map_err(|_| invalid())?;
        if index.reference != display_ref(&item)? {
            return Err(invalid());
        }
        let mut options = index
            .artifacts
            .into_iter()
            .filter(|a| src.file.as_ref().is_none_or(|f| *f == a.name));
        let artifact = options
            .next()
            .ok_or_else(|| Error::invalid("No indexed package matches this release or --file."))?;
        if options.next().is_some() {
            return Err(Error::invalid("Multiple packages. Select one with --file."));
        }
        if item["sha256"].is_null() && src.archive.is_none()
            || providers::pins()
                .filter(|p| p.reference == item["ref"])
                .count()
                > 1
        {
            providers::select(&mut item, Some(&artifact.name))?;
        }
        if !hash_ok(&artifact.sha256)
            || pin.is_some_and(|p| p != artifact.sha256)
            || artifact.size > FILE_LIMIT
        {
            return Err(Error::mismatch("Pinned artifact"));
        }
        if !artifact.entries.iter().any(|e| {
            (e.path == path && (!text || e.size <= TEXT_LIMIT))
                || (!text
                    && e.path
                        .starts_with(&format!("{}/", path.trim_end_matches('/'))))
        }) {
            return Err(Error::invalid(
                "Choose an indexed path. Text reads require a single UTF-8 file up to 256 KiB.",
            ));
        }
        if item["sha256"].is_string() {
            if item["sha256"] != artifact.sha256 || item["size"] != artifact.size {
                return Err(Error::mismatch("Indexed artifact"));
            }
            providers::provider(&item)?;
        } else if src.archive.is_none() || item["rights"] != "reference-only" {
            return Err(invalid());
        }
        let notices = if providers::mirrored(&item)? {
            let value = index
                .notices
                .filter(|s| !s.trim().is_empty() && s.len() <= 256 * 1024)
                .ok_or_else(invalid)?;
            if item["mirror"]["noticesSha256"] != sha256(value.as_bytes()) {
                return Err(Error::mismatch("Release notices"));
            }
            Some(value)
        } else {
            None
        };
        let cached = home()?.join("library").join(&artifact.sha256);
        let source = src.archive.as_ref().unwrap_or(&cached);
        let result = if src.archive.is_some() || cached.try_exists()? {
            let meta = source.symlink_metadata()?;
            if !meta.is_file() || meta.len() != artifact.size {
                return Err(Error::mismatch("Local package"));
            }
            let bytes = bounded(fs::File::open(source)?, artifact.size)?;
            Transfer {
                data: artifact.select(&bytes, path, text)?,
                source: "local-archive",
                bytes: 0,
            }
        } else {
            artifact.transfer(self, &item, path, text)?
        };
        let data = result.data;
        Ok(Contents {
            source_archive: item["mirror"]["source"].clone(),
            notices,
            transfer: json!({"source":result.source,"bytes":result.bytes,"archiveVerified":result.source=="local-archive"}),
            reference: index.reference,
            artifact,
            data,
        })
    }
    pub fn read_member(&self, r: &str, src: &Source, path: &str) -> Result<Output> {
        let c = self.selected(r, src, path, None, true)?;
        let bytes = c.data.get(path).ok_or_else(invalid)?;
        let text = std::str::from_utf8(bytes)
            .map_err(|_| Error::invalid("Use download --path for binary files."))?;
        if text.contains('\0') {
            return Err(Error::invalid("Use download --path for binary files."));
        }
        Ok(Output {
            human: text.lines().map(escape).collect::<Vec<_>>().join("\n"),
            data: json!({"sourceArchive":c.source_archive,"notices":c.notices,"transfer":c.transfer,"ref":c.reference,"file":c.artifact.name,"path":path,"sha256":sha256(bytes),"text":text,"verified":true}),
        })
    }
    pub fn download_members(
        &self,
        r: &str,
        src: &Source,
        path: &str,
        out: Option<PathBuf>,
        pin: Option<&str>,
    ) -> Result<Output> {
        let c = self.selected(r, src, path, pin, false)?;
        let notices = if let Some(text) = &c.notices {
            let dir = home()?.join("licenses");
            fs::create_dir_all(&dir)?;
            let dest = dir.join(format!("{}.txt", sha256(text.as_bytes())));
            persist_bytes(&dest, text.as_bytes())?;
            Some(dest)
        } else {
            None
        };
        let library = home()?.join("library");
        let is_dir = !c.data.contains_key(path);
        if out.is_none() {
            fs::create_dir_all(&library)?
        }
        if is_dir && let Some(base) = &out {
            // Reserve a new root, never merge into existing trees or follow
            // pre-existing directory links inside them.
            fs::create_dir(base)?;
        }
        let mut saved = vec![];
        for (name, bytes) in &c.data {
            let hash = sha256(bytes);
            let dest = match &out {
                None => library.join(&hash),
                Some(base) if !is_dir => base.clone(),
                Some(base) => {
                    let rest = name
                        .strip_prefix(&format!("{}/", path.trim_end_matches('/')))
                        .ok_or_else(invalid)?;
                    let dest = base.join(safe_path(rest)?);
                    fs::create_dir_all(dest.parent().ok_or_else(invalid)?)?;
                    dest
                }
            };
            persist_bytes(&dest, bytes)?;
            saved.push(json!({"path":name,"size":bytes.len(),"sha256":hash,"output":dest}));
        }
        let mut human = format!(
            "Verified {} files from {} → {}",
            saved.len(),
            escape(&c.reference),
            escape(&out.as_ref().unwrap_or(&library).display().to_string())
        );
        if let Some(dest) = &notices {
            human.push_str(&format!(
                "\nLicense notices → {}",
                escape(&dest.display().to_string())
            ));
        }
        Ok(Output {
            data: json!({"sourceArchive":c.source_archive,"notices":notices,"transfer":c.transfer,"ref":c.reference,"file":c.artifact.name,"archiveSha256":c.artifact.sha256,"verified":true,"files":saved}),
            human,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn fixture(names: &[&str]) -> (Artifact, Vec<u8>) {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut entries = vec![];
        for name in names {
            let b = name.as_bytes();
            zip.start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
            zip.write_all(b).unwrap();
            entries.push(Member {
                span: None,
                path: name.replace('\\', "/"),
                size: b.len() as u64,
                sha256: sha256(b),
            });
        }
        let bytes = zip.finish().unwrap().into_inner();
        (
            Artifact {
                name: "test.zip".into(),
                storage: None,
                size: bytes.len() as u64,
                sha256: sha256(&bytes),
                format: "zip".into(),
                entries,
            },
            bytes,
        )
    }
    #[test]
    fn exact_members_and_folders_verify_both_digests() {
        let (mut a, mut b) = fixture(&[
            "a/config.ini",
            "a/b/icon.png",
            "ab/other",
            "scripts\\main.lua",
        ]);
        assert_eq!(a.select(&b, "a/", false).unwrap().len(), 2);
        assert!(a.select(&b, "a", true).is_err());
        assert_eq!(
            a.select(&b, "scripts/main.lua", true).unwrap()["scripts/main.lua"],
            b"scripts\\main.lua"
        );
        a.entries[0].sha256 = sha256(b"tampered");
        assert!(a.select(&b, "a/config.ini", true).is_err());
        b[0] ^= 1;
        assert!(a.select(&b, "ab/other", true).is_err());
    }
    #[test]
    fn paths_are_portable_unambiguous_and_relative() {
        for n in [
            "",
            "/",
            "../other",
            "./bad",
            "dir/../x",
            "file:stream",
            "C:/temp",
            "aux.txt",
            "file.",
            "a//b",
            "a\\b",
            "bad\nname",
        ] {
            assert!(safe_path(n).is_err(), "{n}")
        }
        let (a, b) = fixture(&["x/item", "x/ITEM"]);
        assert!(a.select(&b, "x", false).is_err());
        let (a, b) = fixture(&["../escape", "valid"]);
        assert!(a.select(&b, "valid", false).is_err());
    }
}
