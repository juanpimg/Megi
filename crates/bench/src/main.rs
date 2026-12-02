#![forbid(unsafe_code)]

mod benches;
mod cli;
mod generators;
mod report;
mod runner;

use std::process::ExitCode;
use std::time::Instant;

use cli::{Options, Parsed};

fn main() -> ExitCode {
    // `std::env::args()` panics on non-Unicode arguments; `args_os()` lets us report the
    // same diagnostic as every other CLI error (#1209).
    let raw_args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "argument is not valid UTF-8".to_string())
        })
        .collect::<Result<_, _>>()
    {
        Ok(args) => args,
        Err(error) => {
            eprintln!("bench: {error}");
            return ExitCode::FAILURE;
        }
    };
    let parsed = match Options::parse(raw_args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("bench: {error}");
            eprintln!();
            eprint!("{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
    };
    let options = match parsed {
        Parsed::Help => {
            print!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Parsed::List => {
            let mut suite = runner::Suite::new();
            benches::register(&mut suite, &Options::default());
            report::print_list(&suite.names());
            return ExitCode::SUCCESS;
        }
        Parsed::Run(options) => options,
    };

    let setup_started = Instant::now();
    let mut suite = runner::Suite::new();
    benches::register(&mut suite, &options);
    let setup_ms = setup_started.elapsed().as_secs_f64() * 1000.0;

    let outcome = suite.run(&options, setup_ms);
    let empty = outcome.results.is_empty();
    if options.json {
        report::print_json(&outcome);
    } else {
        report::print_table(&outcome);
    }
    if empty {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
