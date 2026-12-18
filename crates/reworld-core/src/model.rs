use crate::{Error, Result, sha256};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const CATEGORIES: &[&str] = &[
    "graphics",
    "cosmetics",
    "characters",
    "gameplay",
    "survival",
    "story",
    "world",
    "economy",
    "ai",
    "multiplayer",
    "vehicles",
    "audio",
    "interface",
    "performance",
    "fixes",
    "framework",
    "total-conversion",
    "other",
];

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub owner: String,
    pub slug: String,
    pub title: String,
    pub version: String,
    pub summary: String,
    pub source_video: Option<String>,
    pub origin: String,
    pub categories: Vec<String>,
    pub modes: Vec<String>,
    pub online_status: String,
    pub redistribution: String,
    pub game: Game,
    pub components: Vec<Component>,
    #[serde(default)]
    pub configs: Vec<Config>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub id: String,
    pub build: String,
    pub adapter: String,
    pub adapter_schema: u32,
    pub loader: String,
    pub loader_version: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub categories: Vec<String>,
    pub root: bool,
    pub requires: Vec<String>,
    pub conflicts: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub file: String,
    pub owner_component: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub schema: u32,
    pub setup_sha256: String,
    pub game_build: String,
    pub adapter_schema: u32,
    pub load_order: Vec<String>,
    pub artifacts: Vec<Artifact>,
    #[serde(default)]
    pub configs: Vec<LockedConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub component: String,
    pub version: String,
    pub source_kind: String,
    pub distribution: String,
    pub format: String,
    pub target: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedConfig {
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub schema: u32,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub component: String,
}

fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(s, "con" | "prn" | "aux" | "nul")
        && !(s.len() == 4
            && (s.starts_with("com") || s.starts_with("lpt"))
            && s.as_bytes()[3].is_ascii_digit())
}

fn release_version(s: &str) -> bool {
    s.split('.').count() == 3
        && s.split('.').all(|n| {
            !n.is_empty()
                && (n == "0" || !n.starts_with('0'))
                && n.bytes().all(|b| b.is_ascii_digit())
        })
}

fn portable_file(s: &str) -> bool {
    // M0 understands short, lowercase adapter paths with a single extension.
    let Some((dir, file)) = s.split_once('/') else {
        return false;
    };
    let Some((stem, ext)) = file.split_once('.') else {
        return false;
    };
    segment(dir) && segment(stem) && segment(ext)
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8], name: &str) -> Result<T> {
    let source = std::str::from_utf8(bytes)
        .map_err(|_| Error::invalid(format!("Invalid UTF-8 in {name}")))?;
    toml::from_str(source).map_err(|_| Error::invalid(format!("Check syntax and fields in {name}")))
}

/// Validate the portable metadata separately from fetching or staging its contents.
pub fn decode(
    setup: &[u8],
    lock_bytes: &[u8],
    index: Option<&[u8]>,
) -> Result<(Manifest, Lock, Vec<Asset>)> {
    let lock: Lock = serde_json::from_slice(lock_bytes)
        .map_err(|_| Error::invalid("Check mods.lock fields and JSON"))?;
    if sha256(setup) != lock.setup_sha256 {
        return Err(Error::mismatch("setup.toml"));
    }
    let manifest: Manifest = parse(setup, "setup.toml")?;
    let index = match index {
        Some(bytes) => parse(bytes, "assets.toml")?,
        None => Index {
            schema: 1,
            assets: vec![],
        },
    };
    if [
        lock.schema,
        manifest.schema,
        index.schema,
        lock.adapter_schema,
        manifest.game.adapter_schema,
    ] != [1; 5]
    {
        return Err(Error::new(
            "UNSUPPORTED_SCHEMA",
            "Only schema 1 is supported. Check for a newer CLI.",
            2,
        ));
    }
    manifest.validate(&lock, &index.assets)?;
    Ok((manifest, lock, index.assets))
}

impl Manifest {
    pub fn reference(&self) -> String {
        format!("{}/{}@{}", self.owner, self.slug, self.version)
    }

    fn validate(&self, lock: &Lock, assets: &[Asset]) -> Result<()> {
        if !segment(&self.owner)
            || !segment(&self.slug)
            || !release_version(&self.version)
            || self.title.trim().is_empty()
            || self.summary.trim().is_empty()
            || self.components.is_empty()
            || self.components.len() > 500
            || self.game.build != lock.game_build
        {
            return Err(Error::invalid(
                "Check release identity, component count and game build",
            ));
        }
        let mut ids = BTreeMap::new();
        let mut roots = BTreeSet::new();
        for c in &self.components {
            if !c
                .id
                .split_once('/')
                .is_some_and(|(a, b)| segment(a) && segment(b))
                || ids.insert(c.id.as_str(), c).is_some()
                || [&c.name, &c.author, &c.description, &c.version]
                    .iter()
                    .any(|v| v.trim().is_empty())
                || c.categories.is_empty()
                || c.categories
                    .iter()
                    .any(|k| !CATEGORIES.contains(&k.as_str()))
            {
                return Err(Error::invalid(
                    "Check component IDs, versions, credits and categories",
                ));
            }
            if c.root {
                roots.extend(&c.categories);
            }
        }
        if roots.is_empty()
            || roots.len() != self.categories.len()
            || roots != self.categories.iter().collect()
        {
            return Err(Error::invalid("Setup categories must match the roots"));
        }

        // A complete order with every dependency strictly earlier also rules out cycles.
        let mut seen = BTreeSet::new();
        for id in &lock.load_order {
            let c = ids
                .get(id.as_str())
                .ok_or_else(|| Error::invalid("Unknown component in load order"))?;
            if !c.requires.iter().all(|r| seen.contains(r)) || !seen.insert(id) {
                return Err(Error::invalid(format!(
                    "Duplicate, missing or out-of-order dependency at {id}"
                )));
            }
            if !c.conflicts.is_empty() {
                if c.conflicts.iter().any(|k| !ids.contains_key(k.as_str())) {
                    return Err(Error::invalid("Unknown conflict ID"));
                }
                return Err(Error::new(
                    "CONFLICT",
                    format!("{id} conflicts with another locked component"),
                    3,
                ));
            }
        }
        if seen.len() != ids.len() {
            return Err(Error::invalid("Incomplete load order"));
        }
        // Walking backwards visits each consumer before its dependencies.
        // No orphaned component may silently disappear from an unfiltered setup.
        let mut reachable: BTreeSet<_> = self
            .components
            .iter()
            .filter(|c| c.root)
            .map(|c| c.id.as_str())
            .collect();
        for id in lock.load_order.iter().rev() {
            if reachable.contains(id.as_str()) {
                reachable.extend(ids[id.as_str()].requires.iter().map(String::as_str));
            }
        }
        if reachable.len() != ids.len() {
            return Err(Error::invalid("A locked component has no selected root"));
        }

        let mut targets = BTreeSet::new();
        let mut covered = BTreeSet::new();
        for a in &lock.artifacts {
            if !portable_file(&a.target) || !targets.insert(&a.target) {
                return Err(Error::new(
                    "UNSAFE_PATH",
                    "Invalid or duplicate artifact target",
                    5,
                ));
            }
            if ids
                .get(a.component.as_str())
                .is_none_or(|c| c.version != a.version)
            {
                return Err(Error::invalid("Artifact component or version mismatch"));
            }
            covered.insert(&a.component);
        }
        if seen != covered {
            return Err(Error::invalid("Missing component artifact"));
        }

        let mut configs = BTreeSet::new();
        for cfg in &self.configs {
            if !portable_file(&cfg.target)
                || !portable_file(&cfg.file)
                || !cfg.file.starts_with("configs/")
                || !targets.insert(&cfg.target)
                || !configs.insert(&cfg.file)
            {
                return Err(Error::new(
                    "UNSAFE_PATH",
                    "Invalid or duplicate configuration path",
                    5,
                ));
            }
            if !ids.contains_key(cfg.owner_component.as_str()) {
                return Err(Error::invalid("Unknown config owner"));
            }
        }
        if configs.len() != lock.configs.len()
            || configs != lock.configs.iter().map(|c| &c.file).collect()
        {
            return Err(Error::invalid("Config lock does not match manifest"));
        }

        let mut asset_ids = BTreeSet::new();
        for asset in assets {
            if !segment(&asset.id)
                || !segment(&asset.kind)
                || !asset_ids.insert(&asset.id)
                || asset.name.trim().is_empty()
                || !ids.contains_key(asset.component.as_str())
            {
                return Err(Error::invalid(
                    "Check asset IDs, types, names and owning components",
                ));
            }
        }
        Ok(())
    }
}
