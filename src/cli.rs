use crate::extract::{Bundle, digest};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    slice::Iter,
};
use tfwr_engine::run;

const HELP: &str = "\
Run scripts from The Farmer Was Replaced.
\nUsage:
  tfwr-engine script.py [options]
  tfwr-engine extract [--game-root PATH] [--assets-dir PATH]
  tfwr-engine list <leaderboards|items|unlocks>
\nOptions:
  --json                   Print the full result as JSON.
  --game-root PATH         Read data from this Steam installation.
  --assets-dir PATH        Use a specific local asset bundle directory.
  --seed N                 Set the game seed (default: 1).
  --leaderboard NAME       Use a leaderboard's offline start and goal.
  --count N                Run N consecutive leaderboard seeds.
  --jobs N                 Max batch workers (default: 1).
  --simulation FILE        Read starting items, unlocks, globals, and hats from JSON.
  --mining-dlc             Run with the Mining DLC.
  --module PATH            Add a script from another directory (repeatable).
  --no-siblings            Include only the entry and explicit modules.
  --max-simulated-ns N     Limit simulated time in nanoseconds.
  --help                   Show this help.
  --version                Show the version.";

#[derive(Default)]
struct AssetOptions {
    directory: Option<PathBuf>,
    game_root: Option<PathBuf>,
}

impl AssetOptions {
    fn assign(&mut self, flag: &str, iter: &mut Iter<'_, String>) -> Result<bool, String> {
        let place = match flag {
            "--assets-dir" => &mut self.directory,
            "--game-root" => &mut self.game_root,
            _ => return Ok(false),
        };
        *place = Some(argument(flag, iter)?.into());
        Ok(true)
    }

    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut iter = args.iter();
        while let Some(flag) = iter.next() {
            if !options.assign(flag, &mut iter)? {
                return Err(format!("unknown option {flag}. See --help."));
            }
        }
        Ok(options)
    }

    fn open(&self) -> Result<Bundle, String> {
        Bundle::open(self.directory.as_deref(), self.game_root.as_deref())
    }
}

#[derive(Default)]
struct Options {
    assets: AssetOptions,
    entry: Option<PathBuf>,
    modules: Vec<PathBuf>,
    no_siblings: bool,
    json: bool,
    seed: Option<i32>,
    count: Option<u32>,
    jobs: Option<usize>,
    leaderboard: Option<String>,
    simulation: Option<PathBuf>,
    mining: bool,
    maximum: Option<i64>,
}

pub(crate) fn dispatch(args: &[String]) -> ExitCode {
    if args.is_empty()
        || args
            .iter()
            .take_while(|arg| *arg != "--")
            .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args == ["--version"] {
        println!("tfwr-engine {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let result = match args[0].as_str() {
        "extract" => extract_command(&args[1..]),
        "list" => list_command(&args[1..]),
        _ => Options::parse(args).and_then(Options::execute),
    };
    result.unwrap_or_else(|error| {
        eprintln!("tfwr-engine: {error}");
        ExitCode::FAILURE
    })
}

fn argument<'a>(flag: &str, iter: &mut Iter<'a, String>) -> Result<&'a str, String> {
    iter.next()
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn numeric<T: std::str::FromStr>(flag: &str, iter: &mut Iter<'_, String>) -> Result<T, String> {
    let value = argument(flag, iter)?;
    value
        .parse()
        .map_err(|_| format!("invalid value for {flag}: {value}"))
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut result = Self::default();
        let mut iter = args.iter();
        while let Some(flag) = iter.next() {
            if result.assets.assign(flag, &mut iter)? {
                continue;
            }
            match flag.as_str() {
                "--json" => result.json = true,
                "--no-siblings" => result.no_siblings = true,
                "--mining-dlc" => result.mining = true,
                "--module" => result.modules.push(argument(flag, &mut iter)?.into()),
                "--simulation" => result.simulation = Some(argument(flag, &mut iter)?.into()),
                "--leaderboard" => result.leaderboard = Some(argument(flag, &mut iter)?.into()),
                "--seed" => result.seed = Some(numeric(flag, &mut iter)?),
                "--count" => result.count = Some(numeric(flag, &mut iter)?),
                "--jobs" => result.jobs = Some(numeric(flag, &mut iter)?),
                "--max-simulated-ns" => result.maximum = Some(numeric(flag, &mut iter)?),
                "--" => {
                    result.set_entry(argument("script path", &mut iter)?)?;
                    if iter.next().is_some() {
                        return Err("expected one script after --".into());
                    }
                }
                flag if flag.starts_with('-') => {
                    return Err(format!("unknown option {flag}. See --help."));
                }
                path => result.set_entry(path)?,
            }
        }
        if result.entry.is_none() {
            return Err("pass a script file, for example tfwr-engine examples/hello.py".into());
        }
        if result.leaderboard.is_some() && result.simulation.is_some() {
            return Err("choose either --simulation or --leaderboard".into());
        }
        let seed = result.seed.unwrap_or(1);
        if seed < 0 || result.maximum.is_some_and(|limit| limit < 0) {
            return Err("--seed and --max-simulated-ns must be nonnegative".into());
        }
        if let Some(count) = result.count
            && (result.leaderboard.is_none()
                || count == 0
                || u64::from(count) + seed as u64 > (1 << 31))
        {
            return Err(
                "--count requires --leaderboard and a positive seed range within int32".into(),
            );
        }
        if let Some(jobs) = result.jobs
            && (result.count.is_none() || jobs == 0)
        {
            return Err("--jobs requires --count and a positive worker count".into());
        }
        Ok(result)
    }

    fn set_entry(&mut self, path: &str) -> Result<(), String> {
        if self.entry.is_some() {
            return Err("pass one entry script. Add extra modules using --module".into());
        }
        self.entry = Some(path.into());
        Ok(())
    }

    fn request(&self) -> Result<Value, String> {
        let path = self.entry.as_deref().ok_or("pass an entry script")?;
        let entry = script_name(path)?;
        let sources = read_sources(path, &self.modules, !self.no_siblings)?;
        let modules: Map<String, Value> = sources
            .iter()
            .map(|(name, text)| {
                (
                    name.clone(),
                    json!({"output_sha256": digest(text.as_bytes())}),
                )
            })
            .collect();
        let mut request = json!({
            "schema": "tfwr-rust-run-v1",
            "mode": "normal",
            "rng_policies": false,
            "entry": entry,
            "seed": self.seed.unwrap_or(1),
            "installed_dlcs": u8::from(self.mining),
            "compiler_manifest": {
                "mode": "normal",
                "entry": entry,
                "rng_references": [],
                "modules": modules,
            },
        });
        request["sources"] = Value::Object(
            sources
                .into_iter()
                .map(|(name, text)| (name, Value::String(text)))
                .collect(),
        );
        if let Some(leaderboard) = &self.leaderboard {
            request["leaderboard"] = Value::from(leaderboard.as_str());
        } else {
            request["items"] = Value::Object(Map::new());
            request["unlocks"] = Value::Array(vec![]);
            if let Some(scenario) = &self.simulation {
                let settings = read_json(scenario)?;
                let fields = settings
                    .as_object()
                    .ok_or("simulation must be a JSON object")?;
                for (name, value) in fields {
                    match name.as_str() {
                        "items" | "unlocks" | "globals" | "achievement_hats" => {
                            request[name] = value.clone()
                        }
                        _ => return Err(format!("unknown simulation field {name}")),
                    }
                }
            }
        }
        if let Some(maximum) = self.maximum {
            request["max_simulated_ns"] = Value::from(maximum);
        }
        Ok(request)
    }

    fn execute(self) -> Result<ExitCode, String> {
        let request = serde_json::to_vec(&self.request()?).map_err(|error| error.to_string())?;
        let bundle = self.assets.open()?;
        let report = if let Some(count) = self.count {
            run::batch_bytes(
                &bundle.data,
                &bundle.binding,
                &request,
                count,
                self.jobs.unwrap_or(1),
            )
        } else {
            run::execute_bytes(&bundle.data, &bundle.binding, &request)
        }?;
        let completed = self.count.is_some()
            || (report["status"] == "finished"
                && (self.leaderboard.is_none() || report["goal_met"] == true));
        let code = if completed {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
        if self.json {
            return Ok(crate::write_report(&report, code));
        }
        print_report(&report);
        Ok(code)
    }
}

fn script_name(path: &Path) -> Result<&str, String> {
    let name = path
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default();
    if name.is_empty()
        || path
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("py"))
    {
        return Err(format!(
            "expected a .py game script, got {}",
            path.display()
        ));
    }
    Ok(name)
}

fn module_name(path: &Path) -> Result<&str, String> {
    let name = script_name(path)?;
    let valid = matches!(name.as_bytes(), [first, rest @ ..]
        if (first.is_ascii_alphabetic() || *first == b'_')
            && rest.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_'));
    if !valid {
        return Err(format!(
            "expected a game script named like my_script.py, got {}",
            path.display()
        ));
    }
    Ok(name)
}

fn read_sources(
    entry: &Path,
    extras: &[PathBuf],
    siblings: bool,
) -> Result<Vec<(String, String)>, String> {
    let file = entry.file_name().ok_or("expected a script file")?;
    let parent = entry
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|error| format!("{}: {error}", parent.display()))?;
    let entry = parent.join(file);
    let mut paths = Vec::new();
    if siblings {
        for item in
            fs::read_dir(&parent).map_err(|error| format!("{}: {error}", parent.display()))?
        {
            let path = item.map_err(|error| error.to_string())?.path();
            if path != entry && module_name(&path).is_ok() && path.is_file() {
                paths.push(path);
            }
        }
        paths.sort();
    }
    paths.extend(extras.iter().cloned());
    paths.push(entry.clone());
    let mut sources = Vec::new();
    let mut registered = BTreeMap::new();
    for path in paths {
        let name = if path == entry {
            script_name(&path)?
        } else {
            module_name(&path)?
        }
        .to_owned();
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if let Some(prior) = registered.get(&name) {
            if prior == &canonical {
                continue;
            }
            return Err(format!(
                "duplicate module {name}. Use --no-siblings to choose modules explicitly."
            ));
        }
        let source =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        registered.insert(name.clone(), canonical);
        sources.push((name, source));
    }
    Ok(sources)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn extract_command(args: &[String]) -> Result<ExitCode, String> {
    let options = AssetOptions::parse(args)?;
    let directory = Bundle::refresh_at(options.directory.as_deref(), options.game_root.as_deref())?;
    println!("Extracted local game data to {}", directory.display());
    Ok(ExitCode::SUCCESS)
}

fn list_command(args: &[String]) -> Result<ExitCode, String> {
    let (option, flags) = args
        .split_first()
        .ok_or("list expects leaderboards, items, or unlocks")?;
    let (kind, key) = match option.as_str() {
        "leaderboards" => ("LeaderboardSO", "leaderboardName"),
        "items" => ("ItemSO", "itemName"),
        "unlocks" => ("UnlockSO", "unlockName"),
        _ => return Err("list expects leaderboards, items, or unlocks".into()),
    };
    let bundle = AssetOptions::parse(flags)?.open()?;
    let data = read_json(&bundle.data)?;
    let rows = data["objects"]
        .as_array()
        .ok_or("invalid asset catalogue")?;
    let names: BTreeSet<_> = rows
        .iter()
        .filter(|row| row["type"] == kind)
        .map(|row| &row["fields"])
        .filter(|fields| fields["enabled"] != false && fields["enabled"] != 0)
        .filter_map(|fields| fields[key].as_str().filter(|name| !name.is_empty()))
        .collect();
    for name in names {
        println!("{name}");
    }
    Ok(ExitCode::SUCCESS)
}

fn print_report(report: &Value) {
    if let Some(completed) = report["completed"].as_u64() {
        let workers = report["workers"].as_u64().unwrap_or(1);
        let seconds = report["wall_seconds"].as_f64().unwrap_or_default();
        println!(
            "Completed {completed} seeds with {workers} worker(s) in {seconds:.3} s wall time"
        );
        return;
    }
    if let Some(output) = report["output"].as_array() {
        for line in output.iter().filter_map(Value::as_str) {
            println!("{line}");
        }
    }
    if let Some(error) = report["error"]["key"].as_str() {
        let location = &report["error"]["location"];
        let module = location["module"]
            .as_str()
            .or_else(|| report["error"]["module"].as_str());
        let line = location["position"]["line"]
            .as_u64()
            .or_else(|| location["line"].as_u64());
        if let (Some(module), Some(line)) = (module, line) {
            eprintln!("{error} ({module}.py, line {line})");
        } else {
            eprintln!("{error}");
        }
        return;
    }
    let time = report["simulated_ns"].as_i64().unwrap_or_default();
    let seconds = time / 1_000_000_000;
    let nanos = time % 1_000_000_000;
    if report["status"] == "finished" {
        eprintln!("Finished at {seconds}.{nanos:09} s simulated");
        if report["leaderboard"].is_string() && report["goal_met"] == false {
            eprintln!("Leaderboard goal was not reached");
        }
    } else {
        let status = report["status"]
            .as_str()
            .unwrap_or("unknown")
            .replace('_', " ");
        eprintln!("Stopped at {seconds}.{nanos:09} s simulated ({status})");
    }
}

#[cfg(test)]
mod tests {
    use super::Options;

    #[test]
    fn validates_batch_arguments() {
        let args = |values: &[&str]| values.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(Options::parse(&args(&["entry.py"])).is_ok());
        assert!(Options::parse(&args(&["entry.py", "--jobs", "2"])).is_err());
        assert!(
            Options::parse(&args(&[
                "entry.py",
                "--leaderboard",
                "hay",
                "--count",
                "2",
                "--jobs",
                "2"
            ]))
            .is_ok()
        );
    }
}
