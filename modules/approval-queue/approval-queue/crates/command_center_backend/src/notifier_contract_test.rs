use std::time::Duration;

use crate::{CommandCenter, alerts::Alerts, queue_folder::QueueFolder};
use command_center_api::{
    Command, Outcome,
    float_in_sound::{FloatInSound, SoundRequest},
    tray::{Activation, CadencePreset, Notifier, TrayCommand},
};

const WAIT: Duration = Duration::from_secs(3);

#[test]
fn should_share_activation_settings_and_sounds_without_counting_the_tray_as_a_window() {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let settings = runtime.path().join("settings.json");
    let mut tray = Alerts::new(queue.clone(), settings.clone());
    let sounds = tray.sounds().unwrap();
    let update = Notifier::refresh(
        &mut tray,
        &[
            TrayCommand::ToggleHighAlert,
            TrayCommand::SetCadence(CadencePreset::Often),
            TrayCommand::OpenList,
        ],
        true,
    );
    assert_eq!(update.activation, Some(Activation::Launch));
    assert_eq!(update.errors, Vec::<String>::new());
    let saved = Alerts::new(queue.clone(), settings).settings();
    assert!(saved.high_alert);
    assert_eq!(saved.cadence, CadencePreset::Often);
    let window = CommandCenter::new(queue).open_window().unwrap();
    window.receive(WAIT).unwrap();
    let open = |tray: &mut dyn Notifier| tray.refresh(&[TrayCommand::OpenList], false).activation;
    assert_eq!(open(&mut tray), Some(Activation::Focus));
    let request = SoundRequest {
        sound: FloatInSound::Thud,
        entry_id: "1-42".into(),
    };
    let sequence = window.submit(Command::Sound(request.clone())).unwrap();
    let results = window.close(WAIT);
    assert_eq!(results[0].sequence, sequence);
    assert_eq!(results[0].outcome, Outcome::Recorded);
    assert_eq!(sounds.receive().unwrap(), Some(request));
    assert_eq!(open(&mut tray), Some(Activation::Launch));
}

#[test]
fn should_report_an_out_of_range_mute_and_keep_the_tray_available() {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let mut tray = Alerts::new(queue, runtime.path().join("settings.json"));
    let update = Notifier::refresh(
        &mut tray,
        &[TrayCommand::Mute(Duration::MAX), TrayCommand::OpenList],
        true,
    );
    assert_eq!(update.errors, ["Mute too long"]);
    assert_eq!(update.activation, Some(Activation::Launch));
    assert_eq!(update.view.unwrap().muted_minutes, None);
}
