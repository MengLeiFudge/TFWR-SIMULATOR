//! Local web UI: `tfwr-sim ui` serves a single page on 127.0.0.1 for running
//! scripts across many seeds and inspecting the results.
//!
//! The server uses only the standard library. It accepts requests only for its
//! own loopback host name and rejects cross-origin writes, so other web pages
//! cannot drive it.
use crate::cli::{self, AssetOptions, RunSettings};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tfwr_sim::{assets::Catalogue, run};

const PAGE: &str = include_str!("index.html");
const MAX_BODY: usize = 64 << 20;
/// Full per-seed reports are kept for this many seeds per run; beyond it only
/// failing seeds keep their full report.
const DETAIL_LIMIT: usize = 20_000;

struct Server {
    host: String,
    origin: String,
    catalogue: Arc<Catalogue>,
    assets_dir: PathBuf,
    leaderboards: Vec<String>,
    runs: Mutex<HashMap<u64, Arc<Job>>>,
    next_id: AtomicU64,
}

struct Job {
    total: u32,
    workers: usize,
    leaderboard: bool,
    began: Instant,
    rows: Mutex<Vec<Value>>,
    details: Mutex<HashMap<i32, Value>>,
    stop: AtomicBool,
    finished: Mutex<Option<f64>>,
}

pub(crate) fn command(args: &[String]) -> Result<ExitCode, String> {
    let mut assets = AssetOptions::default();
    let mut port = 7341_u16;
    let mut open = true;
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        if assets.assign(flag, &mut iter)? {
            continue;
        }
        match flag.as_str() {
            "--port" => {
                let value = cli::argument(flag, &mut iter)?;
                port = value
                    .parse()
                    .map_err(|_| format!("invalid value for --port: {value}"))?;
            }
            "--no-open" => open = false,
            _ => return Err(format!("unknown option {flag}. See --help.")),
        }
    }
    let bundle = assets.open()?;
    let catalogue = run::load_bundle(&bundle.data, &bundle.binding)?;
    let leaderboards = cli::catalogue_names(&bundle, "leaderboards")?;
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|error| format!("cannot listen on 127.0.0.1:{port}: {error}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let url = format!("http://127.0.0.1:{port}/");
    let server = Arc::new(Server {
        host: format!("127.0.0.1:{port}"),
        origin: format!("http://127.0.0.1:{port}"),
        catalogue,
        assets_dir: bundle.data.parent().map(Path::to_owned).unwrap_or_default(),
        leaderboards,
        runs: Mutex::new(HashMap::new()),
        next_id: AtomicU64::new(1),
    });
    println!("TFWR Simulator UI running at {url}");
    println!("Press Ctrl+C to stop.");
    if open {
        open_browser(&url);
    }
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let server = Arc::clone(&server);
        thread::spawn(move || {
            let _ = server.serve(stream);
        });
    }
    Ok(ExitCode::SUCCESS)
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open")
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            kind: "application/json",
            body: serde_json::to_vec(value).unwrap_or_default(),
        }
    }

    fn error(status: u16, message: impl Into<String>) -> Self {
        Self::json(status, &json!({"error": message.into()}))
    }
}

impl Server {
    fn serve(&self, stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let response = match read_request(&mut reader) {
            Ok(request) => self.route(&request),
            Err(error) => Response::error(400, error),
        };
        let mut stream = stream;
        let reason = match response.status {
            200 => "OK",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            _ => "Error",
        };
        write!(
            stream,
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            response.status,
            response.kind,
            response.body.len()
        )?;
        stream.write_all(&response.body)?;
        stream.flush()
    }

    fn route(&self, request: &Request) -> Response {
        // Reject requests addressed to another host name (DNS rebinding) and
        // writes from other origins.
        let host = request.headers.get("host").map(String::as_str);
        if host != Some(self.host.as_str())
            && host != Some(&self.host.replace("127.0.0.1", "localhost"))
        {
            return Response::error(403, "unexpected Host header");
        }
        if request.method != "GET" {
            let origin = request.headers.get("origin").map(String::as_str);
            if origin.is_some_and(|origin| {
                origin != self.origin && origin != self.origin.replace("127.0.0.1", "localhost")
            }) {
                return Response::error(403, "cross-origin request refused");
            }
            if request
                .headers
                .get("content-type")
                .is_none_or(|kind| !kind.starts_with("application/json"))
            {
                return Response::error(400, "expected application/json");
            }
        }
        let parts: Vec<&str> = request.path.trim_matches('/').split('/').collect();
        let result = match (request.method.as_str(), parts.as_slice()) {
            ("GET", [""]) => {
                return Response {
                    status: 200,
                    kind: "text/html; charset=utf-8",
                    body: PAGE.as_bytes().to_vec(),
                };
            }
            ("GET", ["api", "info"]) => Ok(self.info()),
            ("GET", ["api", "folder"]) => folder(request.query.get("path")),
            ("POST", ["api", "runs"]) => self.start(&request.body),
            ("GET", ["api", "runs", id]) => self.poll(id, request.query.get("since")),
            ("GET", ["api", "runs", id, "seeds", seed]) => self.detail(id, seed),
            ("POST", ["api", "runs", id, "stop"]) => self.job(id).map(|job| {
                job.stop.store(true, Ordering::Relaxed);
                json!({"stopping": true})
            }),
            (_, ["api", ..]) => return Response::error(404, "unknown endpoint"),
            _ => return Response::error(404, "not found"),
        };
        match result {
            Ok(value) => Response::json(200, &value),
            Err(error) => Response::error(400, error),
        }
    }

    fn info(&self) -> Value {
        let saves = save_folders()
            .into_iter()
            .map(|path| {
                json!({
                    "name": path.file_name().map(|name| name.to_string_lossy().into_owned()),
                    "path": path.display().to_string(),
                })
            })
            .collect::<Vec<_>>();
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "assets_dir": self.assets_dir.display().to_string(),
            "asset_sha256": self.catalogue.binding.asset_sha256,
            "leaderboards": self.leaderboards,
            "saves": saves,
            "cpus": thread::available_parallelism().map_or(1, |count| count.get()),
        })
    }

    fn job(&self, id: &str) -> Result<Arc<Job>, String> {
        let id: u64 = id.parse().map_err(|_| "invalid run id")?;
        self.runs
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or_else(|| "unknown run".into())
    }

    fn start(&self, body: &[u8]) -> Result<Value, String> {
        let options: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
        let (entry, sources) = sources(&options["source"])?;
        let leaderboard = options["leaderboard"]
            .as_str()
            .filter(|name| !name.is_empty());
        let simulation = match &options["simulation"] {
            Value::Null => None,
            Value::String(text) if text.trim().is_empty() => None,
            Value::String(text) => Some(
                serde_json::from_str::<Value>(text)
                    .map_err(|error| format!("simulation settings: {error}"))?,
            ),
            other => Some(other.clone()),
        };
        let seed = integer(&options["seed"], 1)?;
        let count = integer(&options["count"], 1)?;
        if seed < 0 || seed > i64::from(i32::MAX) {
            return Err("seed must be a nonnegative int32".into());
        }
        let count = u32::try_from(count)
            .ok()
            .filter(|count| *count > 0 && u64::from(*count) + seed as u64 <= 1 << 31)
            .ok_or("count must be positive and keep seeds within int32")?;
        let maximum = match options["max_seconds"].as_f64() {
            Some(seconds) if seconds > 0.0 => Some((seconds * 1e9).min(i64::MAX as f64) as i64),
            _ => None,
        };
        let request = cli::build_request(
            &RunSettings {
                leaderboard,
                simulation: simulation.as_ref(),
                seed: seed as i32,
                mining: options["mining"] == true,
                maximum,
            },
            &entry,
            sources,
        )?;
        let request = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        let prepared = match run::Prepared::prepare(Arc::clone(&self.catalogue), &request)? {
            run::Preparation::Ready(prepared) => prepared,
            run::Preparation::ParseError(report) => {
                return Ok(json!({"parse_error": report["error"]}));
            }
        };
        let jobs = integer(&options["jobs"], 0)?.max(0) as usize;
        let workers = run::worker_count(if jobs == 0 { usize::MAX } else { jobs }, count);
        let entropy = if options["repeatable"] == true {
            run::EntropyMode::Repeatable
        } else {
            run::EntropyMode::Native
        };
        let job = Arc::new(Job {
            total: count,
            workers,
            leaderboard: leaderboard.is_some(),
            began: Instant::now(),
            rows: Mutex::new(Vec::with_capacity(count as usize)),
            details: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
            finished: Mutex::new(None),
        });
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut runs = self.runs.lock().unwrap();
            // Keep memory bounded: drop finished runs beyond the latest few.
            let mut finished: Vec<u64> = runs
                .iter()
                .filter(|(_, job)| job.finished.lock().unwrap().is_some())
                .map(|(id, _)| *id)
                .collect();
            finished.sort_unstable();
            for old in finished.iter().rev().skip(8) {
                runs.remove(old);
            }
            runs.insert(id, Arc::clone(&job));
        }
        let worker_job = Arc::clone(&job);
        thread::spawn(move || {
            let job = worker_job;
            let first = prepared.seed();
            run::run_seeds(
                &prepared,
                first,
                count,
                workers,
                entropy,
                &job.stop,
                |seed, row| {
                    let mut row = row.unwrap_or_else(|error| {
                    json!({"seed": seed, "status": "engine_error", "error": {"key": error}})
                });
                    let compact = compact(&row, job.leaderboard);
                    let keep = compact["passed"] != true || (seed - first) < DETAIL_LIMIT as i32;
                    if keep {
                        if let Some(row) = row.as_object_mut() {
                            row.remove("output_utf16_units");
                            if let Some(Value::Object(items)) = row.get_mut("items") {
                                items.retain(|_, item| item["value"].as_f64() != Some(0.0));
                            }
                        }
                        job.details.lock().unwrap().insert(seed, row);
                    }
                    job.rows.lock().unwrap().push(compact);
                },
            );
            *job.finished.lock().unwrap() = Some(job.began.elapsed().as_secs_f64());
        });
        Ok(json!({
            "id": id,
            "entry": entry,
            "first_seed": seed,
            "count": count,
            "workers": workers,
            "leaderboard": leaderboard,
            "entropy": entropy.name(),
        }))
    }

    fn poll(&self, id: &str, since: Option<&String>) -> Result<Value, String> {
        let job = self.job(id)?;
        let since = since
            .and_then(|value| value.parse().ok())
            .unwrap_or(0_usize);
        let finished = *job.finished.lock().unwrap();
        let rows = job.rows.lock().unwrap();
        let fresh = rows.get(since.min(rows.len())..).unwrap_or_default();
        Ok(json!({
            "state": match finished {
                None if job.stop.load(Ordering::Relaxed) => "stopping",
                None => "running",
                Some(_) if (rows.len() as u32) < job.total => "stopped",
                Some(_) => "done",
            },
            "done": rows.len(),
            "total": job.total,
            "workers": job.workers,
            "wall_seconds": finished.unwrap_or_else(|| job.began.elapsed().as_secs_f64()),
            "rows": fresh,
        }))
    }

    fn detail(&self, id: &str, seed: &str) -> Result<Value, String> {
        let job = self.job(id)?;
        let seed: i32 = seed.parse().map_err(|_| "invalid seed")?;
        job.details
            .lock()
            .unwrap()
            .get(&seed)
            .cloned()
            .ok_or_else(|| "no stored report for this seed".into())
    }
}

fn compact(row: &Value, leaderboard: bool) -> Value {
    let passed = run::passed(row, leaderboard);
    json!({
        "seed": row["seed"],
        "passed": passed,
        "status": row["status"],
        "ns": row["simulated_ns"],
        "ops": row["global_operations"],
        "drones": row["final_drones"],
        "goal": row["goal_met"],
        "reason": if passed { Value::Null } else { Value::from(cli::failure_reason(row)) },
        "wall": row["timing"]["execution_wall_seconds"],
    })
}

fn integer(value: &Value, default: i64) -> Result<i64, String> {
    match value {
        Value::Null => Ok(default),
        Value::String(text) if text.trim().is_empty() => Ok(default),
        Value::String(text) => text
            .trim()
            .parse()
            .map_err(|_| format!("expected an integer, got {text}")),
        other => other
            .as_i64()
            .ok_or_else(|| format!("expected an integer, got {other}")),
    }
}

/// Reads the scripts to run: either a folder on disk (re-read on every run, so
/// edits are picked up) or files uploaded from the page.
fn sources(source: &Value) -> Result<(String, Vec<(String, String)>), String> {
    let entry = source["entry"]
        .as_str()
        .filter(|entry| !entry.is_empty())
        .ok_or("choose an entry script")?;
    let entry = entry.strip_suffix(".py").unwrap_or(entry).to_owned();
    match source["kind"].as_str() {
        Some("folder") => {
            let folder = source["path"].as_str().ok_or("choose a folder")?;
            let path = Path::new(folder).join(format!("{entry}.py"));
            let sources = cli::read_sources(&path, &[], true)?;
            Ok((entry, sources))
        }
        Some("files") => {
            let files: &Map<String, Value> =
                source["files"].as_object().ok_or("no files uploaded")?;
            let mut sources = Vec::new();
            for (name, text) in files {
                let name = name.strip_suffix(".py").unwrap_or(name);
                cli::module_name(Path::new(&format!("{name}.py")))
                    .map_err(|_| format!("{name}.py is not a valid module name"))?;
                let text = text.as_str().ok_or("file contents must be text")?;
                // Like the game, the entry module goes last in the workspace.
                if name != entry {
                    sources.push((name.to_owned(), text.to_owned()));
                }
            }
            let text = files
                .get(&entry)
                .or_else(|| files.get(&format!("{entry}.py")))
                .and_then(Value::as_str)
                .ok_or("the entry script is not among the uploaded files")?;
            sources.sort();
            sources.push((entry.clone(), text.to_owned()));
            Ok((entry, sources))
        }
        _ => Err("unknown script source".into()),
    }
}

fn folder(path: Option<&String>) -> Result<Value, String> {
    let path = PathBuf::from(path.ok_or("missing path")?);
    let mut scripts: Vec<String> = fs::read_dir(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .filter_map(Result::ok)
        .map(|item| item.path())
        .filter(|item| item.is_file() && cli::module_name(item).is_ok())
        .filter_map(|item| Some(item.file_stem()?.to_string_lossy().into_owned()))
        .filter(|name| name != "__builtins__")
        .collect();
    scripts.sort();
    Ok(json!({"path": path.display().to_string(), "scripts": scripts}))
}

/// The game's save folders, each holding one workspace of scripts.
fn save_folders() -> Vec<PathBuf> {
    let mut roots = vec![];
    if let Some(explicit) = std::env::var_os("TFWR_SAVES") {
        roots.push(PathBuf::from(explicit));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        roots.push(
            [
                "AppData",
                "LocalLow",
                "TheFarmerWasReplaced",
                "TheFarmerWasReplaced",
                "Saves",
            ]
            .iter()
            .fold(PathBuf::from(profile), |path, part| path.join(part)),
        );
    }
    let mut folders = vec![];
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        found.sort();
        folders.extend(found);
    }
    folders
}

fn read_request(reader: &mut BufReader<TcpStream>) -> Result<Request, String> {
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let mut parts = line.split_whitespace();
    let method = parts.next().ok_or("empty request")?.to_owned();
    let target = parts.next().ok_or("missing request target")?.to_owned();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let (path, query) = (path.to_owned(), query.to_owned());
    let mut headers = HashMap::new();
    let mut header_bytes = 0;
    loop {
        line.clear();
        let read = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        header_bytes += read;
        if read == 0 || header_bytes > 64 << 10 {
            return Err("malformed headers".into());
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let length: usize = headers
        .get("content-length")
        .map_or(Ok(0), |value| value.parse())
        .map_err(|_| "invalid Content-Length")?;
    if length > MAX_BODY {
        return Err("request body too large".into());
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    let query = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect();
    Ok(Request {
        method,
        path: decode(&path),
        query,
        headers,
        body,
    })
}

fn decode(text: &str) -> String {
    fn hex(byte: u8) -> Option<u8> {
        (byte as char).to_digit(16).map(|digit| digit as u8)
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let escaped = (byte == b'%')
            .then(|| Some(hex(*bytes.get(index + 1)?)? << 4 | hex(*bytes.get(index + 2)?)?))
            .flatten();
        match (byte, escaped) {
            (_, Some(decoded)) => {
                out.push(decoded);
                index += 3;
                continue;
            }
            (b'+', _) => out.push(b' '),
            (byte, _) => out.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{decode, integer};
    use serde_json::json;

    #[test]
    fn decodes_query_text() {
        assert_eq!(decode("C%3A%5CSaves%5CSave2"), "C:\\Saves\\Save2");
        assert_eq!(decode("a+b%"), "a b%");
        assert_eq!(decode("%zz"), "%zz");
        assert_eq!(decode("%E2%9C%93"), "\u{2713}");
    }

    #[test]
    fn reads_integers_from_form_values() {
        assert_eq!(integer(&json!("12"), 1).unwrap(), 12);
        assert_eq!(integer(&json!(""), 3).unwrap(), 3);
        assert_eq!(integer(&json!(null), 3).unwrap(), 3);
        assert!(integer(&json!("x"), 1).is_err());
    }
}
