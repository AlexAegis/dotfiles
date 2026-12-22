use std::{
    fs::{self, File},
    io::ErrorKind,
    os::unix::{fs::PermissionsExt, net::UnixDatagram},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use approval_queue::{
    float_in_sound::{FloatInSound, SoundRequest},
    sound_player::{LONGEST_PLAY, Played, Reaped, SAME_SOUND_WINDOW, SoundPlayer, arguments_of},
    sound_socket::{SoundSocket, send_sound},
};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(30);

fn click(entry_id: &str) -> SoundRequest {
    SoundRequest {
        sound: FloatInSound::Click,
        entry_id: entry_id.to_owned(),
    }
}

fn player_that_waits_for_a_file(folder: &Path) -> (PathBuf, PathBuf) {
    let script = folder.join("player");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.$$.args\"\nwhile [ ! -e \"$0.done\" ]; do sleep 0.05; done\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let done = folder.join("player.done");
    (script, done)
}

fn written_arguments(folder: &Path, count: usize) -> Vec<String> {
    let deadline = Instant::now() + WAIT;
    loop {
        let written: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|file| file.unwrap().path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "args")
            })
            .map(|path| fs::read_to_string(path).unwrap())
            .filter(|text| text.ends_with('\n'))
            .collect();
        if written.len() >= count {
            return written;
        }
        assert!(Instant::now() < deadline, "player not started in time");
        thread::sleep(Duration::from_millis(20));
    }
}

fn play_script(player: &mut SoundPlayer, request: &SoundRequest, now: Instant) -> Played {
    let deadline = Instant::now() + WAIT;
    loop {
        match player.play(request, now) {
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {
                assert!(Instant::now() < deadline, "script stays busy");
                thread::sleep(Duration::from_millis(20));
            }
            result => return result.unwrap(),
        }
    }
}

fn reap_all(player: &mut SoundPlayer) {
    let deadline = Instant::now() + WAIT;
    while player.reap(Instant::now()) != Reaped::Idle {
        assert!(Instant::now() < deadline, "player did not end in time");
        thread::sleep(Duration::from_millis(20));
    }
}

fn pid_of_started_player(folder: &Path) -> String {
    let written = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "args")
        })
        .unwrap();
    written
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches("player.")
        .to_owned()
}

#[test]
fn should_send_a_sound_through_the_socket() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("sounds.socket");
    let socket = SoundSocket::bind(&path).unwrap();
    send_sound(&path, &click("1-1")).unwrap();
    assert_eq!(socket.receive().unwrap(), Some(click("1-1")));
    drop(socket);
    let socket = SoundSocket::bind(&path).unwrap();
    assert_eq!(socket.receive().unwrap(), None);
}

#[test]
fn should_fail_to_send_while_no_socket_takes_sounds() {
    let folder = TempDir::new().unwrap();
    let error = send_sound(&folder.path().join("sounds.socket"), &click("1-1")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

#[test]
fn should_start_the_player_with_the_event_id_and_not_wait_for_it() {
    let folder = TempDir::new().unwrap();
    let (script, done) = player_that_waits_for_a_file(folder.path());
    let mut player = SoundPlayer::new(&script);
    assert_eq!(
        play_script(&mut player, &click("1-1"), Instant::now()),
        Played::Started
    );
    let expected = arguments_of(FloatInSound::Click).join("\n") + "\n";
    assert_eq!(written_arguments(folder.path(), 1), [expected]);
    assert!(player.is_playing());
    File::create(done).unwrap();
    reap_all(&mut player);
}

#[test]
fn should_drop_a_sound_that_comes_while_another_sound_plays() {
    let folder = TempDir::new().unwrap();
    let (script, done) = player_that_waits_for_a_file(folder.path());
    let mut player = SoundPlayer::new(&script);
    let now = Instant::now();
    assert_eq!(
        play_script(&mut player, &click("1-1"), now),
        Played::Started
    );
    assert_eq!(
        player.play(&click("2-1"), now).unwrap(),
        Played::OtherSoundPlays
    );
    written_arguments(folder.path(), 1);
    File::create(done).unwrap();
    reap_all(&mut player);
    assert_eq!(written_arguments(folder.path(), 1).len(), 1);
    assert_eq!(
        play_script(&mut player, &click("2-1"), now),
        Played::Started
    );
    reap_all(&mut player);
}

#[test]
fn should_stop_a_player_that_runs_longer_than_3_seconds() {
    let folder = TempDir::new().unwrap();
    let (script, _done) = player_that_waits_for_a_file(folder.path());
    let mut player = SoundPlayer::new(&script);
    let started = Instant::now();
    assert_eq!(
        play_script(&mut player, &click("1-1"), started),
        Played::Started
    );
    written_arguments(folder.path(), 1);
    let process = PathBuf::from("/proc").join(pid_of_started_player(folder.path()));
    assert!(process.exists());
    let almost = started + LONGEST_PLAY.saturating_sub(Duration::from_millis(1));
    assert_eq!(player.reap(almost), Reaped::Playing);
    assert_eq!(
        player.play(&click("2-1"), almost).unwrap(),
        Played::OtherSoundPlays
    );
    assert_eq!(player.reap(started + LONGEST_PLAY), Reaped::Stopped);
    assert!(!player.is_playing());
    assert!(!process.exists());
    assert_eq!(player.reap(started + LONGEST_PLAY), Reaped::Idle);
}

#[test]
fn should_play_the_same_sound_of_a_prompt_once_within_2_seconds() {
    let mut player = SoundPlayer::new("true");
    let now = Instant::now();
    assert_eq!(player.play(&click("1-1"), now).unwrap(), Played::Started);
    reap_all(&mut player);
    let within = now + SAME_SOUND_WINDOW.saturating_sub(Duration::from_millis(1));
    assert_eq!(
        player.play(&click("1-1"), within).unwrap(),
        Played::SameSoundAgain
    );
    assert_eq!(player.play(&click("1-2"), within).unwrap(), Played::Started);
    reap_all(&mut player);
    let thud = SoundRequest {
        sound: FloatInSound::Thud,
        entry_id: "1-1".to_owned(),
    };
    assert_eq!(player.play(&thud, within).unwrap(), Played::Started);
    reap_all(&mut player);
    let after = now + SAME_SOUND_WINDOW;
    assert_eq!(player.play(&click("1-1"), after).unwrap(), Played::Started);
    reap_all(&mut player);
}

#[test]
fn should_report_a_missing_player_as_an_error_without_a_sound() {
    let folder = TempDir::new().unwrap();
    let mut player = SoundPlayer::new(folder.path().join("canberra-gtk-play"));
    let error = player.play(&click("1-1"), Instant::now()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert!(!player.is_playing());
}

#[test]
fn should_name_a_freedesktop_theme_sound_for_each_float_in_sound() {
    assert_eq!(arguments_of(FloatInSound::Click)[1], "audio-volume-change");
    assert_eq!(arguments_of(FloatInSound::Thud)[1], "dialog-warning");
}

#[test]
fn should_read_back_the_datagram_of_a_sound_and_refuse_other_datagrams() {
    let runtime = TempDir::new().unwrap();
    let path = runtime.path().join("sound");
    let socket = SoundSocket::bind(&path).unwrap();
    for request in [
        click("1795000000123-4"),
        SoundRequest {
            sound: FloatInSound::Thud,
            entry_id: "1-1".to_owned(),
        },
    ] {
        send_sound(&path, &request).unwrap();
        assert_eq!(socket.receive().unwrap(), Some(request));
    }
    let sender = UnixDatagram::unbound().unwrap();
    for datagram in [
        &b"click"[..],
        b"click ",
        b"bang 1-1",
        b"click 1-1 2",
        b"click ../x",
        b"\xff 1-1",
        format!("click {}", "1".repeat(251)).as_bytes(),
    ] {
        sender.send_to(datagram, &path).unwrap();
        assert_eq!(socket.receive().unwrap(), None, "{datagram:?}");
    }
}
