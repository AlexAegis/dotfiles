use std::{
    fs,
    io::{self, ErrorKind},
    os::unix::{fs::FileTypeExt, net::UnixDatagram},
    path::Path,
    time::Duration,
};

use crate::float_in_sound::{FloatInSound, SoundRequest};

const RECEIVE_TIMEOUT: Duration = Duration::from_secs(1);
const LONGEST_DATAGRAM: usize = 256;

fn word(sound: FloatInSound) -> &'static str {
    match sound {
        FloatInSound::Click => "click",
        FloatInSound::Thud => "thud",
    }
}

fn decode(datagram: &[u8]) -> Option<SoundRequest> {
    let (name, entry_id) = str::from_utf8(datagram).ok()?.split_once(' ')?;
    let sound = [FloatInSound::Click, FloatInSound::Thud]
        .into_iter()
        .find(|&sound| word(sound) == name)?;
    let valid = !entry_id.is_empty()
        && entry_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then(|| SoundRequest {
        sound,
        entry_id: entry_id.to_owned(),
    })
}

#[derive(Debug)]
pub struct SoundSocket {
    socket: UnixDatagram,
}

impl SoundSocket {
    pub fn bind(path: &Path) -> io::Result<Self> {
        if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_socket()) {
            fs::remove_file(path)?;
        }
        let socket = UnixDatagram::bind(path)?;
        socket.set_read_timeout(Some(RECEIVE_TIMEOUT))?;
        Ok(Self { socket })
    }

    pub fn receive(&self) -> io::Result<Option<SoundRequest>> {
        let mut datagram = [0; LONGEST_DATAGRAM + 1];
        match self.socket.recv(&mut datagram) {
            Ok(length) if length <= LONGEST_DATAGRAM => Ok(decode(&datagram[..length])),
            Ok(_) => Ok(None),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

pub fn send_sound(path: &Path, request: &SoundRequest) -> io::Result<()> {
    let socket = UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    let datagram = format!("{} {}", word(request.sound), request.entry_id);
    socket.send_to(datagram.as_bytes(), path)?;
    Ok(())
}
