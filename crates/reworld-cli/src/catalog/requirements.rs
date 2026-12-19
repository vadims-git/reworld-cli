use super::{Value, escape};

/// Show only installation-related edges. Reverse links and lineage are available
/// in JSON, but are never prerequisites for the selected release.
pub(super) fn describe(item: &Value) -> String {
    let Some(rows) = item["relationships"].as_array() else {
        return String::new();
    };
    let mut output = String::new();
    for (relation, heading) in [
        ("runtime", "Game and runtime"),
        ("dependencies", "Required"),
        ("bundled", "Already included"),
        ("includes", "Includes"),
        ("optional", "Optional"),
        ("progress", "Save and story progress"),
        ("backup", "Back up"),
        ("conflicts", "Compatibility"),
    ] {
        let mut first = true;
        for row in rows.iter().filter(|row| row["relation"] == relation) {
            if first {
                output.push_str(&format!("\n{heading}"));
                first = false;
            }
            let label = row["requirement"]
                .as_str()
                .or_else(|| row["title"].as_str());
            output.push_str("\n  - ");
            output.push_str(&escape(label.unwrap_or("Unavailable release")));
            if let Some(pin) = row["ref"].as_str() {
                output.push_str(&format!(" ({})", escape(pin)));
            }
        }
    }
    output
}

/// Match only pinned conflicts in this setup. Optional links and mentions in
/// text are not evidence of a conflict. Report a symmetric pair just once.
pub(super) fn conflicts(items: &[Value]) -> Vec<Value> {
    use std::collections::BTreeSet;
    let pins: BTreeSet<_> = items.iter().filter_map(|v| v["ref"].as_str()).collect();
    let mut pairs = BTreeSet::new();
    let mut warnings = Vec::new();
    for item in items {
        let (Some(origin), Some(rows)) = (item["ref"].as_str(), item["relationships"].as_array())
        else {
            continue;
        };
        for row in rows.iter().filter(|row| row["relation"] == "conflicts") {
            let Some(target) = row["ref"].as_str() else {
                continue;
            };
            if origin != target
                && pins.contains(target)
                && pairs.insert((origin.min(target), origin.max(target)))
            {
                warnings.push(serde_json::json!({
                    "origin":origin, "target":target,
                    "reason":row["requirement"].as_str().unwrap_or("Check release compatibility.")
                }));
            }
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn distinguishes_requirements_from_bundles_and_optional_tools() {
        let item = json!({"relationships":[
            {"relation":"requiredBy", "title":"Other"},
            {"relation":"optional","title":"Controller"},
            {"relation":"dependencies","requirement":"Loader 1+","title":"Loader","ref":"a/b@2"},
            {"relation":"runtime","title":"Host A or Host B"},
            {"relation":"bundled","title":"Driver"},
            {"relation":"progress","title":"Finish the tutorial"},
            {"relation":"dependencies","ref":null}
        ]});
        assert_eq!(
            describe(&item),
            "\nGame and runtime\n  - Host A or Host B\nRequired\n  - Loader 1+ (a/b@2)\n  - Unavailable release\nAlready included\n  - Driver\nOptional\n  - Controller\nSave and story progress\n  - Finish the tutorial"
        );
    }

    #[test]
    fn tolerates_older_servers_and_escapes_catalog_text() {
        assert!(describe(&json!({})).is_empty());
        let item =
            json!({"relationships":[{"relation":"dependencies","title":"x\ny","ref":"\u{1b}[2J"}]});
        assert_eq!(describe(&item), "\nRequired\n  - x\\ny (\\u{1b}[2J)");
    }

    #[test]
    fn only_flags_selected_conflicting_pins_once() {
        let a = json!({"ref":"demo/one@1","relationships":[
            {"relation":"conflicts","ref":"demo/two@1","requirement":"Uses the same file"},
            {"relation":"optional","ref":"demo/other@2"},
            {"relation":"conflicts","ref":"demo/other@1"}
        ]});
        let b = json!({"ref":"demo/two@1","relationships":[
            {"relation":"conflicts","ref":"demo/one@1"}
        ]});
        let other = json!({"ref":"demo/other@2"});
        assert!(conflicts(&[a.clone(), other.clone()]).is_empty());
        assert_eq!(
            conflicts(&[a, b, other]),
            vec![
                json!({"origin":"demo/one@1","target":"demo/two@1","reason":"Uses the same file"})
            ]
        );
    }
}
