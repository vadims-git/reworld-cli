//! Download-only pins. No external origin, digest or redirect host is supplied
//! by a setup or by the registry. These do not grant any staging privileges.
use super::{Error, Package, Result, Url, Value, field, json, package};

#[derive(Clone, Copy, serde::Deserialize)]
pub(super) struct Archive<'a> {
    pub reference: &'a str,
    pub game: &'a str,
    pub source: &'a str,
    pub archive: &'a str,
    pub sha256: &'a str,
    pub size: u64,
    pub name: Option<&'a str>,
    #[serde(skip)]
    mirror: Option<&'a str>,
}

impl<'a> From<&'a Package> for Archive<'a> {
    fn from(p: &'a Package) -> Self {
        Self {
            reference: p.reference,
            game: "gta6",
            source: p.source,
            archive: p.archive,
            sha256: p.sha256,
            size: p.size,
            mirror: Some(p.mirror),
            name: None,
        }
    }
}

impl Archive<'_> {
    pub fn allows_redirect(&self, location: &str) -> bool {
        if let Some(mirror) = self.mirror {
            return location == mirror;
        }
        if self
            .archive
            .starts_with("https://thunderstore.io/package/download/")
        {
            return self.name.is_some_and(|name| {
                location == format!("https://ccdn.thunderstore.io/live/repository/packages/{name}")
            });
        }
        if !self.archive.starts_with("https://github.com/") {
            return false;
        }
        // GitHub signs a short-lived URL for each release asset request.
        Url::parse(location).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("release-assets.githubusercontent.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path().starts_with("/github-production-release-asset/")
        })
    }
}

pub(super) const GITHUB: &[Archive<'static>] = &[
    Archive {
        reference: "jackhumbert/let-there-be-flight@0.4.19",
        game: "cyberpunk-2077",
        source: "https://github.com/jackhumbert/let_there_be_flight/releases/tag/v0.4.19",
        archive: "https://github.com/jackhumbert/let_there_be_flight/releases/download/v0.4.19/let_there_be_flight_v0.4.19.zip",
        sha256: "23738ce8578333260ec15971faa41e1106a4977aff5b0a04da9f65acc7952425",
        size: 66993823,
        mirror: None,
        name: None,
    },
    Archive {
        reference: "Grantapher/valheim-plus@10.4.0.0",
        game: "valheim",
        source: "https://github.com/Grantapher/ValheimPlus/releases/tag/10.4.0.0",
        archive: "https://github.com/Grantapher/ValheimPlus/releases/download/10.4.0.0/Thunderstore.zip",
        sha256: "f76356bad4358a6fface7479912ff82f4efd131870042b4e7b334672f588d7ea",
        size: 254320,
        mirror: None,
        name: None,
    },
    Archive {
        reference: "BigCheeseThe3st/rdr2-coop@0.9.2.1",
        game: "rdr2",
        source: "https://github.com/BigCheeseThe3st/rdr2-coop/releases/tag/v0.9.2.1",
        archive: "https://github.com/BigCheeseThe3st/rdr2-coop/releases/download/v0.9.2.1/RDR2-Coop-0.9.2.1.zip",
        sha256: "3d0e3bfef657e7db3132a51e3b94c010b96d953f21bb9979a39f9955aa62a345",
        size: 40053544,
        mirror: None,
        name: None,
    },
];

// Compile the reviewed provider list into the client. A remote manifest
// cannot create a new destination, digest, redirect or staging permission.
static CATALOG: std::sync::LazyLock<Vec<Archive<'static>>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("providers.json")).expect("invalid bundled provider pins")
});

pub(super) fn pins() -> impl Iterator<Item = &'static Archive<'static>> {
    GITHUB.iter().chain(CATALOG.iter())
}

pub(super) fn select(item: &mut Value, file: Option<&str>) -> Result<()> {
    let r = field(item, "ref")?;
    let choices = pins().filter(|p| p.reference == r).collect::<Vec<_>>();
    if file.is_none() && choices.len() <= 1 {
        return Ok(());
    }
    let Some(p) = choices.iter().find(|p| file.is_some() && p.name == file) else {
        return Err(Error::invalid(format!(
            "Choose --file from the release files: {}",
            choices
                .iter()
                .filter_map(|p| p.name)
                .collect::<Vec<_>>()
                .join(", ")
        )));
    };
    if choices.len() > 1 {
        item["filename"] = json!(p.name);
        item["sha256"] = json!(p.sha256);
        item["size"] = json!(p.size);
        if item["mirror"].is_null() {
            item["archive"] = json!(p.archive);
        } else {
            let selected = item["mirror"]["packages"]
                .as_array()
                .and_then(|list| {
                    list.iter()
                        .find(|f| f["name"] == item["filename"] && f["sha256"] == p.sha256)
                })
                .ok_or_else(|| Error::mismatch("Mirror package"))?
                .clone();
            item["mirror"]["sha256"] = selected["sha256"].clone();
            item["archive"] = selected["url"].clone();
        }
    }
    Ok(())
}

pub(super) fn provider(item: &Value) -> Result<Option<Archive<'static>>> {
    let r = field(item, "ref")?;
    let pin = pins()
        .find(|p| p.reference == r && item["sha256"] == p.sha256)
        .copied()
        .or_else(|| package(r).ok().map(Archive::from));
    let Some(p) = pin else {
        if pins().any(|p| p.reference == r) {
            return Err(Error::mismatch("Provider metadata"));
        }
        if item["rights"] == "reference-only" {
            return Err(Error::new(
                "UNSUPPORTED_PACKAGE",
                "No pinned download for this release. Check the original provider.",
                3,
            ));
        }
        return Ok(None);
    };
    if item["rights"] != "reference-only"
        || item["kind"] != "mod"
        || item["game"] != p.game
        || item["sha256"] != p.sha256
        || item["size"] != p.size
        || item["source"] != p.source
    {
        return Err(Error::mismatch("Provider metadata"));
    }
    Ok(Some(p))
}

// A mirror may only change transport. The immutable provider digest and
// source must still match, and bytes always come from the configured origin.
pub(super) fn mirrored(item: &Value) -> Result<bool> {
    let mirror = &item["mirror"];
    if mirror.is_null() {
        return Ok(false);
    }
    let Some(p) = provider(item)? else {
        return Err(Error::mismatch("Mirror provider"));
    };
    if mirror["sha256"] != p.sha256 {
        return Err(Error::mismatch("Mirror pin"));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mirrors_keep_the_creator_pin() {
        let p = GITHUB[0];
        let mut item = json!({"ref":p.reference,"kind":"mod","game":p.game,"source":p.source,"size":p.size,"sha256":p.sha256,"rights":"reference-only"});
        assert!(!mirrored(&item).unwrap());
        item["mirror"] = json!({"sha256":p.sha256});
        assert!(mirrored(&item).unwrap());
        item["mirror"]["sha256"] = json!("changed");
        assert!(mirrored(&item).is_err());
        item["sha256"] = json!("changed");
        assert!(mirrored(&item).is_err());
    }
    #[test]
    fn multi_package_mirror_must_match_selected_pin() {
        let p = CATALOG
            .iter()
            .find(|p| pins().filter(|q| q.reference == p.reference).count() > 1)
            .unwrap();
        let mut item = json!({"ref":p.reference,"game":p.game,"kind":"mod","rights":"reference-only","source":p.source,"mirror":{"packages":[{"name":p.name,"sha256":p.sha256}]}});
        assert!(select(&mut item, None).is_err());
        select(&mut item, p.name).unwrap();
        assert!(mirrored(&item).unwrap());
        item["mirror"]["packages"][0]["sha256"] = json!("wrong");
        assert!(select(&mut item, p.name).is_err());
    }
    #[test]
    fn catalog_pins_are_unique_and_restricted() {
        let mut files = std::collections::BTreeSet::new();
        for p in CATALOG.iter() {
            assert!(crate::catalog::setup::is_ref(p.reference));
            assert!(files.insert((p.reference, p.name)));
            assert!(
                p.archive.starts_with("https://github.com/")
                    || p.archive.starts_with("https://raw.githubusercontent.com/")
                    || p.archive
                        .starts_with("https://thunderstore.io/package/download/")
            );
            assert!(p.size > 0 && p.size <= 256 * 1024 * 1024);
            let mut item = json!({"ref":p.reference,"kind":"mod","game":p.game,"source":p.source,"size":p.size,"sha256":p.sha256,"rights":"reference-only"});
            select(&mut item, p.name).unwrap();
            assert_eq!(provider(&item).unwrap().unwrap().archive, p.archive);
            assert!(!p.allows_redirect("https://example.com/other.zip"));
            item["source"] = json!("https://example.com");
            assert!(provider(&item).is_err());
        }
    }
    #[test]
    fn only_pinned_archives_and_release_cdn_are_accepted() {
        for p in GITHUB {
            let mut item = serde_json::json!({"ref":p.reference,"kind":"mod","game":p.game,"source":p.source,"size":p.size,"sha256":p.sha256,"rights":"reference-only"});
            assert!(provider(&item).unwrap().is_some());
            item["sha256"] = Value::Null;
            assert!(provider(&item).is_err());
            assert!(p.allows_redirect("https://release-assets.githubusercontent.com/github-production-release-asset/42?token=short"));
            assert!(!p.allows_redirect("https://example.org/github-production-release-asset/42"));
            assert!(!p.allows_redirect(
                "http://release-assets.githubusercontent.com/github-production-release-asset/42"
            ));
            assert!(!p.allows_redirect("https://release-assets.githubusercontent.com:8888/github-production-release-asset/42"));
        }
    }
}
