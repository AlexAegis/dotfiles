use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// Writes the file with mode 0755 from a child process and panics on a failure. A write
/// descriptor held by the test process can leak into a fork of a concurrent test and make the
/// later exec of the script fail with ETXTBSY.
pub fn write_executable_out_of_process(path: &Path, text: &str) {
    let mut writer = Command::new("sh")
        .args(["-c", "cat >\"$1\" && chmod 0755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}
