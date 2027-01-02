//! Background LAN host worker: listener, mDNS advertisement, and UI command/update channels.

use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::trust::{Endpoint, FileTrustStore};
use openmirror_core::wire::ControlEvent;

use crate::adb;
use crate::aoa;
use crate::discovery::{local_ipv4, Advertisement};
use crate::host::{HostSession, HostSnapshot};
use crate::identity::HostIdentity;
use crate::link::{LinkKind, TcpLink};
use crate::video::DecodedFrame;

enum HostCommand {
    ConfirmSas,
    RejectSas,
    RefreshQr,
    SendControl(ControlEvent),
    EndSession,
    ResumeReconnect,
    ForgetCurrent,
    ForgetTrust(PublicKey),
    ReconnectTrusted(PublicKey),
    DismissNotification(u64),
    Shutdown,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

struct WorkerChannels {
    command_rx: Receiver<HostCommand>,
    update_tx: Sender<HostSnapshot>,
    video_tx: Sender<VideoUpdate>,
    wake: Wake,
}

pub enum VideoUpdate {
    Frame {
        frame: Arc<DecodedFrame>,
        generation: u64,
    },
    Cleared,
}

pub struct HostRuntime {
    command_tx: Sender<HostCommand>,
    update_rx: Receiver<HostSnapshot>,
    video_rx: Receiver<VideoUpdate>,
    worker: Option<thread::JoinHandle<()>>,
}

impl HostRuntime {
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let config_dir = config_dir();
        let identity =
            HostIdentity::load_or_generate(&config_dir).map_err(|e| format!("identity: {e}"))?;
        let trust = FileTrustStore::open(config_dir.join("trust.json"))
            .map_err(|e| format!("trust store: {e}"))?;
        let listener = TcpListener::bind(("0.0.0.0", 0)).map_err(|e| format!("listener: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("listener: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("listener address: {e}"))?
            .port();
        let endpoint = Endpoint {
            address: local_ipv4().to_string(),
            port,
        };
        let host_public = identity.keypair.public();

        let (command_tx, command_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let (video_tx, video_rx) = mpsc::channel();
        let wake: Wake = Arc::new(wake);
        let worker = thread::Builder::new()
            .name("openmirror-host-lan".into())
            .spawn(move || {
                run_worker(
                    listener,
                    identity.keypair,
                    trust,
                    endpoint,
                    host_public,
                    WorkerChannels {
                        command_rx,
                        update_tx,
                        video_tx,
                        wake,
                    },
                );
            })
            .map_err(|e| format!("network thread: {e}"))?;

        Ok(Self {
            command_tx,
            update_rx,
            video_rx,
            worker: Some(worker),
        })
    }

    pub fn confirm_sas(&self) {
        let _ = self.command_tx.send(HostCommand::ConfirmSas);
    }

    pub fn reject_sas(&self) {
        let _ = self.command_tx.send(HostCommand::RejectSas);
    }

    pub fn refresh_qr(&self) {
        let _ = self.command_tx.send(HostCommand::RefreshQr);
    }

    pub fn send_control(&self, event: ControlEvent) {
        let _ = self.command_tx.send(HostCommand::SendControl(event));
    }

    pub fn end_session(&self) {
        let _ = self.command_tx.send(HostCommand::EndSession);
    }

    pub fn resume_reconnect(&self) {
        let _ = self.command_tx.send(HostCommand::ResumeReconnect);
    }

    pub fn forget_current_trust(&self) {
        let _ = self.command_tx.send(HostCommand::ForgetCurrent);
    }

    pub fn forget_trust(&self, public_key: PublicKey) {
        let _ = self.command_tx.send(HostCommand::ForgetTrust(public_key));
    }

    pub fn reconnect_trusted(&self, public_key: PublicKey) {
        let _ = self
            .command_tx
            .send(HostCommand::ReconnectTrusted(public_key));
    }

    pub fn dismiss_notification(&self, id: u64) {
        let _ = self.command_tx.send(HostCommand::DismissNotification(id));
    }

    pub fn drain_updates(&self) -> Option<HostSnapshot> {
        let mut latest = None;
        while let Ok(snapshot) = self.update_rx.try_recv() {
            latest = Some(snapshot);
        }
        latest
    }

    pub fn drain_video(&self) -> Option<VideoUpdate> {
        let mut latest = None;
        while let Ok(update) = self.video_rx.try_recv() {
            latest = Some(update);
        }
        latest
    }
}

impl Drop for HostRuntime {
    fn drop(&mut self) {
        let _ = self.command_tx.send(HostCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("openmirror")
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn run_worker(
    listener: TcpListener,
    identity: KeyPair,
    trust: FileTrustStore,
    endpoint: Endpoint,
    host_public: PublicKey,
    channels: WorkerChannels,
) {
    let now = now_unix();
    let mut session = match HostSession::new(identity, Box::new(trust), endpoint.clone(), now) {
        Ok(session) => session,
        Err(err) => {
            eprintln!("OpenMirror: failed to start Host session: {err}");
            return;
        }
    };
    let advertisement = match Advertisement::start(&endpoint, &host_public) {
        Ok(advertisement) => Some(advertisement),
        Err(err) => {
            eprintln!("OpenMirror: mDNS advertisement unavailable: {err}");
            None
        }
    };
    let mut adb = adb::AdbManager::new(endpoint.port);
    run_worker_loop(listener, &mut session, &mut adb, channels);
    drop(advertisement);
}

fn run_worker_loop(
    listener: TcpListener,
    session: &mut HostSession,
    adb: &mut adb::AdbManager,
    channels: WorkerChannels,
) {
    let WorkerChannels {
        command_rx,
        update_tx,
        video_tx,
        wake,
    } = channels;
    let initial = session.snapshot();
    let mut last = Some(initial.clone());
    let mut last_video: Option<VideoKey> = None;
    let mut video_generation = 0u64;
    let mut last_usb_scan = Instant::now()
        .checked_sub(Duration::from_secs(2))
        .unwrap_or_else(Instant::now);
    let mut last_usb_probe = None;
    let mut last_usb_error: Option<String> = None;
    let mut aoa_hold_until: Option<Instant> = None;
    if update_tx.send(initial).is_ok() {
        wake();
    }

    loop {
        let now = now_ms();
        session.set_now_ms(now);
        let mut shutdown = false;
        while let Ok(command) = command_rx.try_recv() {
            match command {
                HostCommand::ConfirmSas => {
                    let _ = session.confirm_sas_ms(now);
                }
                HostCommand::RejectSas => {
                    let _ = session.reject_sas_ms(now);
                }
                HostCommand::RefreshQr => {
                    let _ = session.refresh_qr_ms(now);
                }
                HostCommand::SendControl(event) => {
                    let _ = session.send_control_ms(event, now);
                }
                HostCommand::EndSession => {
                    session.end_session_ms(now);
                    adb.stop();
                }
                HostCommand::ResumeReconnect => {
                    session.resume_reconnect();
                }
                HostCommand::ForgetCurrent => {
                    if session.forget_current_trust().unwrap_or(false) {
                        adb.stop();
                    }
                }
                HostCommand::ForgetTrust(public_key) => {
                    if session.forget_trust(&public_key).unwrap_or(false) {
                        adb.stop();
                    }
                }
                HostCommand::ReconnectTrusted(public_key) => {
                    if session.reconnect_trusted(&public_key) {
                        adb.stop();
                        last_usb_probe = None;
                        last_usb_scan = Instant::now()
                            .checked_sub(Duration::from_secs(2))
                            .unwrap_or_else(Instant::now);
                        aoa_hold_until = None;
                    }
                }
                HostCommand::DismissNotification(id) => {
                    session.dismiss_notification(id);
                }
                HostCommand::Shutdown => shutdown = true,
            }
        }
        if shutdown {
            adb.stop();
            break;
        }

        // Always probe for a preferred LAN Link; HostSession rejects equal/lower Links.
        match listener.accept() {
            Ok((stream, peer_addr)) => match TcpLink::new(stream) {
                Ok(link) => {
                    // adb reverse dials the loopback listener; classify it as the USB fallback.
                    if peer_addr.ip().is_loopback() {
                        session.attach_adb_link(Box::new(link));
                    } else {
                        session.attach_link(Box::new(link));
                    }
                }
                Err(err) => eprintln!("OpenMirror: rejected LAN connection: {err}"),
            },
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            Err(err) => eprintln!("OpenMirror: LAN accept failed: {err}"),
        }

        let mut aoa_switch_attempted = false;
        if !session.has_link()
            && session.reconnect_due_ms(now)
            && !session.reconnect_paused()
            && last_usb_scan.elapsed() >= Duration::from_secs(1)
        {
            last_usb_scan = Instant::now();
            let probe_before = last_usb_probe;
            match aoa::scan_usb(session, &mut last_usb_probe) {
                Ok(()) => last_usb_error = None,
                Err(err) => {
                    if last_usb_error.as_deref() != Some(err.as_str()) {
                        eprintln!("OpenMirror: USB: {err}");
                        last_usb_error = Some(err);
                    }
                }
            }
            if last_usb_probe != probe_before {
                aoa_switch_attempted = true;
                aoa_hold_until = Some(Instant::now() + Duration::from_secs(2));
            }
        }

        if session.has_link() {
            session.poll_ms(now, Duration::from_millis(15));
        } else {
            session.tick_ms(now);
            thread::sleep(Duration::from_millis(15));
        }

        let pairing_payload = session.qr_payload().encode().ok();
        let adb_link_active = session.link_kind() == Some(LinkKind::UsbAdb);
        let now_instant = Instant::now();
        let aoa_hold = aoa_hold_until.is_some_and(|until| now_instant < until);
        let can_attempt_adb = !session.has_link()
            && session.reconnect_due_ms(now)
            && !session.reconnect_paused()
            && !aoa_switch_attempted
            && !aoa_hold;
        if adb_link_active || can_attempt_adb {
            adb.poll(now_instant, adb_link_active, pairing_payload.as_deref());
        } else if session.has_link() && !adb_link_active {
            // Prefer LAN/AOA; detach ADB and clear stale status/retries while another Link is active.
            adb.stop();
            session.set_adb_status(None);
        }
        if adb_link_active
            || (!session.has_link() && session.reconnect_due_ms(now) && !session.reconnect_paused())
        {
            session.set_adb_status(adb.status());
        }

        publish_snapshot(session.snapshot(), &mut last, &update_tx, wake.as_ref());
        publish_video(
            session.video_frame(),
            &mut last_video,
            &mut video_generation,
            &video_tx,
            wake.as_ref(),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct VideoKey {
    sequence: u32,
    timestamp_us: u64,
    width: u32,
    height: u32,
    rotation_quarter_turns: u8,
}

fn publish_snapshot(
    snapshot: HostSnapshot,
    last: &mut Option<HostSnapshot>,
    update_tx: &Sender<HostSnapshot>,
    wake: &(dyn Fn() + Send + Sync),
) {
    if last.as_ref() == Some(&snapshot) {
        return;
    }
    *last = Some(snapshot.clone());
    if update_tx.send(snapshot).is_ok() {
        wake();
    }
}

fn publish_video(
    current: Option<Arc<DecodedFrame>>,
    last: &mut Option<VideoKey>,
    generation: &mut u64,
    video_tx: &Sender<VideoUpdate>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let key = current.as_ref().map(|frame| VideoKey {
        sequence: frame.sequence,
        timestamp_us: frame.timestamp_us,
        width: frame.width,
        height: frame.height,
        rotation_quarter_turns: frame.rotation_quarter_turns,
    });
    if key == *last {
        return;
    }
    *last = key;
    let update = match current {
        Some(frame) => {
            *generation = generation.wrapping_add(1);
            VideoUpdate::Frame {
                frame,
                generation: *generation,
            }
        }
        None => VideoUpdate::Cleared,
    };
    if video_tx.send(update).is_ok() {
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HostStatus;
    use openmirror_core::trust::InMemoryTrustStore;
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct RecordingAdb(Arc<Mutex<Vec<Vec<String>>>>);

    impl adb::AdbRunner for RecordingAdb {
        fn devices(&self) -> Result<String, String> {
            Ok("List of devices attached\nSER123\tdevice model:Pixel\n".into())
        }

        fn run(&self, args: &[String]) -> Result<String, String> {
            self.0.lock().unwrap().push(args.to_vec());
            Ok(String::new())
        }
    }

    fn wake_counter() -> (
        Arc<std::sync::atomic::AtomicUsize>,
        impl Fn() + Send + Sync + 'static,
    ) {
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sink = wakes.clone();
        (wakes, move || {
            sink.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
    }

    #[test]
    fn video_update_wakes_ui_on_frame_arrival_and_clear_but_not_when_idle() {
        let (video_tx, video_rx) = mpsc::channel();
        let (wakes, wake) = wake_counter();
        let mut last_video = None;
        let mut generation = 0u64;
        let frame = Arc::new(DecodedFrame {
            width: 64,
            height: 64,
            rotation_quarter_turns: 0,
            sequence: 1,
            timestamp_us: 16_666,
            rgba: vec![0; 64 * 64 * 4],
        });

        publish_video(
            Some(frame.clone()),
            &mut last_video,
            &mut generation,
            &video_tx,
            &wake,
        );
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
        match video_rx.try_recv().unwrap() {
            VideoUpdate::Frame {
                frame: delivered,
                generation: delivered_generation,
            } => {
                assert_eq!(delivered.sequence, frame.sequence);
                assert_eq!(delivered_generation, 1);
            }
            VideoUpdate::Cleared => panic!("expected frame update"),
        }

        // Same frame while idle: no duplicate delivery and no extra wake.
        publish_video(
            Some(frame.clone()),
            &mut last_video,
            &mut generation,
            &video_tx,
            &wake,
        );
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(video_rx.try_recv().is_err());

        // Clearing video wakes the UI promptly.
        publish_video(None, &mut last_video, &mut generation, &video_tx, &wake);
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(matches!(video_rx.try_recv().unwrap(), VideoUpdate::Cleared));

        publish_video(None, &mut last_video, &mut generation, &video_tx, &wake);
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(video_rx.try_recv().is_err());
    }

    #[test]
    fn snapshot_update_wakes_ui_only_on_state_change() {
        let (update_tx, update_rx) = mpsc::channel();
        let (wakes, wake) = wake_counter();
        let snapshot = HostSnapshot {
            status: HostStatus::Disconnected,
            qr_json: None,
            qr_expires_at: None,
            peer_name: None,
            error: None,
            adb_status: None,
            can_send_control: false,
            link_kind: None,
            retry_in_ms: None,
            trusted_peers: Vec::new(),
            notifications: Vec::new(),
        };
        let mut last = None;

        publish_snapshot(snapshot.clone(), &mut last, &update_tx, &wake);
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(update_rx.try_recv().unwrap(), snapshot);

        publish_snapshot(snapshot.clone(), &mut last, &update_tx, &wake);
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(update_rx.try_recv().is_err());

        let changed = HostSnapshot {
            status: HostStatus::Connecting,
            ..snapshot
        };
        publish_snapshot(changed, &mut last, &update_tx, &wake);
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(update_rx.try_recv().unwrap().status, HostStatus::Connecting);
    }

    #[test]
    fn runtime_drop_waits_for_worker_shutdown() {
        let (command_tx, command_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let (video_tx, video_rx) = mpsc::channel();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stopped = stopped.clone();
        let worker = thread::spawn(move || {
            let _ = command_rx.recv();
            worker_stopped.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let runtime = HostRuntime {
            command_tx,
            update_rx,
            video_rx,
            worker: Some(worker),
        };
        drop(runtime);
        assert!(stopped.load(std::sync::atomic::Ordering::SeqCst));
        drop((update_tx, video_tx));
    }

    #[test]
    fn shutdown_stops_adb_and_removes_reverse_mapping() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut session = HostSession::new(
            KeyPair::generate(),
            Box::new(InMemoryTrustStore::new()),
            Endpoint {
                address: "127.0.0.1".into(),
                port,
            },
            now_unix(),
        )
        .unwrap();
        let fake = RecordingAdb::default();
        let mut adb = adb::AdbManager::with_runner(port, Box::new(fake.clone()));
        adb.poll(Instant::now(), false, None);
        assert_eq!(
            *adb.state(),
            adb::AdbLinkState::WaitingForCompanion {
                serial: "SER123".into()
            }
        );

        let (command_tx, command_rx) = mpsc::channel();
        let (update_tx, _update_rx) = mpsc::channel();
        let (video_tx, _video_rx) = mpsc::channel();
        command_tx.send(HostCommand::Shutdown).unwrap();
        run_worker_loop(
            listener,
            &mut session,
            &mut adb,
            WorkerChannels {
                command_rx,
                update_tx,
                video_tx,
                wake: Arc::new(|| {}),
            },
        );

        assert_eq!(*adb.state(), adb::AdbLinkState::Idle);
        assert!(adb.status().is_none());
        let calls = fake.0.lock().unwrap();
        assert!(calls
            .iter()
            .any(|args| args == &adb::reverse_args("SER123", port)));
        assert_eq!(
            calls.last().unwrap(),
            &adb::remove_reverse_args("SER123", port)
        );
    }
}
