use std::process::ExitCode;

fn main() -> ExitCode {
    match command_center_backend::CommandCenter::from_environment()
        .and_then(|center| center.open_window())
        .and_then(|window| command_center_tui::run(window, env!("CARGO_BIN_NAME")))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
