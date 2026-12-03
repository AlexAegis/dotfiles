use std::{
    fs,
    io::{self, ErrorKind},
    os::unix::{fs::FileTypeExt, net::UnixDatagram},
    path::Path,
    time::Duration,
};

use crate::float_in_sound::SoundRequest;

const RECEIVE_TIMEOUT: Duration = Duration::from_secs(1);
const LONGEST_DATAGRAM: usize = 256;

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
        let mut datagram = [0; LONGEST_DATAGRAM];
        match self.socket.recv(&mut datagram) {
            Ok(length) => Ok(SoundRequest::of_datagram(&datagram[..length])),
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
    socket.send_to(&request.to_datagram(), path)?;
    Ok(())
}
