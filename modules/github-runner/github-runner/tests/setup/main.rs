#[path = "../common/mock_http.rs"]
#[expect(
    dead_code,
    reason = "the setup tests use only the mock server of the shared module"
)]
mod mock_http;

mod cli_test;
mod defaults_file_test;
mod discovery_test;
mod fakes;
mod flow_modes_test;
mod flow_test;
mod fs_store_test;
mod interrupt_test;
mod prompt_test;
mod reconfigure_test;
mod state_test;
