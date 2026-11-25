//! Bound, offline comparison of setup, goal and score boundaries.
use crate::{
    assets::{Catalogue, SourceBinding},
    board::{Goal, RunConfig},
    farm::Unlocks,
    numeric::Duration,
    stock::{Stock, math_max},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};
fn bits(v: f64) -> String {
    format!("{:016X}", v.to_bits())
}
fn number(v: &Value) -> f64 {
    v.as_str()
        .map(|text| {
            f64::from_bits(
                u64::from_str_radix(text.strip_prefix("$f64:").unwrap_or(text), 16).unwrap(),
            )
        })
        .unwrap_or_else(|| v.as_f64().unwrap())
}
pub fn configuration(config: &RunConfig) -> Value {
    let world = &config.world;
    let goal = match &config.goal {
        Goal::Simulation => json!({"kind":"simulation"}),
        Goal::Reset(name) => json!({"kind":"reset","unlock":name}),
        Goal::Resources(stock) => {
            json!({"kind":"resources","items":stock.items.iter().map(|v|bits(*v)).collect::<Vec<_>>()})
        }
    };
    json!({"name":world.leaderboard_name,"type":world.leaderboard_type as i32,"unlocks":world.unlocks,"items":world.items.iter().map(|v|bits(*v)).collect::<Vec<_>>(),"dlcs":world.installed_dlcs,"single_drone":world.single_drone,"fully_generate":world.fully_generate_underground,"whitelist":world.ground_feature_whitelist,"pretended_chunks":world.pretended_feature_chunks,"pretended_depths":world.pretended_chunk_depths,"planting_disabled":world.planting_disabled,"steam_name":config.steam_name,"goal":goal})
}
pub fn verify_bound(
    assets: &Path,
    binding: &Path,
    fixture: &Path,
    reference: &Path,
    oracle_bundle: &Path,
) -> Result<usize, String> {
    crate::verify_world::validate_receipt(binding, fixture, reference, oracle_bundle)?;
    let read = |p: &Path| -> Result<Value, String> {
        serde_json::from_slice(&std::fs::read(p).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    };
    if read(oracle_bundle)?["probe"] != "board" {
        return Err("wrong native probe".into());
    }
    let source = read(binding)?;
    let binding = SourceBinding {
        asset_sha256: source["asset_sha256"].as_str().unwrap().into(),
        unity_version: source["unity_version"].as_str().unwrap().into(),
        game_hashes: serde_json::from_value::<BTreeMap<String, String>>(
            source["game_hashes"].clone(),
        )
        .map_err(|e| e.to_string())?,
    };
    let catalogue = Catalogue::load(assets, &binding).map_err(|e| e.to_string())?;
    let fixture = read(fixture)?;
    let reference = read(reference)?;
    let mut checks = 0;
    for (index, item) in fixture["scores"].as_array().unwrap().iter().enumerate() {
        let score = crate::board::score(
            Duration(item["total"].as_i64().unwrap()),
            item["runs"].as_i64().unwrap() as i32,
            item["success"].as_bool().unwrap(),
        )
        .map_err(|e| e.to_string())?;
        let actual = json!({"average_ticks":score.average_ticks,"milliseconds":bits(score.milliseconds),"limit":score.exceeds_score_limit,"score":score.score});
        if let Some(diff) = crate::verify_world::difference(
            &format!("scores[{index}]"),
            &reference["scores"][index],
            &actual,
        ) {
            return Err(diff);
        }
        checks += 1;
    }
    for (index, item) in fixture["configs"].as_array().unwrap().iter().enumerate() {
        let hats = serde_json::from_value::<Vec<String>>(item["hats"].clone())
            .map_err(|e| e.to_string())?;
        let config = RunConfig::leaderboard(
            &catalogue,
            item["name"].as_str().unwrap(),
            item["installed_dlcs"].as_u64().unwrap() as u32,
            &hats,
        )
        .map_err(|e| e.to_string())?;
        if let Some(diff) = crate::verify_world::difference(
            &format!("configs[{index}]"),
            &reference["configs"][index],
            &configuration(&config),
        ) {
            return Err(diff);
        }
        checks += 1;
    }
    for (index, item) in fixture["goals"].as_array().unwrap().iter().enumerate() {
        let installed = item["installed_dlcs"].as_u64().unwrap() as u32;
        let config =
            RunConfig::leaderboard(&catalogue, item["name"].as_str().unwrap(), installed, &[])
                .map_err(|e| e.to_string())?;
        let mut unlocks = Unlocks::new(installed);
        for key in item["unlocks"].as_array().unwrap() {
            unlocks.set(key.as_str().unwrap(), 1, &catalogue);
        }
        let mut stock = Stock::empty(catalogue.items.len());
        for (key, value) in item["items"].as_object().unwrap() {
            stock.items[catalogue.item_id(key).map_err(|e| e.to_string())?] =
                math_max(0.0, number(value));
        }
        let actual = json!(config.goal.met_values(&unlocks, &catalogue, &stock));
        if let Some(diff) = crate::verify_world::difference(
            &format!("goals[{index}]"),
            &reference["goals"][index],
            &actual,
        ) {
            return Err(diff);
        }
        checks += 1;
    }
    for (index, item) in fixture["unlock_specs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        use crate::board::{UnlockSelection, UnlockSpec};
        let entries = item["entries"].as_array().unwrap();
        let selection = if item["kind"] == "dictionary" {
            UnlockSelection::Dictionary(
                entries
                    .iter()
                    .map(|entry| {
                        (
                            entry["name"].as_str().unwrap().into(),
                            number(&entry["level"]),
                        )
                    })
                    .collect(),
            )
        } else {
            UnlockSelection::List(
                entries
                    .iter()
                    .map(|entry| {
                        if entry.get("level").is_some() {
                            UnlockSpec::Level(
                                entry["name"].as_str().unwrap().into(),
                                number(&entry["level"]),
                            )
                        } else {
                            UnlockSpec::Unlock(entry["name"].as_str().unwrap().into())
                        }
                    })
                    .collect(),
            )
        };
        let actual = match crate::board::unlock_strings(
            &catalogue,
            &selection,
            item["single_drone"].as_bool().unwrap(),
        ) {
            Ok(value) => json!({"value":value}),
            Err(error) => json!({"error":error.0}),
        };
        if let Some(diff) = crate::verify_world::difference(
            &format!("unlock_specs[{index}]"),
            &reference["unlock_specs"][index],
            &actual,
        ) {
            return Err(diff);
        }
        checks += 1;
    }
    Ok(checks)
}
