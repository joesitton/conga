use std::process::ExitCode;

fn main() -> ExitCode {
    conga::cli::main(std::env::args_os())
}
