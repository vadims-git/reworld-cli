//! Never resolve a launcher-provided path outside a user-selected root.
mod detect;
pub use detect::detect;
pub mod native;
pub mod play;
use reworld_core::{Error, Result, sha256};
use serde::{Deserialize, Deserializer, de::MapAccess};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MIB: u64 = 1024 * 1024;
const RUNTIME: &str = "185f9c0a669d08fd0c0a15d0c1cee5bc3661d1eeae5aaadb870fb01c43a14185";
const WINDOWS_LAUNCHER: &str = "3de59787b161300828cf308d5ca8d303f17d043e82b8997819be0642c9f873ba";
const LAUNCHER: &str = "48d7231ce68c0b8d0285b0bb18e10ecc4e728c2019eb4ab4877e54e3e4d12f23";
fn check_path(path: &Path) -> Result<()> {
    for p in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let Ok(m) = p.symlink_metadata() else {
            continue;
        };
        #[cfg(windows)]
        let link = {
            use std::os::windows::fs::MetadataExt;
            m.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let link = m.is_symlink();
        if link {
            return Err(Error::new(
                "LINK_BOUNDARY",
                "Use a physical folder without links.",
                4,
            ));
        }
    }
    Ok(())
}
fn read(p: &Path, max: u64) -> Result<Vec<u8>> {
    check_path(p)?;
    let m = p.symlink_metadata()?;
    if !m.is_file() || m.len() > max {
        return Err(Error::invalid("Expected a bounded regular file"));
    }
    let mut b = Vec::new();
    fs::File::open(p)?.take(max + 1).read_to_end(&mut b)?;
    if b.len() as u64 > max {
        return Err(Error::invalid("File grew above the limit"));
    }
    Ok(b)
}
fn optional(p: &Path, max: u64) -> Result<Option<Vec<u8>>> {
    if p.try_exists()? {
        read(p, max).map(Some)
    } else {
        Ok(None)
    }
}
struct Unique;
impl<'de> serde::de::Visitor<'de> for Unique {
    type Value = BTreeMap<String, Value>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("unique fields")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> std::result::Result<Self::Value, M::Error> {
        let mut v = BTreeMap::new();
        while let Some((k, x)) = m.next_entry::<String, Value>()? {
            if v.insert(k, x).is_some() {
                return Err(serde::de::Error::custom("duplicate key"));
            }
        }
        Ok(v)
    }
}
fn fields<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, Value>, D::Error> {
    d.deserialize_map(Unique)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: String,
    #[serde(deserialize_with = "fields")]
    launch: BTreeMap<String, Value>,
    #[serde(deserialize_with = "fields")]
    settings: BTreeMap<String, Value>,
}
pub fn profile_bytes(b: &[u8]) -> Result<Value> {
    if b.len() > 256 * 1024 {
        return Err(Error::invalid("Profile exceeds 256 KiB"));
    }
    let p: Profile = serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b))
        .map_err(|_| Error::invalid("Expected a VODKA settings export with unique keys"))?;
    if p.name.trim().is_empty()
        || p.name.len() > 128
        || p.name.chars().any(char::is_control)
        || p.launch.get("vsync").is_some_and(|v| !v.is_boolean())
        || p.settings.get("frame_rate").is_some_and(|v| {
            !v.as_str().is_some_and(|s| {
                matches!(
                    s,
                    "30" | "40" | "60" | "90" | "120" | "144" | "unlimited" | "default"
                )
            })
        })
    {
        return Err(Error::invalid(
            "Invalid name, VSync or unsupported frame rate",
        ));
    }
    Ok(
        json!({"format":"vodka-profile","game":"gta6","name":p.name,"sha256":sha256(b),
        "vsync":p.launch.get("vsync"),"frame_rate":p.settings.get("frame_rate"),
        "uninspected_fields":p.launch.len()+p.settings.len()-usize::from(p.launch.contains_key("vsync"))-usize::from(p.settings.contains_key("frame_rate")),
        "game_build":null,"inventory":null,"preview_only":true}),
    )
}
// Bazzite maps /home to /var/home and macOS maps /tmp to /private/tmp.
// Resolve the trusted parent of an explicit selection only. Refuse links at and below it.
fn selected(p: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(p)?;
    if let (Some(parent), Some(name)) = (absolute.parent(), absolute.file_name()) {
        return Ok(parent.canonicalize()?.join(name));
    }
    Ok(absolute)
}
pub fn profile(path: &Path) -> Result<Value> {
    let path = &selected(path)?;
    profile_bytes(&read(path, 256 * 1024)?)
}
fn stamp(data: &[u8]) -> Option<&str> {
    let i = data.windows(15).position(|w| w == b"VODKA-BUILD-ID:")? + 15;
    let s = data.get(i..i + 28)?;
    if s[27] != b';'
        || s[12] != b'-'
        || !s[..12].iter().all(u8::is_ascii_hexdigit)
        || !s[13..27].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    std::str::from_utf8(&s[..27]).ok()
}
fn inventory(roots: &[(String, PathBuf)], warnings: &mut Vec<String>) -> Result<Vec<Value>> {
    let mut list = vec![];
    let mut seen = BTreeMap::new();
    let mut budget = 512 * MIB;
    let mut count = 0;
    for (role, dir) in roots {
        check_path(dir)?;
        if !dir.try_exists()? {
            continue;
        }
        for e in fs::read_dir(dir)? {
            count += 1;
            if count > 2000 {
                return Err(Error::invalid("Too many files in mod folders"));
            }
            let e = e?;
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            let base = lower
                .strip_suffix(".off")
                .or_else(|| lower.strip_suffix(".disabled"))
                .unwrap_or(&lower);
            if !(base.ends_with(".asi") || base.ends_with(".dll")) {
                continue;
            }
            let b = read(&e.path(), budget.min(250 * MIB))?;
            budget -= b.len() as u64;
            let hash = sha256(&b);
            let parked = base != lower;
            let duplicate = !parked && seen.contains_key(base);
            if duplicate {
                warnings.push(
                    if base == "homestead.dll" {
                        "HOMESTEAD_DUPLICATE"
                    } else if seen.get(base) != Some(&hash) {
                        "MOD_CONFLICT"
                    } else {
                        "DUPLICATE_FILE"
                    }
                    .into(),
                );
            } else if !parked {
                seen.insert(base.to_owned(), hash.clone());
            }
            let component = (hash == native::PLUGIN).then_some(native::HOMESTEAD.reference);
            list.push(json!({"file":name,"folder":role,"sha256":hash,"parked":parked,"duplicate":duplicate,"loaded":null,"plugin_ref":component}));
        }
    }
    list.sort_by_key(|x| (x["folder"].to_string(), x["file"].to_string()));
    Ok(list)
}
pub fn scan(root: &Path, extra: Option<&Path>, manager: bool) -> Result<Value> {
    let root = &selected(root)?;
    let extra = extra.map(selected).transpose()?;
    let extra = extra.as_deref();
    check_path(root)?;
    if !root.is_dir() {
        return Err(Error::new(
            "ROOT_REQUIRED",
            "Select an existing runtime directory.",
            4,
        ));
    }
    let mut warnings = vec![];
    let mut roots = vec![];
    let mut version = None;
    let mut build_id = None;
    let mut paired = None;
    let mut variant = None;
    let mut native = None;
    let build = optional(&root.join("BUILD.txt"), 65536)?.unwrap_or_default();
    let line = std::str::from_utf8(&build)
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    for leaf in [
        "bin",
        "bin/larp.exe",
        "vodka.exe",
        "vodka-launcher",
        "vodka-launcher.exe",
        "larp-launcher.exe",
    ] {
        check_path(&root.join(leaf))?
    }
    let vodka = root.join("vodka.exe").is_file();
    let lmb =
        root.join("larp-launcher.exe").is_file() && root.join("bin").is_dir() && !line.is_empty();
    let city = line.starts_with("larpcity") && root.join("bin/larp.exe").is_file();
    if [vodka, lmb, city].into_iter().filter(|b| *b).count() > 1 {
        return Err(Error::new(
            "AMBIGUOUS_RUNTIME",
            "Choose one runner root.",
            4,
        ));
    }
    let id = if vodka {
        let rt = read(&root.join("vodka.exe"), 256 * MIB)?;
        let launcher = if root.join("vodka-launcher").is_file() {
            "vodka-launcher"
        } else {
            "vodka-launcher.exe"
        };
        let ln = optional(&root.join(launcher), 256 * MIB)?;
        build_id = stamp(&rt).map(str::to_owned);
        if let Some(l) = ln {
            paired = Some(build_id.is_some() && stamp(&l) == build_id.as_deref());
            if paired == Some(false) {
                warnings.push("UNPAIRED_RUNTIME".into())
            }
            if paired == Some(true) && sha256(&rt) == RUNTIME {
                variant = match (launcher, sha256(&l).as_str()) {
                    ("vodka-launcher", LAUNCHER) => Some("linux-x86_64"),
                    ("vodka-launcher.exe", WINDOWS_LAUNCHER) => Some("windows-x86_64"),
                    _ => None,
                };
                if variant.is_some() {
                    version = Some("0.7.7".to_owned())
                }
            }
        }
        if manager {
            warnings.push("CHECK_MANAGER_OVERRIDES".into())
        } else if let Some(c) = optional(&root.join("launcher-config.json"), MIB)? {
            let v: Value = serde_json::from_slice(&c)
                .map_err(|_| Error::invalid("Unreadable launcher configuration"))?;
            native = v["launch"]["disableNativeMods"].as_bool().map(|x| !x);
            if v["paths"]["modsDir"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
                && extra.is_none()
            {
                warnings.push("EXTRA_MODS_UNSCANNED".into())
            }
            if v["paths"]["larpExe"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && Path::new(s) != root.join("vodka.exe"))
            {
                warnings.push("CHECK_SELECTED_EXECUTABLE".into())
            }
        }
        if let Some(p) = extra {
            roots.push(("extra".into(), p.to_owned()))
        }
        roots.push(("runtime".into(), root.join("mods")));
        "vodka"
    } else if lmb || city {
        if city {
            let variants = ["nvidia", "amd", "arc", "linux"]
                .into_iter()
                .filter(|v| line.split(|c: char| !c.is_alphanumeric()).any(|w| w == *v))
                .collect::<Vec<_>>();
            if variants.len() == 1 {
                variant = Some(variants[0])
            }
            warnings.push("SEARCH_ORDER_UNKNOWN".into());
        }
        version = line
            .split_whitespace()
            .map(|s| s.trim_start_matches('v'))
            .find(|s| s.split('.').count() == 3 && s.split('.').all(|c| c.parse::<u16>().is_ok()))
            .map(str::to_owned);
        roots.push(("root".into(), root.join("mods")));
        roots.push(("bin".into(), root.join("bin/mods")));
        if let Some(p) = extra {
            roots.push(("shared".into(), p.to_owned()))
        } else {
            warnings.push("SHARED_MODS_UNSCANNED".into())
        }
        if city { "larpcity" } else { "lmb" }
    } else {
        return Err(Error::new(
            "UNKNOWN_RUNTIME",
            "No recognized GTA VI runtime in this directory.",
            3,
        ));
    };
    if version.is_none() {
        warnings.push("UNKNOWN_RUNTIME_VERSION".into())
    }
    warnings.push("GAME_BUILD_UNVERIFIED".into());
    let mut present = BTreeMap::new();
    roots.retain(|(_, p)| present.insert(p.clone(), ()).is_none());
    let mods = inventory(&roots, &mut warnings)?;
    Ok(
        json!({"game":"gta6","game_build":null,"runtime":id,"version":version,"build_stamp":build_id,
        "pair_matches":paired,"variant":variant,"launcher":if manager{"americas"}else{"standalone"},
        "native_enabled":native,"vise_enabled":null,"mods":mods,"warnings":warnings,
        "scope":"read-only partial inventory","play_verified":false}),
    )
}
