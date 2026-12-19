use std::process::ExitCode;

fn main() -> ExitCode {
    match command_center_backend::CommandCenter::notifier().and_then(command_center_tray::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
