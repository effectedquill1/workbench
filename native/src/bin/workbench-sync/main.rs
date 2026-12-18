use std::process::ExitCode;
use workbench_preview::sync;

const HELP: &str = "Usage: workbench-sync projects | preview | apply | status
Configure the HTTPS address, API key file, selected projects and vault in Workbench → Redmine.
Only apply publishes files. Redmine requests are read only.";

fn run() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "--help".into());
    if args.next().is_some() {
        return Err(HELP);
    }
    if command == "--help" || command == "-h" {
        println!("{HELP}");
        return Ok(());
    }
    let s = sync::load()?;
    if s.url.is_empty() {
        return Err("Open Workbench → Redmine to set up your first import.");
    }
    match command.as_str() {
        "projects" => {
            for (id, name) in sync::projects(&s)? {
                println!("{id}\t{name}");
            }
        }
        "preview" => println!("{}", sync::preview_saved(&s)?.summary()),
        "apply" => {
            let plan = sync::preview_saved(&s)?;
            if plan.blocked() {
                eprintln!("{}", plan.summary());
            }
            println!("{}", sync::apply(plan)?);
        }
        "status" => println!("{}", sync::status(&s)?),
        _ => return Err(HELP),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
