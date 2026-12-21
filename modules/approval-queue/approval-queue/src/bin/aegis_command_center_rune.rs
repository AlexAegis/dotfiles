use command_center_backend::CommandCenter;
use std::process::ExitCode;

fn main() -> ExitCode {
    match command_center_rune::run(|| CommandCenter::from_environment()?.open_window()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
