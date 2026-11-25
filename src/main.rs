use std::{
    env,
    fs::File,
    io::{BufReader, BufWriter, Write},
    process::ExitCode,
};

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [command, assets, binding, request, count, options @ ..] if command == "run-batch" => {
            let result = (|| {
                let count = count.parse().map_err(|_| "invalid batch count")?;
                let workers = match options {
                    [] => 1,
                    [flag, value] if flag == "--jobs" => {
                        value.parse().map_err(|_| "invalid worker count")?
                    }
                    _ => return Err("expected optional --jobs N".into()),
                };
                tfwr_engine::run::batch_with_workers(
                    assets.as_ref(),
                    binding.as_ref(),
                    request.as_ref(),
                    count,
                    workers,
                )
            })();
            match result {
                Ok(report) => write_report(&report, ExitCode::SUCCESS),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        [command, assets, binding, fixture] if command == "benchmark-runtime" => {
            match tfwr_engine::benchmark::execute(
                assets.as_ref(),
                binding.as_ref(),
                fixture.as_ref(),
            ) {
                Ok(result) => write_report(&result, ExitCode::SUCCESS),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        [command, assets, binding, request] if command == "run" => {
            match tfwr_engine::run::execute(assets.as_ref(), binding.as_ref(), request.as_ref()) {
                Ok(result) => {
                    let code = if result["status"] == "finished" {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    };
                    write_report(&result, code)
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        [command, assets, binding, fixture, reference] if command == "verify-runtime" => {
            match tfwr_engine::verify_runtime::verify(
                assets.as_ref(),
                binding.as_ref(),
                fixture.as_ref(),
                reference.as_ref(),
            ) {
                Ok(checks) => {
                    println!("PASS: {checks} scheduler snapshots");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("FAIL: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        [command, path]
            if matches!(
                command.as_str(),
                "verify"
                    | "verify-lexer"
                    | "verify-parser"
                    | "verify-streams"
                    | "verify-values"
                    | "verify-vm"
                    | "verify-math"
                    | "verify-noise"
                    | "verify-case"
                    | "verify-format"
                    | "verify-collation"
            ) =>
        {
            let result = File::open(path)
                .map_err(|e| e.to_string())
                .and_then(|file| match command.as_str() {
                    "verify" => tfwr_engine::verify::verify(BufReader::new(file)),
                    "verify-lexer" => tfwr_engine::verify_lexer::verify(BufReader::new(file)),
                    "verify-parser" => tfwr_engine::verify_parser::verify(BufReader::new(file)),
                    "verify-streams" => tfwr_engine::verify_streams::verify(BufReader::new(file)),
                    "verify-values" => tfwr_engine::value::verify::verify(BufReader::new(file)),
                    "verify-math" => tfwr_engine::verify_math::verify(BufReader::new(file)),
                    "verify-noise" => tfwr_engine::verify_noise::verify(BufReader::new(file)),
                    "verify-case" => tfwr_engine::verify_case::verify(BufReader::new(file)),
                    "verify-format" => tfwr_engine::verify_format::verify(BufReader::new(file)),
                    "verify-collation" => {
                        tfwr_engine::verify_collation::verify(BufReader::new(file))
                    }
                    _ => tfwr_engine::verify_vm::verify(BufReader::new(file)),
                });
            match result {
                Ok(result) => {
                    println!("PASS: {} compatibility assertions", result.assertions);
                    for (category, count) in result.categories {
                        println!("{category}: {count}");
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("FAIL: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!(
                "Usage: tfwr-engine run <assets.json> <binding.json> <compiled-request.json>\n       tfwr-engine run-batch <assets.json> <binding.json> <compiled-request.json> <count> [--jobs N]\n       tfwr-engine verify-runtime <assets.json> <binding.json> <fixture.json> <reference.json>\n       tfwr-engine verify[-SUBSYSTEM] <original-runtime-corpus.tsv>"
            );
            ExitCode::from(2)
        }
    }
}

fn write_report(report: &serde_json::Value, code: ExitCode) -> ExitCode {
    let mut output = BufWriter::new(std::io::stdout().lock());
    if let Err(error) = serde_json::to_writer(&mut output, report)
        .map_err(std::io::Error::other)
        .and_then(|()| output.write_all(b"\n"))
        .and_then(|()| output.flush())
    {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    code
}
