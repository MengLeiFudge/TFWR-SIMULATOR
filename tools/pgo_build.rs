//! Run from the repository root with llvm-tools installed:
//! cargo run --example pgo_build -- path/to/script.py:leaderboard[:mining] --seeds 2
//! A training directory named after a leaderboard can instead contain ENTRY
//! (the module name) and an optional MINING marker. Set --jobs to cap parallelism.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
struct Run {
    script: PathBuf,
    board: String,
    mining: bool,
}
impl Run {
    fn parse(input: &str) -> Result<Self> {
        let path = Path::new(input);
        if path.is_dir() {
            let entry = fs::read_to_string(path.join("ENTRY"))?;
            return Ok(Self {
                script: path.join(format!("{}.py", entry.trim())),
                board: path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid workload directory")?
                    .into(),
                mining: path.join("MINING").exists(),
            });
        }
        let (file, spec) = input
            .rsplit_once(".py:")
            .ok_or("expected SCRIPT.py:LEADERBOARD[:mining] or a workload directory")?;
        let board = spec.strip_suffix(":mining").unwrap_or(spec);
        if board.is_empty() || board.contains(':') {
            return Err(format!("invalid leaderboard in {input}").into());
        }
        Ok(Self {
            script: format!("{file}.py").into(),
            board: board.into(),
            mining: board != spec,
        })
    }
    fn train(&self, exe: &Path, profiles: &Path, seeds: usize) -> Result<()> {
        let mut cmd = Command::new(exe);
        cmd.arg(&self.script)
            .args([
                "--leaderboard",
                &self.board,
                "--seed",
                "1",
                "--count",
                &seeds.to_string(),
                "--jobs",
                "1",
                "--repeatable",
            ])
            .env("LLVM_PROFILE_FILE", profiles.join("%p-%m.profraw"))
            .stdout(Stdio::null());
        if self.mining {
            cmd.arg("--mining-dlc");
        }
        let output = cmd.output()?;
        if !matches!(output.status.code(), Some(0 | 1)) || output.stderr.starts_with(b"tfwr-sim:") {
            return Err(format!(
                "training {} failed: {}",
                self.board,
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        Ok(())
    }
}
fn rustc(args: &[&str]) -> Result<String> {
    let out = Command::new("rustc").args(args).output()?;
    if !out.status.success() {
        return Err("rustc failed".into());
    }
    Ok(String::from_utf8(out.stdout)?.trim().into())
}
fn build(target: &Path, flag: String) -> Result<PathBuf> {
    let mut flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_else(|_| {
        env::var("RUSTFLAGS")
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("\x1f")
    });
    if !flags.is_empty() {
        flags.push('\x1f');
    }
    flags.push_str(&flag);
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release", "--locked", "--bin", "tfwr-sim"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_ENCODED_RUSTFLAGS", flags)
        .status()?;
    if !status.success() {
        return Err("release build failed".into());
    }
    Ok(target
        .join("release")
        .join(format!("tfwr-sim{}", env::consts::EXE_SUFFIX)))
}
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mut runs = vec![];
    let mut seeds = 2;
    let mut jobs = thread::available_parallelism()?.get();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--jobs" => jobs = args.next().ok_or("missing jobs")?.parse()?,
            "--seeds" => seeds = args.next().ok_or("missing seeds")?.parse()?,
            "--help" | "-h" => {
                println!(
                    "cargo run --example pgo_build -- TRAIN... [--seeds 2] [--jobs N]\nTRAIN is SCRIPT.py:LEADERBOARD[:mining] or a leaderboard directory with ENTRY."
                );
                return Ok(());
            }
            _ => runs.push(Run::parse(&arg)?),
        }
    }
    if runs.is_empty() || seeds == 0 || jobs == 0 {
        return Err("supply training workloads and positive --seeds and --jobs".into());
    }
    let version = rustc(&["-vV"])?;
    let host = version
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .ok_or("missing rustc host")?;
    let tool = PathBuf::from(rustc(&["--print", "sysroot"])?)
        .join("lib/rustlib")
        .join(host)
        .join("bin")
        .join(format!("llvm-profdata{}", env::consts::EXE_SUFFIX));
    if !tool.is_file() {
        return Err("run rustup component add llvm-tools".into());
    }
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let profiles = target.join(format!("pgo-profiles-{}", std::process::id()));
    fs::create_dir(&profiles)?;
    let exe = build(&target.join("pgo-generate"), "-Cprofile-generate".into())?;
    let queue = std::sync::Mutex::new(runs.into_iter());
    thread::scope(|scope| -> Result<()> {
        let workers: Vec<_> = (0..jobs.min(queue.lock().unwrap().len()))
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    loop {
                        let run = queue.lock().unwrap().next();
                        let Some(run) = run else { return Ok(()) };
                        eprintln!("training {}", run.board);
                        run.train(&exe, &profiles, seeds)?;
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().expect("training thread panicked")?
        }
        Ok(())
    })?;
    let merged = profiles.join("merged.profdata");
    if !Command::new(tool)
        .args(["merge", "-o"])
        .arg(&merged)
        .arg(&profiles)
        .status()?
        .success()
    {
        return Err("profile merge failed".into());
    }
    let binary = build(
        &target.join("pgo"),
        format!("-Cprofile-use={}", merged.display()),
    )?;
    fs::remove_dir_all(&profiles)?;
    println!("built {}", binary.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_specs_allow_windows_drive_letters_and_mining() {
        let run = Run::parse(r"D:\scripts\test.py:dynamite:mining").unwrap();
        assert_eq!(run.script, Path::new(r"D:\scripts\test.py"));
        assert_eq!(run.board, "dynamite");
        assert!(run.mining);
        assert!(!Run::parse("test.py:hay").unwrap().mining);
        assert!(Run::parse("test.py:hay:typo").is_err());
        assert!(Run::parse("test.py:").is_err());
    }
}
