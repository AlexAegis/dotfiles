use command_center_backend::{failed, serve};
use std::process::ExitCode;

fn main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", failed(&error));
            ExitCode::FAILURE
        }
    }
}
