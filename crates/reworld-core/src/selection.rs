use crate::{Asset, CATEGORIES, Component, Error, Lock, Manifest, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Filter {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub asset: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Selection {
    pub roots: Vec<String>,
    pub required: Vec<String>,
    pub omitted: Vec<String>,
    pub load_order: Vec<String>,
    pub targets: Vec<String>,
    pub custom: bool,
}

fn matches(categories: &[String], filters: &[String]) -> bool {
    filters.iter().any(|f| categories.contains(f))
}

/// Filter an already validated graph, retaining the relative order of the lock.
pub fn select(m: &Manifest, lock: &Lock, assets: &[Asset], filter: &Filter) -> Result<Selection> {
    for name in filter.include.iter().chain(&filter.exclude) {
        if !CATEGORIES.contains(&name.as_str())
            || (filter.include.contains(name) && filter.exclude.contains(name))
        {
            return Err(Error::new(
                "INVALID_FILTER",
                "Unknown or contradictory category. Check the filter list.",
                2,
            ));
        }
    }
    let asset = filter
        .asset
        .as_ref()
        .map(|id| {
            assets.iter().find(|a| &a.id == id).ok_or_else(|| {
                Error::new("UNKNOWN_ASSET", "Run rw assets to check available IDs.", 3)
            })
        })
        .transpose()?;
    if asset.is_some() && !filter.include.is_empty() {
        return Err(Error::new(
            "INVALID_FILTER",
            "Choose either --asset or --include.",
            2,
        ));
    }

    let components: BTreeMap<_, _> = m.components.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut roots = vec![];
    let mut selected = BTreeSet::new();
    for c in &m.components {
        if let Some(asset) = asset {
            if asset.component != c.id {
                continue;
            }
        } else {
            if !c.root || matches(&c.categories, &filter.exclude) {
                continue;
            }
            if !filter.include.is_empty() {
                if !matches(&c.categories, &filter.include) {
                    continue;
                }
                if c.categories.iter().any(|cat| !filter.include.contains(cat)) {
                    return Err(Error::new(
                        "MIXED_CATEGORY",
                        format!("{} has several categories. Review the full package.", c.id),
                        3,
                    ));
                }
            }
        }
        roots.push(c.id.clone());
        require(
            c,
            &components,
            &filter.exclude,
            &mut selected,
            &mut Vec::new(),
        )?;
    }
    if roots.is_empty() {
        return Err(Error::new(
            "EMPTY_SELECTION",
            "No root matches. Use rw inspect to check categories.",
            3,
        ));
    }

    let (load_order, omitted): (Vec<_>, Vec<_>) = lock
        .load_order
        .iter()
        .cloned()
        .partition(|id| selected.contains(id.as_str()));
    let required = load_order
        .iter()
        .filter(|id| !roots.contains(id))
        .cloned()
        .collect();
    let mut targets = vec![];
    for id in &load_order {
        targets.extend(
            lock.artifacts
                .iter()
                .filter(|a| &a.component == id)
                .map(|a| a.target.clone()),
        );
    }
    targets.extend(
        m.configs
            .iter()
            .filter(|c| selected.contains(c.owner_component.as_str()))
            .map(|c| c.target.clone()),
    );
    Ok(Selection {
        roots,
        required,
        custom: !omitted.is_empty() || asset.is_some(),
        omitted,
        load_order,
        targets,
    })
}

fn require<'a>(
    c: &'a Component,
    map: &BTreeMap<&str, &'a Component>,
    excluded: &[String],
    selected: &mut BTreeSet<&'a str>,
    chain: &mut Vec<&'a str>,
) -> Result<()> {
    if !selected.insert(&c.id) {
        return Ok(());
    }
    chain.push(&c.id);
    if matches(&c.categories, excluded) {
        return Err(Error::new(
            "DEPENDENCY_EXCLUDED",
            format!(
                "{} is required. Remove the conflicting exclusion.",
                chain.join(" -> ")
            ),
            3,
        ));
    }
    for id in &c.requires {
        let dep = map
            .get(id.as_str())
            .ok_or_else(|| Error::invalid("Unknown dependency"))?;
        require(dep, map, excluded, selected, chain)?;
    }
    chain.pop();
    Ok(())
}
