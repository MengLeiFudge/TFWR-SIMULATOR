use super::*;

pub(super) fn read_json(path: &Path) -> Result<Json, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
        .map_err(|e| e.to_string())
}

pub(super) struct Imported {
    pub run: RunConfig,
    pub sources: BTreeMap<String, String>,
    pub warnings: Vec<String>,
}

pub(super) fn import(catalogue: &Catalogue, directory: &Path) -> Result<Imported, String> {
    // No create, rename, write, recursive traversal or game interaction here.
    let json = read_json(&directory.join("save.json"))?;
    let unlocks: Vec<String> = serde_json::from_value(json["unlocks"].clone())
        .map_err(|e| format!("save unlocks: {e}"))?;
    let mut warnings = vec!["Imported inventory, unlocks and scripts onto a fresh farm. Native saves do not include resumable farm/VM/clock state.".into()];
    let mut stock = Stock::empty(catalogue.items.len());
    for item in json["items"]["serializeList"]
        .as_array()
        .ok_or("save items.serializeList must be an array")?
    {
        let name = item["name"].as_str().ok_or("save item name missing")?;
        let amount = item["nr"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or("invalid save item amount")?;
        match catalogue.item_id(name) {
            Ok(id) => stock.items[id] = amount,
            Err(_) => warnings.push(format!("Skipped unknown native item: {name}")),
        }
    }
    // Preserve native feature keys, including non-upgrade unlocks. The normal
    // initial_unlock path understands name_N levels and expands their features.
    let mut run =
        RunConfig::simulation(catalogue, unlocks, stock, 0, -1, &[]).map_err(|e| e.to_string())?;
    // Installed native saves are v3 and derive size from expand_N. Older JSONs
    // with grounds/entities need migration and are deliberately not guessed at.
    if json["version"].as_i64() != Some(3) {
        return Err("unsupported native save version (expected 3)".into());
    }
    // Mining resources/unlocks are part of v3, even if no DLC UI is installed.
    let mining = run
        .world
        .unlocks
        .iter()
        .any(|key| key == "mining" || key.starts_with("mining_"));
    run.world.installed_dlcs = u32::from(mining);
    let mut sources = BTreeMap::new();
    for entry in std::fs::read_dir(directory).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        // Do not follow symlinks into backups or other directories.
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "py") {
            let name = path
                .file_stem()
                .and_then(|v| v.to_str())
                .ok_or("non-UTF8 module name")?;
            let source = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            sources.insert(name.into(), source.trim_start_matches('\u{feff}').into());
        }
    }
    Ok(Imported {
        run,
        sources,
        warnings,
    })
}

impl LiveGame {
    /// Exact idle simulation checkpoint. Leaderboard crypto streams and active
    /// VM stacks are intentionally not serialized. Never writes native save paths.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if self.simulation_globals.is_some() {
            return Err("A disposable simulate() child has no persistent checkpoint".into());
        }
        if self.status == Status::Running || self.status == Status::Error {
            return Err("stop execution before saving".into());
        }
        if self.world().leaderboard_type == crate::assets::LeaderboardType::None {
            return Err("ordinary farms use the host's progress save".into());
        }
        if self.world().random.mode != crate::streams::StreamMode::Simulation {
            return Err(
                "leaderboard saves are unsupported; use a sandbox for persistent practice".into(),
            );
        }
        reject_native_destination(path)?;
        let save = json!({"schema":"tfwr-live-save-v1", "engine_version":env!("CARGO_PKG_VERSION"),
            "asset_sha256":self.catalogue.binding.asset_sha256,
            "game_hashes":self.catalogue.binding.game_hashes,
            "unity_version":self.catalogue.binding.unity_version,
            "initial":self.initial,"journal":self.journal,"sources":self.sources,"warnings":self.warnings,
            "time_ns":self.world().clock.now.0});
        let bytes = serde_json::to_vec_pretty(&save).map_err(|e| e.to_string())?;
        std::fs::write(path, bytes).map_err(|e| e.to_string())
    }

    pub(super) fn load(catalogue: Arc<Catalogue>, path: &Path) -> Result<Self, String> {
        let save = read_json(path)?;
        if save["schema"] != "tfwr-live-save-v1"
            || save["engine_version"] != env!("CARGO_PKG_VERSION")
        {
            return Err("unsupported Rust save schema/version".into());
        }
        if save["asset_sha256"] != catalogue.binding.asset_sha256
            || save["unity_version"] != catalogue.binding.unity_version
            || save["game_hashes"] != json!(catalogue.binding.game_hashes)
        {
            return Err("save asset/game binding differs".into());
        }
        let initial = &save["initial"];
        let unlocks: Vec<String> =
            serde_json::from_value(initial["unlocks"].clone()).map_err(|e| e.to_string())?;
        let amounts: Vec<String> =
            serde_json::from_value(initial["items"].clone()).map_err(|e| e.to_string())?;
        let items = Stock {
            items: amounts
                .iter()
                .map(|v| {
                    u64::from_str_radix(v, 16)
                        .map(f64::from_bits)
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<_, _>>()?,
        };
        let seed = initial["seed"]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .ok_or("save seed missing")?;
        let dlcs = initial["installed_dlcs"]
            .as_u64()
            .filter(|v| *v <= 1)
            .ok_or("invalid save DLC mask")?;
        let mut run = RunConfig::simulation(&catalogue, unlocks, items, dlcs as u32, -1, &[])
            .map_err(|e| e.to_string())?;
        if !initial["world_size"].is_null() {
            let size: [i32; 2] =
                serde_json::from_value(initial["world_size"].clone()).map_err(|e| e.to_string())?;
            if size.iter().any(|v| !(1..=32).contains(v)) {
                return Err("invalid saved size".into());
            }
            run.world.world_size = Some(Size {
                width: size[0],
                height: size[1],
            });
        }
        let mut game = Self::construct(catalogue, run, Some(seed))?;
        game.replaying = true;
        let events = save["journal"].as_array().ok_or("save journal missing")?;
        for event in events {
            if let Some(entry) = event["start"].as_str() {
                game.sources =
                    serde_json::from_value(event["sources"].clone()).map_err(|e| e.to_string())?;
                game.start(entry)?;
            } else if event["stop"] == true {
                game.stop();
            } else if let Some(goal) = event["goal"].as_i64().filter(|goal| *goal >= 0) {
                let count = event["count"].as_u64().ok_or("journal count missing")?;
                for _ in 0..count {
                    game.step(goal);
                }
            } else {
                return Err("invalid journal entry".into());
            }
        }
        if game.status == Status::Running
            || game.world().clock.now.0 != save["time_ns"].as_i64().ok_or("saved clock missing")?
        {
            return Err("save replay did not reach its idle checkpoint".into());
        }
        game.sources =
            serde_json::from_value(save["sources"].clone()).map_err(|e| e.to_string())?;
        game.warnings =
            serde_json::from_value(save["warnings"].clone()).map_err(|e| e.to_string())?;
        game.journal = events.clone();
        game.replaying = false;
        game.host.output.clear();
        Ok(game)
    }
}

// Resolve existing ancestors to catch symlinks/junctions as well as literal native
// paths. This guard also applies to paths that have not yet been created.
fn reject_native_destination(path: &Path) -> Result<(), String> {
    let mut ancestor = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    while !ancestor.exists() {
        if !ancestor.pop() {
            return Err("save destination has no existing parent".into());
        }
    }
    let resolved = ancestor.canonicalize().map_err(|e| e.to_string())?;
    let prohibited = |path: &Path| {
        let text = path
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        text.split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .windows(2)
            .any(|parts| parts == ["locallow", "thefarmerwasreplaced"])
    };
    if prohibited(path) || prohibited(&resolved) {
        return Err("Rust saves must be outside the real game's LocalLow directory".into());
    }
    Ok(())
}
