//! USB Link over ADB fallback: detect an online ADB device, set up `adb reverse`,
//! and launch the Companion so it dials the Host's existing TCP listener on loopback.

use std::process::Command;
use std::time::{Duration, Instant};

use crate::backoff::{time_jitter_percent, Backoff, JITTER_MAX_PERCENT};

pub const ADB_ACTIVITY: &str = "com.openmirror.app/.MainActivity";
pub const EXTRA_PORT: &str = "openmirror.adb.port";
pub const EXTRA_PAIRING_PAYLOAD: &str = "openmirror.pairing_payload";
pub const SCAN_INTERVAL: Duration = Duration::from_secs(1);
pub const LAUNCH_RETRY_INITIAL: Duration = Duration::from_secs(2);
pub const LAUNCH_RETRY_MAX: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdbDeviceStatus {
    Online,
    Unauthorized,
    Offline,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub status: AdbDeviceStatus,
    pub model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdbTarget {
    Online(AdbDevice),
    Unauthorized(AdbDevice),
    Offline(AdbDevice),
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdbLinkState {
    Idle,
    NoAdb { message: String },
    NoDevice,
    Disconnected,
    Unauthorized { serial: String },
    Offline { serial: String },
    ReverseFailed { serial: String, error: String },
    LaunchFailed { serial: String, error: String },
    WaitingForCompanion { serial: String },
    Connected { serial: String },
}

pub trait AdbRunner: Send {
    fn devices(&self) -> Result<String, String>;
    fn run(&self, args: &[String]) -> Result<String, String>;
}

pub struct SystemAdb;

impl AdbRunner for SystemAdb {
    fn devices(&self) -> Result<String, String> {
        run_adb(&["devices".to_string(), "-l".to_string()])
    }

    fn run(&self, args: &[String]) -> Result<String, String> {
        run_adb(args)
    }
}

fn run_adb(args: &[String]) -> Result<String, String> {
    let output = Command::new("adb").args(args).output().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            "adb not found on PATH. Install Android platform-tools or add adb to PATH.".into()
        } else {
            format!("could not run adb: {err}")
        }
    })?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !stderr.is_empty() {
        Err(stderr)
    } else if !stdout.is_empty() {
        Err(stdout)
    } else {
        Err(format!("adb exited with {}", output.status))
    }
}

pub fn parse_adb_devices(output: &str) -> Vec<AdbDevice> {
    let mut in_list = false;
    let mut devices = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line == "List of devices attached" {
            in_list = true;
            continue;
        }
        if !in_list || line.is_empty() || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(serial), Some(state)) = (parts.next(), parts.next()) else {
            continue;
        };
        let status = match state {
            "device" => AdbDeviceStatus::Online,
            "unauthorized" => AdbDeviceStatus::Unauthorized,
            "offline" => AdbDeviceStatus::Offline,
            other => AdbDeviceStatus::Other(other.to_string()),
        };
        let model = parts
            .find_map(|field| field.strip_prefix("model:"))
            .filter(|model| !model.is_empty())
            .map(str::to_string);
        devices.push(AdbDevice {
            serial: serial.to_string(),
            status,
            model,
        });
    }
    devices
}

pub fn select_adb_target(devices: &[AdbDevice], preferred_serial: Option<&str>) -> AdbTarget {
    let find = |status: &AdbDeviceStatus| {
        preferred_serial
            .and_then(|serial| {
                devices
                    .iter()
                    .find(|device| device.serial == serial && &device.status == status)
            })
            .or_else(|| devices.iter().find(|device| &device.status == status))
            .cloned()
    };
    if let Some(device) = find(&AdbDeviceStatus::Online) {
        return AdbTarget::Online(device);
    }
    if let Some(device) = find(&AdbDeviceStatus::Unauthorized) {
        return AdbTarget::Unauthorized(device);
    }
    if let Some(device) = find(&AdbDeviceStatus::Offline) {
        return AdbTarget::Offline(device);
    }
    AdbTarget::None
}

pub fn reverse_args(serial: &str, port: u16) -> Vec<String> {
    vec![
        "-s".into(),
        serial.into(),
        "reverse".into(),
        format!("tcp:{port}"),
        format!("tcp:{port}"),
    ]
}

pub fn remove_reverse_args(serial: &str, port: u16) -> Vec<String> {
    vec![
        "-s".into(),
        serial.into(),
        "reverse".into(),
        "--remove".into(),
        format!("tcp:{port}"),
    ]
}

fn remote_shell_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

pub fn launch_args(serial: &str, port: u16, pairing_payload: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "-s".into(),
        serial.into(),
        "shell".into(),
        "am".into(),
        "start".into(),
        "-n".into(),
        ADB_ACTIVITY.into(),
        "--es".into(),
        EXTRA_PORT.into(),
        port.to_string(),
    ];
    if let Some(payload) = pairing_payload {
        args.push("--es".into());
        args.push(EXTRA_PAIRING_PAYLOAD.into());
        args.push(remote_shell_quote(payload));
    }
    args
}

pub struct AdbManager {
    port: u16,
    runner: Box<dyn AdbRunner>,
    state: AdbLinkState,
    preferred_serial: Option<String>,
    reverse_serial: Option<String>,
    last_scan: Option<Instant>,
    next_retry: Option<Instant>,
    backoff: Backoff,
    jitter_percent: Box<dyn FnMut() -> u32 + Send>,
    seen_device: bool,
    link_active: bool,
}

impl AdbManager {
    pub fn new(port: u16) -> Self {
        Self::with_runner_and_jitter(port, Box::new(SystemAdb), None)
    }

    pub fn with_runner(port: u16, runner: Box<dyn AdbRunner>) -> Self {
        Self::with_runner_and_jitter(port, runner, Some(0))
    }

    /// `Some(percent)` fixes jitter for tests; `None` uses a time-based source in production.
    pub fn with_runner_and_jitter(
        port: u16,
        runner: Box<dyn AdbRunner>,
        jitter_percent: Option<u32>,
    ) -> Self {
        let fixed = jitter_percent.map(|pct| pct.min(JITTER_MAX_PERCENT));
        Self {
            port,
            runner,
            state: AdbLinkState::Idle,
            preferred_serial: None,
            reverse_serial: None,
            last_scan: None,
            next_retry: None,
            backoff: Backoff::new(LAUNCH_RETRY_INITIAL, LAUNCH_RETRY_MAX),
            jitter_percent: Box::new(move || fixed.unwrap_or_else(time_jitter_percent)),
            seen_device: false,
            link_active: false,
        }
    }

    pub fn reset_backoff(&mut self) {
        self.next_retry = None;
        self.backoff.reset();
    }

    pub fn stop(&mut self) {
        let state_serial = match &self.state {
            AdbLinkState::Unauthorized { serial }
            | AdbLinkState::Offline { serial }
            | AdbLinkState::ReverseFailed { serial, .. }
            | AdbLinkState::LaunchFailed { serial, .. }
            | AdbLinkState::WaitingForCompanion { serial }
            | AdbLinkState::Connected { serial } => Some(serial.clone()),
            AdbLinkState::Idle
            | AdbLinkState::NoAdb { .. }
            | AdbLinkState::NoDevice
            | AdbLinkState::Disconnected => None,
        };
        let mut serials = Vec::new();
        for serial in [
            self.reverse_serial.take(),
            self.preferred_serial.take(),
            state_serial,
        ]
        .into_iter()
        .flatten()
        {
            if !serials.contains(&serial) {
                serials.push(serial);
            }
        }
        for serial in serials {
            let _ = self.runner.run(&remove_reverse_args(&serial, self.port));
        }
        self.reset_backoff();
        self.last_scan = None;
        self.link_active = false;
        self.seen_device = false;
        self.state = AdbLinkState::Idle;
    }

    pub fn state(&self) -> &AdbLinkState {
        &self.state
    }

    pub fn status(&self) -> Option<String> {
        match &self.state {
            AdbLinkState::Idle | AdbLinkState::Connected { .. } => None,
            AdbLinkState::NoAdb { message } => {
                Some(format!("USB Link (ADB) unavailable: {message}"))
            }
            AdbLinkState::NoDevice => Some(
                "USB Link (ADB): no device connected. Enable USB debugging and connect the phone."
                    .into(),
            ),
            AdbLinkState::Disconnected => Some(
                "USB Link (ADB) disconnected. Reconnect the USB cable or check USB debugging."
                    .into(),
            ),
            AdbLinkState::Unauthorized { serial } => Some(format!(
                "ADB device {serial} unauthorized. Allow USB debugging on the phone."
            )),
            AdbLinkState::Offline { serial } => Some(format!(
                "ADB device {serial} offline. Reconnect the USB cable or restart adb."
            )),
            AdbLinkState::ReverseFailed { error, .. } => {
                Some(format!("ADB Link setup failed: {error}"))
            }
            AdbLinkState::LaunchFailed { error, .. } => {
                Some(format!("Could not open Companion over ADB: {error}"))
            }
            AdbLinkState::WaitingForCompanion { serial } => Some(format!(
                "USB Link (ADB): waiting for Companion on {serial}…"
            )),
        }
    }

    pub fn poll(&mut self, now: Instant, session_has_link: bool, pairing_payload: Option<&str>) {
        if session_has_link {
            if !self.link_active {
                self.link_active = true;
                self.reset_backoff();
                if let Some(serial) = self.preferred_serial.clone() {
                    if matches!(
                        self.state,
                        AdbLinkState::WaitingForCompanion { .. } | AdbLinkState::Connected { .. }
                    ) {
                        self.state = AdbLinkState::Connected { serial };
                    }
                }
            }
            return;
        }
        if self.link_active {
            self.link_active = false;
            if matches!(self.state, AdbLinkState::Connected { .. }) {
                self.state = AdbLinkState::Disconnected;
                self.last_scan = None;
                self.reset_backoff();
            }
        }
        if self
            .last_scan
            .is_some_and(|last| now.saturating_duration_since(last) < SCAN_INTERVAL)
        {
            return;
        }
        self.last_scan = Some(now);
        let output = match self.runner.devices() {
            Ok(output) => output,
            Err(message) => {
                self.state = AdbLinkState::NoAdb { message };
                self.reset_backoff();
                return;
            }
        };
        let devices = parse_adb_devices(&output);
        match select_adb_target(&devices, self.preferred_serial.as_deref()) {
            AdbTarget::None => {
                self.state = if self.seen_device {
                    AdbLinkState::Disconnected
                } else {
                    AdbLinkState::NoDevice
                };
                self.reset_backoff();
            }
            AdbTarget::Unauthorized(device) => {
                self.state = AdbLinkState::Unauthorized {
                    serial: device.serial,
                };
                self.reset_backoff();
            }
            AdbTarget::Offline(device) => {
                self.state = AdbLinkState::Offline {
                    serial: device.serial,
                };
                self.reset_backoff();
            }
            AdbTarget::Online(device) => {
                self.seen_device = true;
                let serial = device.serial;
                if self.preferred_serial.as_deref() != Some(serial.as_str()) {
                    self.preferred_serial = Some(serial.clone());
                    self.reset_backoff();
                }
                if self.next_retry.is_some_and(|retry_at| now < retry_at) {
                    return;
                }
                if self.reverse_serial.as_deref() != Some(serial.as_str()) {
                    if let Some(previous) = self.reverse_serial.replace(serial.clone()) {
                        let _ = self.runner.run(&remove_reverse_args(&previous, self.port));
                    }
                }
                // Re-create reverse on every attempt so a restarted adb server cannot leave a dropped tunnel.
                let _ = self.runner.run(&remove_reverse_args(&serial, self.port));
                if let Err(error) = self.runner.run(&reverse_args(&serial, self.port)) {
                    self.state = AdbLinkState::ReverseFailed { serial, error };
                    let jitter = (self.jitter_percent)();
                    self.next_retry = Some(now + self.backoff.next_delay_with_jitter(jitter));
                    return;
                }
                match self
                    .runner
                    .run(&launch_args(&serial, self.port, pairing_payload))
                {
                    Ok(_) => {
                        self.state = AdbLinkState::WaitingForCompanion { serial };
                    }
                    Err(error) => {
                        self.state = AdbLinkState::LaunchFailed { serial, error };
                    }
                }
                let jitter = (self.jitter_percent)();
                self.next_retry = Some(now + self.backoff.next_delay_with_jitter(jitter));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    const ONLINE_OUTPUT: &str = "* daemon not running; starting now at tcp:5037\n\
* daemon started successfully\n\
List of devices attached\n\
R58M123ABC            device product:beyond1qlteue model:SM_G973U1 device:beyond1qlte transport_id:1\n\
emulator-5554          offline\n\
0123456789ABCDEF       unauthorized usb:1-2 transport_id:2\n";

    #[derive(Default)]
    struct FakeState {
        devices: VecDeque<Result<String, String>>,
        reverse_error: Option<String>,
        launch_error: Option<String>,
        calls: Vec<Vec<String>>,
    }

    #[derive(Clone)]
    struct FakeAdb(Arc<Mutex<FakeState>>);

    impl FakeAdb {
        fn new() -> Self {
            Self(Arc::new(Mutex::new(FakeState::default())))
        }

        fn script_devices(&self, result: Result<String, String>) {
            self.0.lock().unwrap().devices.push_back(result);
        }

        fn fail_reverse(&self, message: &str) {
            self.0.lock().unwrap().reverse_error = Some(message.into());
        }

        fn fail_launch(&self, message: &str) {
            self.0.lock().unwrap().launch_error = Some(message.into());
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.0.lock().unwrap().calls.clone()
        }

        fn reverse_calls(&self) -> Vec<Vec<String>> {
            self.calls()
                .into_iter()
                .filter(|args| args.iter().any(|arg| arg == "reverse"))
                .collect()
        }

        fn launch_calls(&self) -> Vec<Vec<String>> {
            self.calls()
                .into_iter()
                .filter(|args| args.iter().any(|arg| arg == "am"))
                .collect()
        }
    }

    impl AdbRunner for FakeAdb {
        fn devices(&self) -> Result<String, String> {
            let mut state = self.0.lock().unwrap();
            if state.devices.len() > 1 {
                state.devices.pop_front().unwrap()
            } else {
                state
                    .devices
                    .front()
                    .cloned()
                    .unwrap_or_else(|| Ok("List of devices attached\n".into()))
            }
        }

        fn run(&self, args: &[String]) -> Result<String, String> {
            let mut state = self.0.lock().unwrap();
            state.calls.push(args.to_vec());
            let is_remove = args.iter().any(|arg| arg == "--remove");
            if !is_remove && args.iter().any(|arg| arg == "reverse") {
                if let Some(error) = &state.reverse_error {
                    return Err(error.clone());
                }
            }
            if args.iter().any(|arg| arg == "am") {
                if let Some(error) = &state.launch_error {
                    return Err(error.clone());
                }
            }
            Ok(String::new())
        }
    }

    fn manager(fake: &FakeAdb) -> AdbManager {
        AdbManager::with_runner(47654, Box::new(fake.clone()))
    }

    #[test]
    fn parses_adb_devices_header_daemon_lines_and_fields() {
        let devices = parse_adb_devices(ONLINE_OUTPUT);
        assert_eq!(devices.len(), 3);
        assert_eq!(
            devices[0],
            AdbDevice {
                serial: "R58M123ABC".into(),
                status: AdbDeviceStatus::Online,
                model: Some("SM_G973U1".into()),
            }
        );
        assert_eq!(
            devices[1],
            AdbDevice {
                serial: "emulator-5554".into(),
                status: AdbDeviceStatus::Offline,
                model: None,
            }
        );
        assert_eq!(
            devices[2],
            AdbDevice {
                serial: "0123456789ABCDEF".into(),
                status: AdbDeviceStatus::Unauthorized,
                model: None,
            }
        );
        assert!(parse_adb_devices("List of devices attached\n").is_empty());
        assert!(parse_adb_devices("garbage without header\n").is_empty());
    }

    #[test]
    fn selects_preferred_or_first_online_device_and_reports_diagnostics() {
        let online_a = AdbDevice {
            serial: "A".into(),
            status: AdbDeviceStatus::Online,
            model: None,
        };
        let online_b = AdbDevice {
            serial: "B".into(),
            status: AdbDeviceStatus::Online,
            model: None,
        };
        let unauthorized = AdbDevice {
            serial: "U".into(),
            status: AdbDeviceStatus::Unauthorized,
            model: None,
        };
        let offline = AdbDevice {
            serial: "O".into(),
            status: AdbDeviceStatus::Offline,
            model: None,
        };

        let devices = vec![
            offline.clone(),
            online_a.clone(),
            unauthorized.clone(),
            online_b,
        ];
        assert_eq!(
            select_adb_target(&devices, Some("B")),
            AdbTarget::Online(AdbDevice {
                serial: "B".into(),
                status: AdbDeviceStatus::Online,
                model: None,
            })
        );
        assert_eq!(
            select_adb_target(&devices, Some("missing")),
            AdbTarget::Online(online_a)
        );
        assert_eq!(
            select_adb_target(&[offline.clone(), unauthorized.clone()], None),
            AdbTarget::Unauthorized(unauthorized)
        );
        assert_eq!(
            select_adb_target(std::slice::from_ref(&offline), None),
            AdbTarget::Offline(offline)
        );
        assert_eq!(select_adb_target(&[], None), AdbTarget::None);
    }

    #[test]
    fn builds_reverse_remove_and_launch_commands_as_argument_arrays() {
        assert_eq!(
            reverse_args("SER123", 47654),
            vec!["-s", "SER123", "reverse", "tcp:47654", "tcp:47654"]
        );
        assert_eq!(
            remove_reverse_args("SER123", 47654),
            vec!["-s", "SER123", "reverse", "--remove", "tcp:47654"]
        );

        let without_payload = launch_args("SER123", 47654, None);
        assert_eq!(
            without_payload,
            vec![
                "-s",
                "SER123",
                "shell",
                "am",
                "start",
                "-n",
                ADB_ACTIVITY,
                "--es",
                EXTRA_PORT,
                "47654",
            ]
        );

        let payload = r#"{"version":1,"address":"192.168.1.20","port":47654}"#;
        let with_payload = launch_args("SER123", 47654, Some(payload));
        assert_eq!(&with_payload[..10], &without_payload[..]);
        assert_eq!(&with_payload[10..12], ["--es", EXTRA_PAIRING_PAYLOAD]);
        assert_eq!(with_payload.len(), 13);
        assert_eq!(with_payload[12], format!("'{payload}'"));
        let quoted = launch_args("SER123", 47654, Some("a'b"));
        assert_eq!(quoted[12], "'a'\\''b'");
    }

    #[test]
    fn missing_adb_is_visible_and_retries_without_hanging() {
        let fake = FakeAdb::new();
        fake.script_devices(Err("adb not found on PATH".into()));
        fake.script_devices(Err("adb not found on PATH".into()));
        let mut adb = manager(&fake);
        let t0 = Instant::now();

        adb.poll(t0, false, None);
        assert!(matches!(adb.state(), AdbLinkState::NoAdb { .. }));
        let status = adb.status().expect("visible adb missing status");
        assert!(status.contains("adb not found"), "{status}");
        assert!(fake.calls().is_empty());

        adb.poll(t0 + Duration::from_millis(500), false, None);
        assert!(fake.calls().is_empty());
        adb.poll(t0 + SCAN_INTERVAL, false, None);
        assert!(matches!(adb.state(), AdbLinkState::NoAdb { .. }));
    }

    #[test]
    fn no_device_is_visible_without_setup_or_launch() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok("List of devices attached\n".into()));
        let mut adb = manager(&fake);

        adb.poll(Instant::now(), false, None);

        assert_eq!(*adb.state(), AdbLinkState::NoDevice);
        assert!(adb.status().unwrap().contains("no device"));
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn unauthorized_and_offline_devices_are_visible_and_never_launch() {
        let unauthorized = FakeAdb::new();
        unauthorized.script_devices(Ok(
            "List of devices attached\n0123\tunauthorized usb:1-2\n".into()
        ));
        let mut adb = manager(&unauthorized);
        adb.poll(Instant::now(), false, None);
        assert_eq!(
            *adb.state(),
            AdbLinkState::Unauthorized {
                serial: "0123".into()
            }
        );
        let status = adb.status().unwrap();
        assert!(status.contains("unauthorized") && status.contains("USB debugging"));
        assert!(unauthorized.calls().is_empty());

        let offline = FakeAdb::new();
        offline.script_devices(Ok("List of devices attached\n0456\toffline\n".into()));
        let mut adb = manager(&offline);
        adb.poll(Instant::now(), false, None);
        assert_eq!(
            *adb.state(),
            AdbLinkState::Offline {
                serial: "0456".into()
            }
        );
        assert!(adb.status().unwrap().contains("offline"));
        assert!(offline.calls().is_empty());
    }

    #[test]
    fn online_device_sets_up_reverse_and_launches_companion_with_payload() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok(ONLINE_OUTPUT.into()));
        let mut adb = manager(&fake);
        let t0 = Instant::now();
        let payload = r#"{"version":1}"#;

        adb.poll(t0, false, Some(payload));

        assert_eq!(
            *adb.state(),
            AdbLinkState::WaitingForCompanion {
                serial: "R58M123ABC".into()
            }
        );
        assert!(adb.status().unwrap().contains("waiting"));
        let reverse = fake.reverse_calls();
        assert_eq!(reverse.len(), 2);
        assert_eq!(reverse[0], remove_reverse_args("R58M123ABC", 47654));
        assert_eq!(reverse[1], reverse_args("R58M123ABC", 47654));
        let launches = fake.launch_calls();
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0], launch_args("R58M123ABC", 47654, Some(payload)));
        assert!(!fake.calls().iter().flatten().any(|arg| arg == "/bin/sh"));

        // Scan interval throttles device polling; launch backoff throttles am start.
        adb.poll(t0 + Duration::from_millis(500), false, Some(payload));
        assert_eq!(fake.launch_calls().len(), 1);
        adb.poll(t0 + SCAN_INTERVAL, false, Some(payload));
        assert_eq!(fake.launch_calls().len(), 1);
        adb.poll(t0 + LAUNCH_RETRY_INITIAL, false, Some(payload));
        assert_eq!(fake.launch_calls().len(), 2);
        assert_eq!(fake.reverse_calls().len(), 4);
    }

    #[test]
    fn reverse_failure_is_visible_retries_with_backoff_and_does_not_launch() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok(
            "List of devices attached\nSER123\tdevice model:Pixel\n".into()
        ));
        fake.fail_reverse("cannot bind listener");
        let mut adb = manager(&fake);
        let t0 = Instant::now();

        adb.poll(t0, false, None);

        assert_eq!(
            *adb.state(),
            AdbLinkState::ReverseFailed {
                serial: "SER123".into(),
                error: "cannot bind listener".into(),
            }
        );
        assert!(fake.launch_calls().is_empty());
        assert_eq!(fake.reverse_calls().len(), 2);
        let status = adb.status().unwrap();
        assert!(status.contains("setup failed") && status.contains("cannot bind listener"));

        // Reverse setup failure schedules the bounded retry backoff just like launch failure.
        adb.poll(t0 + SCAN_INTERVAL, false, None);
        assert_eq!(fake.reverse_calls().len(), 2);
        adb.poll(t0 + LAUNCH_RETRY_INITIAL, false, None);
        assert_eq!(fake.reverse_calls().len(), 4);
        assert!(fake.launch_calls().is_empty());
        assert!(matches!(adb.state(), AdbLinkState::ReverseFailed { .. }));

        // The second failure backs off further (4 s) rather than retrying every scan.
        adb.poll(t0 + LAUNCH_RETRY_INITIAL + SCAN_INTERVAL, false, None);
        assert_eq!(fake.reverse_calls().len(), 4);
        adb.poll(
            t0 + LAUNCH_RETRY_INITIAL + Duration::from_secs(4),
            false,
            None,
        );
        assert_eq!(fake.reverse_calls().len(), 6);
        assert!(fake.launch_calls().is_empty());
    }

    #[test]
    fn launch_failure_is_visible_and_retries_with_backoff() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok(
            "List of devices attached\nSER123\tdevice model:Pixel\n".into()
        ));
        fake.fail_launch("Activity not found");
        let mut adb = manager(&fake);
        let t0 = Instant::now();

        adb.poll(t0, false, None);

        assert!(matches!(adb.state(), AdbLinkState::LaunchFailed { .. }));
        let status = adb.status().unwrap();
        assert!(
            status.contains("Could not open Companion") && status.contains("Activity not found")
        );
        assert_eq!(fake.launch_calls().len(), 1);
        assert_eq!(fake.reverse_calls().len(), 2);

        adb.poll(t0 + SCAN_INTERVAL, false, None);
        assert_eq!(fake.launch_calls().len(), 1);
        adb.poll(t0 + LAUNCH_RETRY_INITIAL, false, None);
        assert_eq!(fake.launch_calls().len(), 2);
        assert_eq!(fake.reverse_calls().len(), 4);
    }

    #[test]
    fn link_activation_marks_connected_and_drop_relaunches_same_device() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok(
            "List of devices attached\nSER123\tdevice model:Pixel\n".into()
        ));
        let mut adb = manager(&fake);
        let t0 = Instant::now();
        adb.poll(t0, false, None);
        assert_eq!(fake.launch_calls().len(), 1);

        adb.poll(t0 + Duration::from_millis(200), true, None);
        assert_eq!(
            *adb.state(),
            AdbLinkState::Connected {
                serial: "SER123".into()
            }
        );
        assert!(adb.status().is_none());

        let drop_at = t0 + Duration::from_millis(300);
        adb.poll(drop_at, false, None);
        assert_eq!(
            *adb.state(),
            AdbLinkState::WaitingForCompanion {
                serial: "SER123".into()
            }
        );
        assert_eq!(fake.launch_calls().len(), 2);
        assert_eq!(fake.reverse_calls().len(), 4);
    }

    #[test]
    fn stop_removes_reverse_mapping_and_clears_poll_state() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok(
            "List of devices attached\nSER123\tdevice model:Pixel\n".into()
        ));
        let mut adb = manager(&fake);
        let t0 = Instant::now();
        adb.poll(t0, false, None);
        adb.poll(t0 + Duration::from_millis(50), true, None);
        assert_eq!(
            *adb.state(),
            AdbLinkState::Connected {
                serial: "SER123".into()
            }
        );

        adb.stop();

        assert_eq!(*adb.state(), AdbLinkState::Idle);
        assert!(adb.status().is_none());
        let calls = fake.calls();
        assert_eq!(calls.last().unwrap(), &remove_reverse_args("SER123", 47654));
        let reverse_count = fake.reverse_calls().len();

        // No stale backoff/device state: the next poll sets up reverse and launch immediately.
        adb.poll(t0 + Duration::from_millis(60), false, None);
        assert_eq!(fake.reverse_calls().len(), reverse_count + 2);
        assert_eq!(
            *adb.state(),
            AdbLinkState::WaitingForCompanion {
                serial: "SER123".into()
            }
        );
    }

    #[test]
    fn stop_cleans_reverse_after_state_reset_or_partial_serial_tracking() {
        let devices = "List of devices attached\nSER123\tdevice model:Pixel\n";

        // Status reset to Idle while reverse mapping tracking still knows the serial.
        let fake = FakeAdb::new();
        fake.script_devices(Ok(devices.into()));
        let mut adb = manager(&fake);
        adb.poll(Instant::now(), false, None);
        adb.state = AdbLinkState::Idle;
        adb.preferred_serial = None;
        adb.stop();
        assert_eq!(*adb.state(), AdbLinkState::Idle);
        assert_eq!(
            fake.calls().last().unwrap(),
            &remove_reverse_args("SER123", 47654)
        );

        // Reverse tracking and preferred serial both missing; only link state knows the serial.
        let fake = FakeAdb::new();
        fake.script_devices(Ok(devices.into()));
        let mut adb = manager(&fake);
        adb.poll(Instant::now(), false, None);
        adb.reverse_serial = None;
        adb.preferred_serial = None;
        adb.stop();
        assert_eq!(*adb.state(), AdbLinkState::Idle);
        assert_eq!(
            fake.calls().last().unwrap(),
            &remove_reverse_args("SER123", 47654)
        );
    }

    #[test]
    fn unplug_shows_disconnected_and_replug_reconnects() {
        let fake = FakeAdb::new();
        fake.script_devices(Ok(
            "List of devices attached\nSER123\tdevice model:Pixel\n".into()
        ));
        fake.script_devices(Ok("List of devices attached\n".into()));
        fake.script_devices(Ok(
            "List of devices attached\nSER123\tdevice model:Pixel\n".into()
        ));
        let mut adb = manager(&fake);
        let t0 = Instant::now();
        adb.poll(t0, false, None);
        adb.poll(t0 + Duration::from_millis(50), true, None);

        adb.poll(t0 + SCAN_INTERVAL, false, None);
        assert_eq!(*adb.state(), AdbLinkState::Disconnected);
        assert!(adb.status().unwrap().contains("disconnected"));
        assert_eq!(fake.launch_calls().len(), 1);

        adb.poll(t0 + 2 * SCAN_INTERVAL, false, None);
        assert_eq!(
            *adb.state(),
            AdbLinkState::WaitingForCompanion {
                serial: "SER123".into()
            }
        );
        assert_eq!(fake.launch_calls().len(), 2);
        assert_eq!(fake.reverse_calls().len(), 4);
    }
}
