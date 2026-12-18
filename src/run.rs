//! Headless runs: exact script bytes in, logical time and diagnostics out.
//!
//! A request is validated and parsed once into a [`Prepared`] run. Each seed then
//! starts a fresh world and VM, so seeds are independent and can run on any number
//! of worker threads. Each worker reuses the code its earlier seeds compiled.
use crate::{
    assets::{Catalogue, SourceBinding},
    board::{Goal, RESET_UNLOCKS, RunConfig},
    host::{OriginalCollation, OriginalFormat, Services},
    numeric::Duration,
    parse,
    runtime::{Execution, Progress},
    stock::Stock,
    streams::{Entropy, StreamFactory},
    vm::{CodeCache, Vm},
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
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

fn engine_sha256() -> Result<String, String> {
    static HASH: OnceLock<Result<String, String>> = OnceLock::new();
    HASH.get_or_init(|| {
        let path = std::env::current_exe().map_err(|error| error.to_string())?;
        Ok(digest(
            &std::fs::read(path).map_err(|error| error.to_string())?,
        ))
    })
    .clone()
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

/// Where each seed's entropy comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntropyMode {
    /// Operating-system entropy, as in the game. Repeating a seed can give a
    /// different world and time.
    #[default]
    Native,
    /// A surrogate entropy stream derived from the seed. The same seed always
    /// builds the same world, which makes A/B comparisons and engine regression
    /// checks exact. It is not a prediction of the game's own entropy.
    Repeatable,
}

impl EntropyMode {
    fn entropy(self, seed: i32) -> Entropy {
        match self {
            Self::Native => Entropy::native(),
            Self::Repeatable => Entropy::seeded(seed),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Repeatable => "repeatable",
        }
    }
}

/// Reads and verifies an extracted asset bundle.
pub fn load_bundle(assets: &Path, binding: &Path) -> Result<Arc<Catalogue>, String> {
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
    Ok(Arc::new(
        Catalogue::load(assets, &binding).map_err(|error| error.to_string())?,
    ))
}

pub fn execute(assets: &Path, binding: &Path, request_path: &Path) -> Result<Json, String> {
    let request = std::fs::read(request_path).map_err(|error| error.to_string())?;
    execute_bytes(assets, binding, &request, EntropyMode::Native)
}

/// Runs one seed. A parse error in the entry module is reported as a result.
pub fn execute_bytes(
    assets: &Path,
    binding: &Path,
    request: &[u8],
    entropy: EntropyMode,
) -> Result<Json, String> {
    let began = Instant::now();
    let catalogue = load_bundle(assets, binding)?;
    let prepared = match Prepared::prepare(catalogue, request)? {
        Preparation::Ready(prepared) => prepared,
        Preparation::ParseError(report) => return Ok(report),
    };
    let mut result =
        prepared.run_seed_since(prepared.seed, entropy, began, &mut CodeCache::default())?;
    prepared.attach_provenance(&mut result)?;
    Ok(result)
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

/// Strict leaderboard batch: every seed must finish, meet the goal and end with
/// one drone. The first failing seed aborts the batch with an error.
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
    let began = Instant::now();
    let catalogue = load_bundle(assets, binding)?;
    let prepared = match Prepared::prepare(catalogue, request)? {
        Preparation::Ready(prepared) => prepared,
        Preparation::ParseError(report) => {
            let error = &report["error"];
            return Err(format!(
                "entry parse error {} at line {}",
                error["key"], error["location"]["line"]
            ));
        }
    };
    let board = prepared
        .leaderboard()
        .ok_or("seed batches require a leaderboard scenario")?
        .to_owned();
    let workers = worker_count(workers, count);
    let first = prepared.seed;
    let last = last_seed(first, count)?;
    let rows = Mutex::new(vec![None; count as usize]);
    let failure: Mutex<Option<(i32, String)>> = Mutex::new(None);
    let stop = AtomicBool::new(false);
    run_seeds(
        &prepared,
        first,
        count,
        workers,
        EntropyMode::Native,
        &stop,
        |seed, row| {
            let outcome = row.and_then(|row| {
                if passed(&row, true) {
                    Ok(row)
                } else {
                    Err(format!(
                        "seed {seed} failed: {} (goal={}, drones={}, error={})",
                        row["status"], row["goal_met"], row["final_drones"], row["error"]
                    ))
                }
            });
            match outcome {
                Ok(row) => rows.lock().unwrap()[(seed - first) as usize] = Some(row),
                Err(error) => {
                    let mut failure = failure.lock().unwrap();
                    if failure.as_ref().is_none_or(|(prior, _)| seed < *prior) {
                        *failure = Some((seed, error));
                    }
                    stop.store(true, Ordering::Relaxed);
                }
            }
        },
    );
    if let Some((_, error)) = failure.into_inner().unwrap() {
        return Err(error);
    }
    let runs: Vec<Json> = rows.into_inner().unwrap().into_iter().flatten().collect();
    let mut result = json!({
        "schema": "tfwr-rust-batch-v1",
        "mode": "normal",
        "rng_policies": false,
        "entry": prepared.entry,
        "leaderboard": board,
        "first_seed": first,
        "last_seed": last,
        "completed": runs.len(),
        "workers": workers,
        "runs": runs,
        "wall_seconds": began.elapsed().as_secs_f64(),
    });
    prepared.attach_provenance(&mut result)?;
    Ok(result)
}

/// Clamps a requested worker count to the batch size and available CPUs.
pub fn worker_count(requested: usize, count: u32) -> usize {
    let available = thread::available_parallelism().map_or(1, |count| count.get());
    requested.max(1).min(count.max(1) as usize).min(available)
}

pub fn last_seed(first: i32, count: u32) -> Result<i32, String> {
    if count == 0 {
        return Err("seed count must be positive".into());
    }
    first
        .checked_add(i32::try_from(count - 1).map_err(|_| "batch exceeds int32 seeds")?)
        .ok_or_else(|| "batch exceeds int32 seeds".into())
}

/// True when a run finished, reached its goal (for leaderboards) and ended with
/// one drone, i.e. it would count as a completed attempt.
pub fn passed(row: &Json, leaderboard: bool) -> bool {
    row["status"] == "finished"
        && (!leaderboard || (row["goal_met"] == true && row["final_drones"] == 1))
}

/// Runs `count` consecutive seeds from `first` on up to `workers` threads.
/// Workers take the next unstarted seed, so uneven run times stay balanced.
/// `sink` receives every result as soon as it is ready, in completion order.
/// Setting `stop` prevents further seeds from starting.
pub fn run_seeds(
    prepared: &Prepared,
    first: i32,
    count: u32,
    workers: usize,
    entropy: EntropyMode,
    stop: &AtomicBool,
    sink: impl Fn(i32, Result<Json, String>) + Sync,
) {
    schedule(
        first,
        count,
        workers,
        stop,
        CodeCache::default,
        |cache, seed| sink(seed, prepared.run_seed_cached(seed, entropy, cache)),
    );
}

/// Calls `job` once per seed in `first..first + count`, handing the next
/// unstarted seed to whichever worker is free, until done or `stop` is set.
/// Each worker passes its own `state` to every job it runs.
fn schedule<State>(
    first: i32,
    count: u32,
    workers: usize,
    stop: &AtomicBool,
    state: impl Fn() -> State + Sync,
    job: impl Fn(&mut State, i32) + Sync,
) {
    let next = AtomicU64::new(0);
    let count = u64::from(count);
    let work = || {
        let mut state = state();
        while !stop.load(Ordering::Relaxed) {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            job(&mut state, (i64::from(first) + index as i64) as i32);
        }
    };
    if workers <= 1 {
        work();
        return;
    }
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(work);
        }
    });
}

/// Result of preparing a request.
pub enum Preparation {
    Ready(Box<Prepared>),
    /// The entry module did not parse. The report has the error location.
    ParseError(Json),
}

/// A validated request whose entry module has been parsed and whose workspace
/// has been compiled. It can run any number of seeds concurrently.
pub struct Prepared {
    catalogue: Arc<Catalogue>,
    sources: Arc<BTreeMap<String, Vec<u16>>>,
    environment: Arc<crate::ast::Environment>,
    program: Arc<crate::ast::Program>,
    workspace: Arc<[String]>,
    config: RunConfig,
    globals: Option<serde_json::Map<String, Json>>,
    leaderboard: Option<String>,
    entry: String,
    seed: i32,
    maximum: Duration,
    hashes: BTreeMap<String, String>,
    compiler: Json,
    request_sha256: String,
}

impl Prepared {
    pub fn prepare(catalogue: Arc<Catalogue>, request_bytes: &[u8]) -> Result<Preparation, String> {
        let request: Json =
            serde_json::from_slice(request_bytes).map_err(|error| error.to_string())?;
        if request["schema"] != "tfwr-rust-run-v1"
            || request["mode"] != "normal"
            || request["rng_policies"] != false
        {
            return Err("expected tfwr-rust-run-v1, normal mode, RNG policies off".into());
        }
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
        let request_sha256 = digest(request_bytes);
        let sources = Arc::new(sources);
        let source = sources.get(entry).ok_or("entry module not supplied")?;
        let environment = Arc::new(catalogue.parser_environment());
        let program = match parse::parse(source, &environment).and_then(|program| {
            parse::validate(&program)?;
            Ok(program)
        }) {
            Ok(program) => Arc::new(program),
            Err(error) => {
                let mut report = json!({
                    "schema": "tfwr-rust-result-v1",
                    "status": "parse_error",
                    "error": {"key": error.key, "module": entry, "location": position(source, error.start, error.end)},
                    "simulated_ns": 0,
                    "mode": "normal",
                    "rng_policies": false,
                });
                report["sources_sha256"] = json!(hashes);
                report["request_sha256"] = json!(request_sha256);
                report["engine_sha256"] = json!(engine_sha256()?);
                report["compiler_manifest"] = compiler.clone();
                report["game_sha256"] = json!(catalogue.binding.game_hashes);
                report["asset_sha256"] = json!(catalogue.binding.asset_sha256);
                report["standalone"] = json!(true);
                report["native_game_validation"] = json!(false);
                report["engine_parity"] = json!("development");
                return Ok(Preparation::ParseError(report));
            }
        };
        let seed = request["seed"]
            .as_i64()
            .and_then(|seed| i32::try_from(seed).ok())
            .ok_or("seed must be an int32")?;
        if seed < 0 {
            return Err("runs require an explicit nonnegative seed".into());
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
        let leaderboard = request
            .get("leaderboard")
            .map(|value| value.as_str().ok_or("leaderboard must be a string"))
            .transpose()?
            .map(str::to_owned);
        let config = if let Some(board) = &leaderboard {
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
            let mut unlocks: Vec<String> =
                RESET_UNLOCKS.iter().map(|name| (*name).into()).collect();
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
        let workspace = Vm::prepare_workspace(
            &sources,
            order,
            request["workspace_processors"].as_u64().unwrap_or(16) as usize,
        )
        .map_err(|error| format!("workspace: {error:?}"))?;
        let globals = match request.get("globals") {
            None | Some(Json::Null) => None,
            Some(globals) => Some(
                globals
                    .as_object()
                    .ok_or("globals must be an object")?
                    .clone(),
            ),
        };
        Ok(Preparation::Ready(Box::new(Self {
            catalogue,
            sources,
            environment,
            program,
            workspace,
            config,
            globals,
            leaderboard,
            entry: entry.to_owned(),
            seed,
            maximum: Duration(maximum),
            hashes,
            compiler: compiler.clone(),
            request_sha256,
        })))
    }

    pub fn leaderboard(&self) -> Option<&str> {
        self.leaderboard.as_deref()
    }

    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// The seed named in the request.
    pub fn seed(&self) -> i32 {
        self.seed
    }

    pub fn run_seed(&self, seed: i32, entropy: EntropyMode) -> Result<Json, String> {
        self.run_seed_cached(seed, entropy, &mut CodeCache::default())
    }

    /// Runs a seed, reusing code that earlier runs with `cache` parsed and
    /// compiled. Results are identical to a run with a fresh cache.
    pub fn run_seed_cached(
        &self,
        seed: i32,
        entropy: EntropyMode,
        cache: &mut CodeCache,
    ) -> Result<Json, String> {
        self.run_seed_since(seed, entropy, Instant::now(), cache)
    }

    /// Adds source, request, engine and game hashes to a report.
    pub fn attach_provenance(&self, result: &mut Json) -> Result<(), String> {
        result["sources_sha256"] = json!(self.hashes);
        result["compiler_manifest"] = self.compiler.clone();
        result["request_sha256"] = json!(self.request_sha256);
        result["engine_sha256"] = json!(engine_sha256()?);
        result["game_sha256"] = json!(self.catalogue.binding.game_hashes);
        result["asset_sha256"] = json!(self.catalogue.binding.asset_sha256);
        result["standalone"] = json!(true);
        result["native_game_validation"] = json!(false);
        result["engine_parity"] = json!("development");
        Ok(())
    }

    fn run_seed_since(
        &self,
        seed: i32,
        entropy: EntropyMode,
        started: Instant,
        cache: &mut CodeCache,
    ) -> Result<Json, String> {
        let mut factory = StreamFactory::new(entropy.entropy(seed));
        let mut world = self
            .config
            .create_world_for_seed(
                seed,
                Arc::clone(&self.catalogue),
                Arc::new(crate::exact_math::FmaMath),
                &mut factory,
                None,
            )
            .map_err(|error| error.to_string())?;
        if self.maximum.0 == i64::MAX {
            world.set_unbounded_goal(true);
        }
        let mut vm =
            Vm::with_shared_environment(Arc::clone(&self.sources), Arc::clone(&self.environment));
        vm.adopt_cache(std::mem::take(cache));
        vm.use_prepared_workspace(Arc::clone(&self.workspace));
        vm.insert_shared_program(&self.entry, Arc::clone(&self.program));
        let mut execution = Execution::new(world, vm, &self.entry)?;
        let mut host = Services::new(
            Arc::clone(&self.catalogue),
            Box::new(OriginalCollation {
                culture: crate::case::Culture::EnGb,
            }),
            Box::new(OriginalFormat),
        );
        if let Some(globals) = &self.globals {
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
        let execution_wall = initialized.elapsed().as_secs_f64();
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
        let row = json!({
            "schema": "tfwr-rust-result-v1",
            "status": status,
            "error": failure(&execution),
            "mode": "normal",
            "rng_policies": false,
            "entropy": entropy.name(),
            "entry": self.entry,
            "seed": seed,
            "leaderboard": self.leaderboard,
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
                "execution_wall_seconds": execution_wall,
            },
            "final_drones": execution.world.drones.iter().flatten().count(),
        });
        *cache = execution.vm.take_cache();
        Ok(row)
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

#[cfg(test)]
mod tests {
    use super::{last_seed, schedule};
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn schedule_runs_every_seed_once_up_to_the_int32_endpoint() {
        let start = i32::MAX - 9;
        for workers in [1, 4] {
            let seen = Mutex::new(vec![]);
            schedule(
                start,
                10,
                workers,
                &AtomicBool::new(false),
                || (),
                |_, seed| seen.lock().unwrap().push(seed),
            );
            let mut seen = seen.into_inner().unwrap();
            seen.sort();
            assert_eq!(seen, (start..=i32::MAX).collect::<Vec<_>>());
        }
        assert_eq!(last_seed(start, 10).unwrap(), i32::MAX);
        assert!(last_seed(start, 11).is_err());
    }

    #[test]
    fn schedule_stops_starting_seeds_after_stop() {
        let stop = AtomicBool::new(false);
        let seen = Mutex::new(vec![]);
        schedule(
            1,
            100,
            1,
            &stop,
            || (),
            |_, seed| {
                seen.lock().unwrap().push(seed);
                if seed == 3 {
                    stop.store(true, Ordering::Relaxed);
                }
            },
        );
        assert_eq!(seen.into_inner().unwrap(), vec![1, 2, 3]);
    }
}
