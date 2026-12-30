//! Byte-stream Link seam used by the Host session. LAN TCP is the production implementation.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use openmirror_core::error::ProtocolError;
use openmirror_core::wire::{encode_frame, Frame, FrameDecoder};

pub trait Link {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), ProtocolError>;
    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Frame>, ProtocolError>;
}

/// Host transport preference: LAN, then AOA USB, then the ADB loopback fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Lan,
    UsbAoa,
    UsbAdb,
}

impl LinkKind {
    fn rank(self) -> u8 {
        match self {
            Self::Lan => 0,
            Self::UsbAoa => 1,
            Self::UsbAdb => 2,
        }
    }
}

/// A candidate replaces the active Link only when it is strictly preferred.
/// Equal/lower candidates are rejected so two transports never share one session.
pub fn should_switch_link(active: Option<LinkKind>, candidate: LinkKind) -> bool {
    active.is_none_or(|active| candidate.rank() < active.rank())
}

/// Pick the single best available transport for the manager's current candidates.
pub fn select_preferred_link(available: &[LinkKind]) -> Option<LinkKind> {
    available.iter().copied().min_by_key(|kind| kind.rank())
}

pub struct TcpLink {
    stream: TcpStream,
    decoder: FrameDecoder,
}

impl TcpLink {
    pub fn new(stream: TcpStream) -> Result<Self, ProtocolError> {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        Ok(Self {
            stream,
            decoder: FrameDecoder::new(),
        })
    }
}

impl Link for TcpLink {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), ProtocolError> {
        let bytes = encode_frame(frame)?;
        self.stream.write_all(&bytes)?;
        Ok(())
    }

    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Frame>, ProtocolError> {
        if let Some(frame) = self.decoder.try_decode()? {
            return Ok(Some(frame));
        }
        let wait = timeout.max(Duration::from_millis(1));
        self.stream.set_read_timeout(Some(wait))?;
        let mut buf = [0u8; 16 * 1024];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    return Err(ProtocolError::Io("peer closed the LAN Link".into()));
                }
                Ok(n) => {
                    self.decoder.feed(&buf[..n]);
                    if let Some(frame) = self.decoder.try_decode()? {
                        return Ok(Some(frame));
                    }
                }
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::wire::FrameKind;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn link_policy_prefers_lan_then_aoa_then_adb_without_equal_switch() {
        assert_eq!(
            select_preferred_link(&[LinkKind::UsbAdb, LinkKind::UsbAoa, LinkKind::Lan]),
            Some(LinkKind::Lan)
        );
        assert_eq!(
            select_preferred_link(&[LinkKind::UsbAdb, LinkKind::UsbAoa]),
            Some(LinkKind::UsbAoa)
        );
        assert_eq!(
            select_preferred_link(&[LinkKind::UsbAdb]),
            Some(LinkKind::UsbAdb)
        );
        assert_eq!(select_preferred_link(&[]), None);

        assert!(should_switch_link(None, LinkKind::UsbAdb));
        assert!(should_switch_link(Some(LinkKind::UsbAdb), LinkKind::UsbAoa));
        assert!(should_switch_link(Some(LinkKind::UsbAoa), LinkKind::Lan));
        assert!(!should_switch_link(Some(LinkKind::Lan), LinkKind::UsbAoa));
        assert!(!should_switch_link(
            Some(LinkKind::UsbAoa),
            LinkKind::UsbAdb
        ));
        assert!(!should_switch_link(
            Some(LinkKind::UsbAoa),
            LinkKind::UsbAoa
        ));
    }

    #[test]
    fn tcp_link_round_trips_wire_frames() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = thread::spawn(move || {
            let stream = TcpStream::connect(addr).unwrap();
            let mut link = TcpLink::new(stream).unwrap();
            let frame = Frame {
                kind: FrameKind::Heartbeat,
                payload: vec![1, 2, 3, 4],
            };
            link.send_frame(&frame).unwrap();
            let echo = link
                .recv_frame(Duration::from_millis(500))
                .unwrap()
                .expect("echo frame");
            assert_eq!(echo, frame);
        });
        let (stream, _) = listener.accept().unwrap();
        let mut link = TcpLink::new(stream).unwrap();
        let received = loop {
            if let Some(frame) = link.recv_frame(Duration::from_millis(50)).unwrap() {
                break frame;
            }
        };
        assert_eq!(received.kind, FrameKind::Heartbeat);
        assert_eq!(received.payload, vec![1, 2, 3, 4]);
        link.send_frame(&received).unwrap();
        client.join().unwrap();
    }
}
