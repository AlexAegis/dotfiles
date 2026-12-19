use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::unix::{fs::MetadataExt, net::UnixStream},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use command_center_api::EntryKind;
use serde_json::json;

use crate::{
    clock_reading::ClockReading,
    entry::Entry,
    judge_lines::{HookLine, ServiceLine, TitleCall},
    judge_review::{JudgeReview, LinkedAnswer},
    judge_state::{JudgeState, Judgment},
    log_text::{self, log_failure},
    notification::{NotificationOutcome, NotificationReport},
    outcome::Outcome,
    process_tree::{is_at_or_above, process_folder},
    question::kind_of,
    queue_folder::QueueFolder,
    request::{MAX_REQUEST_BYTES, Request, TitleUpdate},
    session_state::{SessionReport, SessionState},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest later line of a hook, the newline included: above a title of the
/// longest size in JSON with each character as an escape, and its key.
const MAX_UPDATE_BYTES: usize = 2048;

/// What one connection of a hook was.
#[derive(Debug, Clone, PartialEq)]
pub enum Served {
    /// A prompt, with how its wait ended.
    Prompt(Box<Entry>, Outcome),
    /// A report on the state of a session, with its ID and the state that
    /// the queue now has for it. `None` for a session that ended.
    Session(String, Option<SessionState>),
    /// A notification report, with its sender-chosen ID and outcome.
    Notification(String, NotificationOutcome),
}

enum LineKind {
    Prompt,
    Session,
    Notification,
}

/// The process that opened a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sender {
    /// The user ID of the process, as the service sees it.
    pub uid: u32,
    pub pid: u32,
}

#[derive(Debug)]
pub struct Service<'a> {
    pub queue: &'a QueueFolder,
    /// The name of the user that owns the queue.
    pub own_user: &'a str,
    /// The user ID of that user.
    pub own_uid: u32,
    /// How often the service looks for the answer and for the end of the
    /// connection.
    pub poll_interval: Duration,
    /// The service ends without a reply after this time.
    pub longest_wait: Duration,
    pub no_list_grace: Duration,
}

impl Service<'_> {
    pub fn serve(&self, stream: &mut UnixStream, sender: Sender) -> Result<Served> {
        let origin = Instant::now();
        self.serve_at(stream, sender, &|| ClockReading::since(origin))
    }

    pub fn serve_at(
        &self,
        stream: &mut UnixStream,
        sender: Sender,
        clock: &dyn Fn() -> ClockReading,
    ) -> Result<Served> {
        let sender_is_own_user = sender.uid == self.own_uid;
        let read = read_line(stream);
        let (line, mut later_bytes) = replied(stream, read)?;
        match replied(stream, line_kind(&line))? {
            LineKind::Session => {
                let reported = self.take_report(&line, sender, stream, &later_bytes);
                return replied(stream, reported);
            }
            LineKind::Notification => {
                let reported = self.take_notification(&line, sender, clock().wall_millis);
                return replied(stream, reported);
            }
            LineKind::Prompt => {}
        }
        let added = clock();
        let accepted = self
            .accept(&line, sender_is_own_user, added.wall_millis)
            .and_then(|entry| Ok((self.queue.add(&entry)?, Box::new(entry))));
        let (mut waiting, entry) = replied(stream, accepted)?;
        log_failure(self.queue.remove_leftovers());
        let mut review = JudgeReview::of(self.queue, waiting.id(), &entry, added.steady_millis);
        let deadline = Instant::now() + self.longest_wait;
        let mut list_seen = Instant::now();
        stream.set_read_timeout(Some(self.poll_interval))?;
        loop {
            if !later_bytes.is_empty() {
                self.take_later_lines(
                    stream,
                    &mut review,
                    waiting.id(),
                    &mut later_bytes,
                    clock,
                    deadline,
                )?;
                if review.approved() {
                    if review.is_judgment_stored_after_retry() {
                        waiting.keep_judgment();
                    }
                    send(stream, [ServiceLine::Approved]);
                    return Ok(Served::Prompt(entry, Outcome::ApprovedByJudge));
                }
            }
            if let Some(answer) = replied(stream, self.queue.answer_for(waiting.id()))? {
                replied(stream, answer.check_for(&entry))?;
                reply(stream, &serde_json::to_value(&answer)?);
                return Ok(Served::Prompt(entry, Outcome::Answered(answer)));
            }
            let reading = clock();
            send(stream, review.tick(reading));
            match review.decline_until(reading, &|| (Instant::now() < deadline).then(clock)) {
                Ok(Some(LinkedAnswer::OfJudge(answer))) => {
                    if review.is_judgment_stored_after_retry() {
                        waiting.keep_judgment();
                    }
                    send(stream, [ServiceLine::AutoAnswer]);
                    reply(stream, &serde_json::to_value(&answer)?);
                    return Ok(Served::Prompt(entry, Outcome::DeclinedByJudge(answer)));
                }
                Ok(Some(LinkedAnswer::OfOwner(answer))) => {
                    reply(stream, &serde_json::to_value(&answer)?);
                    return Ok(Served::Prompt(entry, Outcome::Answered(answer)));
                }
                Ok(None) => {}
                Err(error) => eprintln!("{}", log_text::failed(&error)),
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(Served::Prompt(entry, Outcome::Expired));
            }
            if entry.list_only {
                if self.queue.has_open_list()? || review.holds_back_no_list_grace() {
                    list_seen = now;
                } else if now.duration_since(list_seen) >= self.no_list_grace {
                    reply(stream, &json!({ "error": "No list is open" }));
                    return Ok(Served::Prompt(entry, Outcome::NoList));
                }
            }
            let mut chunk = [0; 512];
            match stream.read(&mut chunk) {
                Ok(0) => return Ok(Served::Prompt(entry, Outcome::ClientLeft)),
                Ok(count) => {
                    later_bytes.extend_from_slice(&chunk[..count]);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Err(error) if error.kind() == ErrorKind::ConnectionReset => {
                    return Ok(Served::Prompt(entry, Outcome::ClientLeft));
                }
                Err(error) => return Err(error).context("Connection failed"),
            }
        }
    }

    fn take_later_lines(
        &self,
        stream: &mut UnixStream,
        review: &mut JudgeReview,
        id: &str,
        later_bytes: &mut Vec<u8>,
        clock: &dyn Fn() -> ClockReading,
        deadline: Instant,
    ) -> Result<()> {
        while let Some(end) = later_bytes.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = later_bytes.drain(..=end).collect();
            ensure!(line.len() <= MAX_UPDATE_BYTES, line_too_long());
            let Ok(text) = std::str::from_utf8(&line[..end]) else {
                send(stream, review.take_line(None, clock()));
                continue;
            };
            match HookLine::of(text) {
                HookLine::Judge(parsed) => {
                    let reading = clock();
                    if Instant::now() >= deadline {
                        return Ok(());
                    }
                    send(
                        stream,
                        review.take_line_until(parsed, reading, &|| {
                            let now = clock();
                            (Instant::now() < deadline).then_some(now)
                        }),
                    );
                    if review.approved() {
                        return Ok(());
                    }
                }
                HookLine::TitleCall(call) => {
                    log_failure(
                        self.queue
                            .set_title_pending(id, call == TitleCall::Pending {}),
                    );
                }
                HookLine::Other => self.take_title(id, text),
            }
        }
        ensure!(later_bytes.len() < MAX_UPDATE_BYTES, line_too_long());
        Ok(())
    }

    fn take_title(&self, id: &str, text: &str) {
        let Ok(update) = TitleUpdate::parse(text) else {
            return;
        };
        log_failure(self.queue.set_title(id, &update.title));
        log_failure(self.queue.set_title_pending(id, false));
    }

    /// Applies the report line of a session. The process that the report
    /// names must be the sender or a process above it, so the state leaves
    /// with a process of the sender. The user IDs of the processes do not
    /// tell that: the service sees one ID for every user but its own. So
    /// it only refuses a process of its own user from another sender. The
    /// sender must still run: the hook waits until the service closes.
    fn take_report(
        &self,
        line: &str,
        sender: Sender,
        stream: &mut UnixStream,
        later_bytes: &[u8],
    ) -> Result<Served> {
        let sender_is_own_user = sender.uid == self.own_uid;
        let report = SessionReport::parse(line)?;
        self.check_user(&report.user, sender_is_own_user)?;
        let state = self
            .queue
            .report_from_sender(&report, sender_is_own_user, || {
                self.check_sender_pid(report.pid, sender, sender_is_own_user)?;
                if report.activity_id.is_some() {
                    ensure!(later_bytes.is_empty(), "Extra bytes after session report");
                    stream.set_nonblocking(true)?;
                    let read = stream.read(&mut [0]);
                    stream.set_nonblocking(false)?;
                    ensure!(
                        read.is_err_and(|error| error.kind() == ErrorKind::WouldBlock),
                        "Expected a waiting session sender"
                    );
                }
                now()
            })?;
        if let Some(id) = report.activity_id {
            reply(stream, &json!({"activity_id": id}));
        }
        Ok(Served::Session(report.session, state))
    }

    fn take_notification(&self, line: &str, sender: Sender, now_millis: u64) -> Result<Served> {
        let sender_is_own_user = sender.uid == self.own_uid;
        let report = NotificationReport::parse(line)?;
        self.check_user(&report.user, sender_is_own_user)?;
        if let Some(pid) = report.pid() {
            self.check_sender_pid(pid, sender, sender_is_own_user)?;
        }
        let outcome = self
            .queue
            .report_notification(&report, now_millis, sender_is_own_user)?;
        Ok(Served::Notification(report.id, outcome))
    }

    fn check_sender_pid(&self, pid: u32, sender: Sender, sender_is_own_user: bool) -> Result<()> {
        ensure!(
            is_at_or_above(pid, sender.pid)
                && (sender_is_own_user
                    || fs::metadata(process_folder(pid))
                        .is_ok_and(|process| process.uid() != self.own_uid)),
            "Report field pid names neither its sender nor a process above it"
        );
        Ok(())
    }

    fn accept(&self, line: &str, sender_is_own_user: bool, now_millis: u64) -> Result<Entry> {
        let request = Request::parse(line)?;
        self.check_user(&request.user, sender_is_own_user)?;
        let mut entry = Entry::of(request, now()?, sender_is_own_user);
        if kind_of(&entry.tool) == EntryKind::Permission {
            entry.judge = Some(Judgment {
                state: JudgeState::Waiting,
                at: now_millis,
            });
        }
        Ok(entry)
    }

    fn check_user(&self, user: &str, sender_is_own_user: bool) -> Result<()> {
        ensure!(
            (user == self.own_user) == sender_is_own_user && (sender_is_own_user || user != "root"),
            "Line names a user other than its sender"
        );
        Ok(())
    }
}

fn line_kind(line: &str) -> Result<LineKind> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
        return Ok(LineKind::Prompt);
    };
    let Some(kind) = value.as_object().and_then(|map| map.get("kind")) else {
        return Ok(LineKind::Prompt);
    };
    match kind.as_str() {
        Some("session") => Ok(LineKind::Session),
        Some("notification") => Ok(LineKind::Notification),
        _ => bail!("Report has another form"),
    }
}

/// Replies the outer reason of a failure to the hook, and gives the result
/// back.
fn replied<T>(stream: &mut UnixStream, result: Result<T>) -> Result<T> {
    if let Err(error) = &result {
        reply(stream, &json!({ "error": error.to_string() }));
    }
    result
}

/// Seconds since the Unix epoch.
fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("Clock is before 1970")?
        .as_secs())
}

fn line_too_long() -> String {
    format!("Hook sent a line longer than {MAX_UPDATE_BYTES} bytes after its request")
}

/// The hook can close first, so a failed write only loses the reply.
fn reply(stream: &mut UnixStream, value: &serde_json::Value) {
    let _ = stream.write_all(format!("{value}\n").as_bytes());
}

fn send(stream: &mut UnixStream, lines: impl IntoIterator<Item = ServiceLine>) {
    for line in lines {
        reply(stream, &line.json());
    }
}

/// Reads the first line, without its newline, and the bytes after it that
/// came in the same read: a hook can send a later line at once.
fn read_line(stream: &mut UnixStream) -> Result<(String, Vec<u8>)> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "Request not complete in time");
        stream.set_read_timeout(Some(left))?;
        let count = match stream.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                bail!("Request not complete in time")
            }
            Err(error) => return Err(error).context("Request unreadable"),
        };
        if count == 0 {
            ensure!(!bytes.is_empty(), "Request empty");
            bail!("Request ends without a newline");
        }
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
            ensure!(
                end < MAX_REQUEST_BYTES,
                "Request longer than {MAX_REQUEST_BYTES} bytes"
            );
            let later_bytes = bytes.split_off(end + 1);
            bytes.truncate(end);
            let line = String::from_utf8(bytes).context("Request not UTF-8")?;
            return Ok((line, later_bytes));
        }
        ensure!(
            bytes.len() < MAX_REQUEST_BYTES,
            "Request longer than {MAX_REQUEST_BYTES} bytes"
        );
    }
}
