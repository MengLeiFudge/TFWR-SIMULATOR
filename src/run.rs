//! Headless preflight: exact script bytes in, logical time and diagnostics out.
use crate::{
    assets::{Catalogue, SourceBinding},
    board::{Goal, RESET_UNLOCKS, RunConfig},
    host::{OriginalCollation, OriginalFormat, Services},
    numeric::Duration,
    parse,
    runtime::{Execution, Progress},
    stock::Stock,
    streams::{Entropy, StreamFactory},
    vm::Vm,
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    thread,
    time::Instant,
};
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn read(path: &Path) -> Result<Json, String> {
    serde_json::from_slice(&std::fs::read(path).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())
}
fn strings(value: &Json, label: &str) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{label} must be a string array"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{label} contains a non-string"))
        })
        .collect()
}
fn amount(value: &Json) -> Result<f64, String> {
    if let Some(text) = value.as_str() {
        let bits = text
            .strip_prefix("$f64:")
            .ok_or("numeric text must use $f64: followed by 16 hex digits")?;
        if bits.len() != 16 {
            return Err("binary64 input must contain 16 hex digits".into());
        }
        Ok(f64::from_bits(
            u64::from_str_radix(bits, 16).map_err(|error| error.to_string())?,
        ))
    } else {
        value.as_f64().ok_or_else(|| "invalid numeric input".into())
    }
}
fn position(source: &[u16], start: i32, end: i32) -> Json {
    let start = (start.max(0) as usize).min(source.len());
    let end = (end.max(start as i32) as usize).min(source.len());
    let line = source[..start].iter().filter(|unit| **unit == 10).count() + 1;
    let line_start = source[..start]
        .iter()
        .rposition(|unit| *unit == 10)
        .map_or(0, |index| index + 1);
    let line_end = source[start..]
        .iter()
        .position(|unit| *unit == 10)
        .map_or(source.len(), |index| index + start);
    json!({"start_utf16":start,"end_utf16":end,"line":line,"column_utf16":start-line_start+1,"source_line":String::from_utf16_lossy(&source[line_start..line_end])})
}
pub fn execute(assets: &Path, binding: &Path, request_path: &Path) -> Result<Json, String> {
    let request = std::fs::read(request_path).map_err(|error| error.to_string())?;
    execute_bytes(assets, binding, &request)
}

pub fn execute_bytes(assets: &Path, binding: &Path, request: &[u8]) -> Result<Json, String> {
    execute_request(assets, binding, request, None)
}

pub fn batch(assets: &Path, binding: &Path, request: &Path, count: u32) -> Result<Json, String> {
    batch_with_workers(assets, binding, request, count, 1)
}

pub fn batch_with_workers(
    assets: &Path,
    binding: &Path,
    request: &Path,
    count: u32,
    workers: usize,
) -> Result<Json, String> {
    let request = std::fs::read(request).map_err(|error| error.to_string())?;
    batch_bytes(assets, binding, &request, count, workers)
}

pub fn batch_bytes(
    assets: &Path,
    binding: &Path,
    request: &[u8],
    count: u32,
    workers: usize,
) -> Result<Json, String> {
    if count == 0 || workers == 0 {
        return Err("batch count and worker count must be positive".into());
    }
    let available = thread::available_parallelism().map_or(1, |count| count.get());
    let workers = workers.min(count as usize).min(available);
    execute_request(assets, binding, request, Some((count, workers)))
}

fn execute_request(
    assets: &Path,
    binding: &Path,
    request_bytes: &[u8],
    batch: Option<(u32, usize)>,
) -> Result<Json, String> {
    let began = Instant::now();
    let engine_sha256 = digest(
        &std::fs::read(std::env::current_exe().map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?,
    );
    let request: Json = serde_json::from_slice(request_bytes).map_err(|error| error.to_string())?;
    if request["schema"] != "tfwr-rust-run-v1"
        || request["mode"] != "normal"
        || request["rng_policies"] != false
    {
        return Err("expected tfwr-rust-run-v1, normal mode, RNG policies off".into());
    }
    let binding = read(binding)?;
    let binding = SourceBinding {
        asset_sha256: binding["asset_sha256"]
            .as_str()
            .ok_or("missing asset hash")?
            .into(),
        unity_version: binding["unity_version"]
            .as_str()
            .ok_or("missing Unity version")?
            .into(),
        game_hashes: serde_json::from_value(binding["game_hashes"].clone())
            .map_err(|error| error.to_string())?,
    };
    let catalogue = Arc::new(Catalogue::load(assets, &binding).map_err(|error| error.to_string())?);
    let entry = request["entry"].as_str().ok_or("missing entry module")?;
    let compiler = &request["compiler_manifest"];
    if compiler["mode"] != "normal"
        || compiler["entry"] != entry
        || compiler["rng_references"]
            .as_array()
            .is_none_or(|references| !references.is_empty())
    {
        return Err(
            "a matching normal-mode compiler manifest with no RNG helpers is required".into(),
        );
    }
    let mut sources = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for (name, source) in request["sources"]
        .as_object()
        .ok_or("sources must map module names to emitted text")?
    {
        let source = source.as_str().ok_or("module source must be text")?;
        let hash = digest(source.as_bytes());
        if compiler["modules"][name]["output_sha256"].as_str() != Some(&hash) {
            return Err(format!(
                "emitted source hash differs from compiler manifest: {name}"
            ));
        }
        hashes.insert(name.clone(), hash);
        sources.insert(name.clone(), source.encode_utf16().collect::<Vec<_>>());
    }
    if sources.len()
        != compiler["modules"]
            .as_object()
            .ok_or("compiler modules missing")?
            .len()
    {
        return Err("compiler module set differs from supplied sources".into());
    }
    let sources = Arc::new(sources);
    let source = sources.get(entry).ok_or("entry module not supplied")?;
    let environment = Arc::new(catalogue.parser_environment());
    let program = match parse::parse(source, &environment).and_then(|program| {
        parse::validate(&program)?;
        Ok(program)
    }) {
        Ok(program) => Arc::new(program),
        Err(error) => {
            if batch.is_some() {
                return Err(format!(
                    "entry parse error {} at {}..{}",
                    error.key, error.start, error.end
                ));
            }
            return Ok(
                json!({"schema":"tfwr-rust-result-v1","status":"parse_error","error":{"key":error.key,"module":entry,"location":position(source,error.start,error.end)},"simulated_ns":0,"sources_sha256":hashes,"request_sha256":digest(request_bytes),"engine_sha256":engine_sha256,
                "compiler_manifest":compiler,"game_sha256":binding.game_hashes,"asset_sha256":binding.asset_sha256,"mode":"normal","rng_policies":false,"standalone":true,"native_game_validation":false,"engine_parity":"development"}),
            );
        }
    };
    let seed = request["seed"]
        .as_i64()
        .and_then(|seed| i32::try_from(seed).ok())
        .ok_or("seed must be an int32")?;
    if seed < 0 {
        return Err("preflight requires an explicit nonnegative seed".into());
    }
    let dlcs = match request.get("installed_dlcs") {
        None => 0,
        Some(value) => value
            .as_u64()
            .ok_or("installed_dlcs must be an unsigned integer")?,
    };
    if dlcs > 1 {
        return Err("unsupported DLC mask".into());
    }
    let hats = if request["achievement_hats"].is_null() {
        vec![]
    } else {
        strings(&request["achievement_hats"], "achievement_hats")?
    };
    let maximum = match request.get("max_simulated_ns") {
        None => i64::MAX,
        Some(value) => value
            .as_i64()
            .filter(|value| *value >= 0)
            .ok_or("max_simulated_ns must be a nonnegative int64")?,
    };
    let board = request
        .get("leaderboard")
        .map(|value| value.as_str().ok_or("leaderboard must be a string"))
        .transpose()?;
    let config = if let Some(board) = board {
        RunConfig::leaderboard(&catalogue, board, dlcs as u32, &hats)
            .map_err(|error| error.to_string())?
    } else {
        let mut items = Stock::empty(catalogue.items.len());
        for (name, value) in request["items"]
            .as_object()
            .ok_or("simulation requires an item object")?
        {
            items.items[catalogue.item_id(name).map_err(|error| error.to_string())?] =
                amount(value)?;
        }
        let mut unlocks: Vec<String> = RESET_UNLOCKS.iter().map(|name| (*name).into()).collect();
        unlocks.extend(strings(&request["unlocks"], "unlocks")?);
        RunConfig::simulation(&catalogue, unlocks, items, dlcs as u32, seed, &hats)
            .map_err(|error| error.to_string())?
    };
    let order = if request["workspace_order"].is_null() {
        let mut names: Vec<_> = request["sources"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|name| name.as_str() != entry)
            .cloned()
            .collect();
        names.push(entry.into());
        names
    } else {
        strings(&request["workspace_order"], "workspace_order")?
    };
    let request_sha256 = digest(request_bytes);
    let workspace = Vm::prepare_workspace(
        &sources,
        order,
        request["workspace_processors"].as_u64().unwrap_or(16) as usize,
    )
    .map_err(|error| format!("workspace: {error:?}"))?;
    let prepared = PreparedRun {
        catalogue,
        sources,
        environment,
        program,
        workspace,
        config,
        request: &request,
        entry,
        maximum: Duration(maximum),
    };
    let mut result = if let Some((count, workers)) = batch {
        if board.is_none() {
            return Err("seed batches require a leaderboard scenario".into());
        }
        let last_seed = seed
            .checked_add(i32::try_from(count - 1).map_err(|_| "batch exceeds int32 seeds")?)
            .ok_or("batch exceeds int32 seeds")?;
        let runs = seed_rows(seed, last_seed, workers, |current| {
            prepared.checked_seed(current)
        })?;
        json!({
            "schema": "tfwr-rust-batch-v1",
            "mode": "normal",
            "rng_policies": false,
            "entry": entry,
            "leaderboard": board,
            "first_seed": seed,
            "last_seed": last_seed,
            "completed": runs.len(),
            "workers": workers,
            "runs": runs,
            "wall_seconds": began.elapsed().as_secs_f64(),
        })
    } else {
        prepared.run_seed(seed, began)?
    };
    result["sources_sha256"] = json!(hashes);
    result["compiler_manifest"] = compiler.clone();
    result["request_sha256"] = json!(request_sha256);
    result["engine_sha256"] = json!(engine_sha256);
    result["game_sha256"] = json!(binding.game_hashes);
    result["asset_sha256"] = json!(binding.asset_sha256);
    result["standalone"] = json!(true);
    result["native_game_validation"] = json!(false);
    result["engine_parity"] = json!("development");
    Ok(result)
}

struct PreparedRun<'a> {
    catalogue: Arc<Catalogue>,
    sources: Arc<BTreeMap<String, Vec<u16>>>,
    environment: Arc<crate::ast::Environment>,
    program: Arc<crate::ast::Program>,
    workspace: Arc<[String]>,
    config: RunConfig,
    request: &'a Json,
    entry: &'a str,
    maximum: Duration,
}

impl PreparedRun<'_> {
    fn checked_seed(&self, seed: i32) -> Result<Json, String> {
        let row = self.run_seed(seed, Instant::now())?;
        if row["status"] != "finished" || row["goal_met"] != true || row["final_drones"] != 1 {
            return Err(format!(
                "seed {seed} failed: {} (goal={}, drones={}, error={})",
                row["status"], row["goal_met"], row["final_drones"], row["error"]
            ));
        }
        Ok(row)
    }

    fn run_seed(&self, seed: i32, started: Instant) -> Result<Json, String> {
        let mut factory = StreamFactory::new(Entropy::native());
        let world = self
            .config
            .create_world_for_seed(
                seed,
                Arc::clone(&self.catalogue),
                Arc::new(crate::exact_math::FmaMath),
                &mut factory,
                None,
            )
            .map_err(|error| error.to_string())?;
        let mut vm =
            Vm::with_shared_environment(Arc::clone(&self.sources), Arc::clone(&self.environment));
        vm.use_prepared_workspace(Arc::clone(&self.workspace));
        vm.insert_shared_program(self.entry, Arc::clone(&self.program));
        let mut execution = Execution::new(world, vm, self.entry)?;
        let mut host = Services::new(
            Arc::clone(&self.catalogue),
            Box::new(OriginalCollation {
                culture: crate::case::Culture::EnGb,
            }),
            Box::new(OriginalFormat),
        );
        if let Some(globals) = self.request.get("globals") {
            let globals = globals.as_object().ok_or("globals must be an object")?;
            let main = execution.states[0].as_mut().unwrap();
            execution
                .vm
                .initialize_globals(main, globals, &host)
                .map_err(|error| format!("initial globals: {error:?}"))?;
        }
        let initialized = Instant::now();
        let mut events = 0_u64;
        let progress = loop {
            let progress = execution.advance(self.maximum, &mut host)?;
            events = events.wrapping_add(1);
            if !matches!(progress, Progress::Timer | Progress::Execution) {
                break progress;
            }
        };
        let status = match progress {
            Progress::Finished => "finished",
            Progress::Goal => "simulation_limit",
            Progress::Deadlocked => "deadlocked",
            Progress::Paused => "runtime_error",
            Progress::Fault => "native_runtime_fault",
            _ => unreachable!(),
        };
        let items: BTreeMap<_, _> = self
            .catalogue
            .items
            .iter()
            .map(|definition| {
                let value = execution.world.stock.items[definition.id];
                let bits = format!("{:016x}", value.to_bits());
                (
                    definition.name.clone(),
                    json!({"value": value, "bits": bits}),
                )
            })
            .collect();
        let goal = &self.config.goal;
        Ok(json!({
            "schema": "tfwr-rust-result-v1",
            "status": status,
            "error": failure(&execution),
            "mode": "normal",
            "rng_policies": false,
            "entry": self.entry,
            "seed": seed,
            "leaderboard": self.request["leaderboard"],
            "simulated_ns": execution.world.clock.now.0,
            "simulated_seconds": execution.world.clock.now.seconds(),
            "global_operations": execution.global_ops,
            "global_operations_bits": format!("{:016x}", execution.global_ops.to_bits()),
            "used_power": execution.world.used_power,
            "goal_met": progress == Progress::Finished && goal.met(&execution.world),
            "goal_type": match goal {
                Goal::Simulation => "simulation",
                Goal::Reset(_) => "reset",
                Goal::Resources(_) => "resources",
            },
            "items": items,
            "output": host.output.iter().map(|units| String::from_utf16_lossy(units)).collect::<Vec<_>>(),
            "output_utf16_units": host.output,
            "events": events,
            "timing": {
                "initialization_wall_seconds": (initialized - started).as_secs_f64(),
                "execution_wall_seconds": initialized.elapsed().as_secs_f64(),
            },
            "final_drones": execution.world.drones.iter().flatten().count(),
        }))
    }
}

fn failure(execution: &Execution) -> Json {
    let Some(error) = execution
        .failure
        .as_ref()
        .or(execution.native_fault.as_ref())
    else {
        return Json::Null;
    };
    let vm = &execution.vm;
    let location = error.location.map(|location| {
        let code = &vm.codes[location.module as usize];
        let node = &code.program.nodes[location.node];
        let start = if error.start >= 0 {
            error.start
        } else {
            node.start
        };
        let end = if error.end >= 0 { error.end } else { node.end };
        json!({"module": code.name, "position": position(&vm.sources[&code.name], start, end)})
    });
    let stack: Vec<_> = execution
        .states
        .get(error.drone)
        .and_then(Option::as_ref)
        .into_iter()
        .flat_map(|state| &state.active.calls)
        .filter_map(|scope| vm.scopes[*scope as usize].function)
        .map(|location| {
            let code = &vm.codes[location.module as usize];
            let name = match &code.program.nodes[location.node].form {
                crate::ast::Form::Function { name, .. } => name,
                _ => "",
            };
            json!({"module": code.name, "function": name})
        })
        .collect();
    json!({"key": error.key, "drone": error.drone, "location": location, "stack": stack})
}

fn seed_rows<T: Send>(
    first: i32,
    last: i32,
    workers: usize,
    run: impl Fn(i32) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    if workers == 1 {
        return (first..=last).map(run).collect();
    }

    let first = i64::from(first);
    let end = i64::from(last) + 1;
    let cutoff = AtomicI64::new(end);
    let count = end - first;
    let workers = workers as i64;
    thread::scope(|scope| {
        let mut tasks = Vec::new();
        for worker in 0..workers {
            let start = first + count * worker / workers;
            let end = first + count * (worker + 1) / workers;
            let cutoff = &cutoff;
            let run = &run;
            let task = thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let mut rows = Vec::new();
                    for seed in start..end {
                        if seed >= cutoff.load(Ordering::Relaxed) {
                            break;
                        }
                        match run(seed as i32) {
                            Ok(row) => rows.push(row),
                            Err(error) => {
                                cutoff.fetch_min(seed, Ordering::Relaxed);
                                return Err(error);
                            }
                        }
                    }
                    Ok(rows)
                })
                .map_err(|error| {
                    cutoff.store(first, Ordering::Relaxed);
                    format!("starting a seed worker: {error}")
                })?;
            tasks.push(task);
        }
        let mut rows = Vec::new();
        for task in tasks {
            rows.extend(task.join().map_err(|_| "seed worker panicked")??);
        }
        Ok(rows)
    })
}

#[cfg(test)]
mod tests {
    use super::seed_rows;

    #[test]
    fn parallel_batches_keep_seed_order_and_int32_endpoint() {
        let start = i32::MAX - 9;
        let serial = seed_rows(start, i32::MAX, 1, Ok).unwrap();
        assert_eq!(seed_rows(start, i32::MAX, 4, Ok).unwrap(), serial);
        assert_eq!(serial.len(), 10);
    }

    #[test]
    fn parallel_batches_return_the_first_failed_seed() {
        let result = seed_rows(1, 12, 3, |seed| {
            if seed == 3 || seed == 6 {
                Err(format!("seed {seed}"))
            } else {
                Ok(seed)
            }
        });
        assert_eq!(result.unwrap_err(), "seed 3");
    }
}
