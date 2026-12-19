//! Public flat setups contain only pinned catalog references. No path or command is trusted.
use super::requirements;
use super::{Client, Error, Output, Result, Value, escape, field, home, json, sha256, store};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, io::Read, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    schema: u32,
    game: String,
    runtime: Option<String>,
    #[serde(rename = "testedInPlay")]
    tested: Option<bool>,
    components: Vec<Pin>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    #[serde(rename = "ref")]
    reference: String,
    sha256: String,
}

pub(crate) fn is_ref(s: &str) -> bool {
    let Some((id, v)) = s.split_once('@') else {
        return false;
    };
    is_project(id)
        && !v.is_empty()
        && v.len() <= 60
        && v.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

pub(crate) fn is_project(id: &str) -> bool {
    let Some((owner, slug)) = id.split_once('/') else {
        return false;
    };
    [owner, slug].iter().all(|p| {
        !p.is_empty()
            && p.len() <= 63
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}
impl Client {
    fn resolve(&self, bytes: &[u8], expected_game: Option<&str>) -> Result<Value> {
        let s: Setup = serde_json::from_slice(bytes).map_err(|_| {
            Error::invalid("Expected a schema-1 setup with a flat list of pinned components.")
        })?;
        let game = s.game.as_str();
        if s.schema != 1
            || game.is_empty()
            || expected_game.is_some_and(|g| g != game)
            || s.components.is_empty()
            || s.components.len() > 64
        {
            return Err(Error::invalid(
                "Check setup game, schema and component count (1–64).",
            ));
        }
        let mut seen = BTreeSet::new();
        let mut size = 0;
        let mut items = Vec::new();
        for p in s.components {
            if !is_ref(&p.reference)
                || !seen.insert(p.reference.clone())
                || p.sha256.len() != 64
                || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(Error::invalid("Invalid or duplicate setup pin."));
            }
            let item = self.item(&p.reference)?;
            if item["ref"] != p.reference || item["game"] != game || item["kind"] == "setup" {
                return Err(Error::new(
                    "INCOMPATIBLE_COMPONENT",
                    "Expected a file from this game.",
                    3,
                ));
            }
            if item["sha256"] != p.sha256 {
                return Err(Error::mismatch("Setup component"));
            }
            super::provider(&item)?;
            let bytes = item["size"].as_u64().unwrap_or(u64::MAX);
            if bytes > super::MAX || size + bytes > 256 * 1024 * 1024 {
                return Err(Error::invalid("Setup exceeds preview limits."));
            }
            size += bytes;
            items.push(item)
        }
        Ok(json!({
            "game":s.game, "runtime_claim":s.runtime, "creator_play_claim":s.tested,
            "play_verified":false, "components":items, "total_bytes":size,
            "conflicts":requirements::conflicts(&items)
        }))
    }
    pub(super) fn validate_setup(&self, bytes: &[u8], game: &str) -> Result<()> {
        if bytes.len() > 256 * 1024 {
            return Err(Error::invalid("Setup exceeds 256 KiB."));
        }
        self.resolve(bytes, Some(game)).map(|_| ())
    }
    // Validate a draft against the public catalog without publishing it.
    // This path is CLI-only. MCP callers cannot select local files.
    pub fn draft(&self, path: &Path) -> Result<Output> {
        let bytes = draft_bytes(path)?;
        let report = self.resolve(&bytes, None)?;
        self.describe(report, "local draft", &sha256(&bytes), false)
    }
    pub fn setup(&self, r: &str, pin: Option<&str>, pull: bool) -> Result<Output> {
        let item = self.item(r)?;
        let hash = field(&item, "sha256")?;
        if pin.is_some_and(|s| s != hash) {
            return Err(Error::mismatch("Setup"));
        }
        if item["kind"] != "setup" {
            if pull {
                return self.download(r, None, Some(hash));
            }
            return Err(Error::invalid("Choose a setup reference."));
        }
        if item["size"].as_u64().unwrap_or(u64::MAX) > 256 * 1024 {
            return Err(Error::invalid("Setup exceeds 256 KiB."));
        }
        let b = self.bytes(&item)?;
        let report = self.resolve(&b, Some(field(&item, "game")?))?;
        self.describe(report, field(&item, "ref")?, hash, pull)
    }
    fn describe(&self, mut report: Value, r: &str, hash: &str, pull: bool) -> Result<Output> {
        let mut lines = vec![format!("{} · {} bytes", escape(r), report["total_bytes"])];
        for warning in report["conflicts"].as_array().expect("conflict array") {
            lines.push(format!(
                "Conflict between {} and {}. {}",
                escape(field(warning, "origin")?),
                escape(field(warning, "target")?),
                escape(field(warning, "reason")?)
            ));
        }
        for child in report["components"].as_array().expect("component array") {
            let name = field(child, "ref")?;
            if pull {
                self.download(name, None, Some(field(child, "sha256")?))?;
            }
            lines.push(format!(
                "  {} · {}{}",
                escape(name),
                escape(field(child, "kind")?),
                if child["rights"] == "reference-only" && child["mirror"].is_null() {
                    " · creator download"
                } else {
                    ""
                }
            ));
            if !pull {
                for line in requirements::describe(child).lines() {
                    if !line.is_empty() {
                        lines.push(format!("    {line}"));
                    }
                }
            }
        }
        report["reference"] = json!(r);
        report["sha256"] = json!(hash);
        report["preview_only"] = json!(!pull);
        if pull {
            let parent = home()?.join("setups");
            let path = parent.join(format!("{hash}.json"));
            // A receipt becomes visible only after all referenced files have been verified.
            store(&path, &report)?;
            lines.push("Verified in the Reworld library. No game files changed.".into());
        } else {
            lines.push("Preview only. No files written.".into())
        }
        Ok(Output {
            data: report,
            human: lines.join("\n"),
        })
    }
}
pub fn library() -> Result<Output> {
    let dir = home()?.join("setups");
    let mut list = vec![];
    if dir.try_exists()? {
        for entry in fs::read_dir(dir)?.take(1000) {
            let f = entry?;
            if f.file_type()?.is_file()
                && f.path().extension().is_some_and(|ext| ext == "json")
                && f.metadata()?.len() < 256 * 1024
            {
                let v: Value = serde_json::from_slice(&fs::read(f.path())?)
                    .map_err(|_| Error::invalid("Unreadable setup receipt."))?;
                list.push(json!({"reference":field(&v,"reference")?,"sha256":field(&v,"sha256")?,"game":field(&v,"game")?}))
            }
        }
    }
    list.sort_by_key(|v| v["reference"].to_string());
    let human = if list.is_empty() {
        "No downloaded setups.".into()
    } else {
        list.iter()
            .map(|i| escape(i["reference"].as_str().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(Output {
        data: json!({"setups":list}),
        human,
    })
}

pub(crate) fn draft_bytes(path: &Path) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > 256 * 1024 {
        return Err(Error::invalid(
            "Choose a regular setup JSON file up to 256 KiB.",
        ));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 256 * 1024 {
        return Err(Error::invalid("Setup exceeds 256 KiB."));
    }
    Ok(bytes)
}

// The offline route has exactly one accepted recipe. A path, hook, extra
// component or different pin must never turn a catalog draft into a command.
pub(crate) fn play_recipe(bytes: &[u8]) -> Result<()> {
    let setup: Setup = serde_json::from_slice(bytes).map_err(|_| {
        Error::invalid("Expected a schema-1 setup with a flat list of pinned components.")
    })?;
    let package = &reworld_gta6::native::HOMESTEAD;
    if setup.schema != 1
        || setup.game != "gta6"
        || setup.runtime.as_deref() != Some("vodka")
        || setup.components.len() != 1
        || setup.components[0].reference != package.reference
    {
        return Err(Error::new(
            "UNSUPPORTED_SETUP",
            "Only the reviewed GTA VI Homestead RC18 setup for VODKA is playable.",
            3,
        ));
    }
    if setup.components[0].sha256 != package.sha256 {
        return Err(Error::mismatch("Homestead pin"));
    }
    Ok(())
}
