//! Download-only pins. No external origin, digest or redirect host is supplied
//! by a setup or by the registry. These do not grant any staging privileges.
use super::{Error, Package, Result, Url, Value, field, package};

#[derive(Clone, Copy)]
pub(super) struct Archive<'a> {
    pub reference: &'a str,
    pub game: &'a str,
    pub source: &'a str,
    pub archive: &'a str,
    pub sha256: &'a str,
    pub size: u64,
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
        }
    }
}

impl Archive<'_> {
    pub fn allows_redirect(&self, location: &str) -> bool {
        if let Some(mirror) = self.mirror {
            return location == mirror;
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
    },
    Archive {
        reference: "Grantapher/valheim-plus@10.4.0.0",
        game: "valheim",
        source: "https://github.com/Grantapher/ValheimPlus/releases/tag/10.4.0.0",
        archive: "https://github.com/Grantapher/ValheimPlus/releases/download/10.4.0.0/Thunderstore.zip",
        sha256: "f76356bad4358a6fface7479912ff82f4efd131870042b4e7b334672f588d7ea",
        size: 254320,
        mirror: None,
    },
    Archive {
        reference: "BigCheeseThe3st/rdr2-coop@0.9.2.1",
        game: "rdr2",
        source: "https://github.com/BigCheeseThe3st/rdr2-coop/releases/tag/v0.9.2.1",
        archive: "https://github.com/BigCheeseThe3st/rdr2-coop/releases/download/v0.9.2.1/RDR2-Coop-0.9.2.1.zip",
        sha256: "3d0e3bfef657e7db3132a51e3b94c010b96d953f21bb9979a39f9955aa62a345",
        size: 40053544,
        mirror: None,
    },
];

pub(super) fn provider(item: &Value) -> Result<Option<Archive<'static>>> {
    let r = field(item, "ref")?;
    let pin = GITHUB
        .iter()
        .find(|p| p.reference == r)
        .copied()
        .or_else(|| package(r).ok().map(Archive::from));
    let Some(p) = pin else {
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

#[cfg(test)]
mod tests {
    use super::*;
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
