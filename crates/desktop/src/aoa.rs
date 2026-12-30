//! Android Open Accessory (AOA) detection, mode-switch handshake, and USB bulk Link.

use std::time::Duration;

use nusb::transfer::{Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient};
use nusb::{DeviceInfo, Interface, MaybeFuture};
use openmirror_core::error::ProtocolError;
use openmirror_core::wire::{encode_frame, Frame, FrameDecoder};

use crate::host::HostSession;
use crate::link::Link;

pub const ACCESSORY_VENDOR_ID: u16 = 0x18d1;
pub const ACCESSORY_PRODUCT_IDS: [u16; 6] = [0x2d00, 0x2d01, 0x2d02, 0x2d03, 0x2d04, 0x2d05];

pub const AOA_GET_PROTOCOL_VERSION: u8 = 0x33;
pub const AOA_SEND_STRING: u8 = 0x34;
pub const AOA_START_ACCESSORY: u8 = 0x35;

pub const AOA_STRING_MANUFACTURER: u16 = 0;
pub const AOA_STRING_MODEL: u16 = 1;
pub const AOA_STRING_DESCRIPTION: u16 = 2;
pub const AOA_STRING_VERSION: u16 = 3;
pub const AOA_STRING_URI: u16 = 4;
pub const AOA_STRING_SERIAL: u16 = 5;

/// Must match `android/app/src/main/res/xml/accessory_filter.xml`.
pub const ACCESSORY_MANUFACTURER: &str = "OpenMirror";
pub const ACCESSORY_MODEL: &str = "OpenMirror Host";
pub const ACCESSORY_DESCRIPTION: &str = "OpenMirror USB Link";
pub const ACCESSORY_VERSION: &str = "1";

const AOA_STRINGS: [(u16, &str); 6] = [
    (AOA_STRING_MANUFACTURER, ACCESSORY_MANUFACTURER),
    (AOA_STRING_MODEL, ACCESSORY_MODEL),
    (AOA_STRING_DESCRIPTION, ACCESSORY_DESCRIPTION),
    (AOA_STRING_VERSION, ACCESSORY_VERSION),
    (AOA_STRING_URI, ""),
    (AOA_STRING_SERIAL, ""),
];

/// Common Android vendor IDs accepted as candidates for an AOA probe.
const ANDROID_VENDOR_IDS: [u16; 13] = [
    0x18d1, // Google
    0x04e8, // Samsung
    0x22b8, // Motorola
    0x1004, // LG
    0x0fce, // Sony
    0x12d1, // Huawei
    0x2717, // Xiaomi
    0x2a70, // OnePlus
    0x22d9, // Oppo / Realme
    0x2d95, // Vivo
    0x2e04, // Nothing
    0x0bb4, // HTC
    0x0b05, // Asus
];

pub fn is_accessory(vendor_id: u16, product_id: u16) -> bool {
    vendor_id == ACCESSORY_VENDOR_ID && ACCESSORY_PRODUCT_IDS.contains(&product_id)
}

pub fn is_android_candidate(vendor_id: u16, product_id: u16) -> bool {
    !is_accessory(vendor_id, product_id)
        && (vendor_id == ACCESSORY_VENDOR_ID || ANDROID_VENDOR_IDS.contains(&vendor_id))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AoaPhase {
    Probe,
    SendString(u16),
    StartAccessory,
    AwaitingAccessory,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AoaAction<'a> {
    GetProtocolVersion,
    SendString { id: u16, text: &'a str },
    StartAccessory,
}

/// Pure AOA mode-switch sequence: probe -> six strings -> start -> wait for re-enumeration.
pub struct AoaHandshake {
    phase: AoaPhase,
    next_string: usize,
}

impl Default for AoaHandshake {
    fn default() -> Self {
        Self::new()
    }
}

impl AoaHandshake {
    pub fn new() -> Self {
        Self {
            phase: AoaPhase::Probe,
            next_string: 0,
        }
    }

    pub fn phase(&self) -> AoaPhase {
        self.phase
    }

    pub fn action(&self) -> Option<AoaAction<'_>> {
        match self.phase {
            AoaPhase::Probe => Some(AoaAction::GetProtocolVersion),
            AoaPhase::SendString(id) => {
                let text = AOA_STRINGS
                    .iter()
                    .find(|(string_id, _)| *string_id == id)
                    .map(|(_, text)| *text)
                    .unwrap_or("");
                Some(AoaAction::SendString { id, text })
            }
            AoaPhase::StartAccessory => Some(AoaAction::StartAccessory),
            AoaPhase::AwaitingAccessory | AoaPhase::Done | AoaPhase::Failed => None,
        }
    }

    /// Record that the current action succeeded and move to the next phase.
    pub fn advance(&mut self) {
        self.phase = match self.phase {
            AoaPhase::Probe => {
                self.next_string = 0;
                AoaPhase::SendString(AOA_STRINGS[0].0)
            }
            AoaPhase::SendString(_) => {
                self.next_string += 1;
                match AOA_STRINGS.get(self.next_string) {
                    Some((next_id, _)) => AoaPhase::SendString(*next_id),
                    None => AoaPhase::StartAccessory,
                }
            }
            AoaPhase::StartAccessory => AoaPhase::AwaitingAccessory,
            AoaPhase::AwaitingAccessory => AoaPhase::Done,
            AoaPhase::Done | AoaPhase::Failed => self.phase,
        };
    }

    /// Record that the accessory re-enumerated after START_ACCESSORY.
    pub fn accessory_attached(&mut self) {
        if self.phase == AoaPhase::AwaitingAccessory {
            self.phase = AoaPhase::Done;
        }
    }

    pub fn fail(&mut self) {
        if self.phase != AoaPhase::Done {
            self.phase = AoaPhase::Failed;
        }
    }

    pub fn is_failed(&self) -> bool {
        self.phase == AoaPhase::Failed
    }

    pub fn is_done(&self) -> bool {
        self.phase == AoaPhase::Done
    }
}

/// AOA SEND_STRING data is UTF-8 with a trailing NUL.
pub fn string_data(text: &str) -> Vec<u8> {
    let mut data = text.as_bytes().to_vec();
    data.push(0);
    data
}

/// Pick the first bulk OUT/IN endpoint pair from `(address, is_bulk)` descriptors.
pub fn select_bulk_endpoints(endpoints: &[(u8, bool)]) -> Option<(u8, u8)> {
    let mut out = None;
    let mut input = None;
    for &(address, is_bulk) in endpoints {
        if !is_bulk {
            continue;
        }
        if address & 0x80 == 0 {
            out.get_or_insert(address);
        } else {
            input.get_or_insert(address);
        }
    }
    Some((out?, input?))
}

fn control_token() -> Duration {
    Duration::from_millis(500)
}

fn probe_version(interface: &Interface) -> Result<u16, String> {
    let bytes = interface
        .control_in(
            ControlIn {
                control_type: ControlType::Vendor,
                recipient: Recipient::Device,
                request: AOA_GET_PROTOCOL_VERSION,
                value: 0,
                index: 0,
                length: 2,
            },
            control_token(),
        )
        .wait()
        .map_err(|e| format!("AOA probe failed: {e}"))?;
    if bytes.len() < 2 {
        return Err("AOA probe returned no protocol version".into());
    }
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn send_string(interface: &Interface, id: u16, text: &str) -> Result<(), String> {
    let data = string_data(text);
    interface
        .control_out(
            ControlOut {
                control_type: ControlType::Vendor,
                recipient: Recipient::Device,
                request: AOA_SEND_STRING,
                value: id,
                index: 0,
                data: &data,
            },
            control_token(),
        )
        .wait()
        .map_err(|e| format!("AOA string {id} failed: {e}"))
}

fn start_accessory(interface: &Interface) -> Result<(), String> {
    interface
        .control_out(
            ControlOut {
                control_type: ControlType::Vendor,
                recipient: Recipient::Device,
                request: AOA_START_ACCESSORY,
                value: 0,
                index: 0,
                data: &[],
            },
            control_token(),
        )
        .wait()
        .map_err(|e| format!("AOA start failed: {e}"))
}

/// Run the AOA handshake against a normal-mode Android device. The device
/// disconnects and re-enumerates as an accessory on success.
pub fn switch_to_accessory(info: &DeviceInfo) -> Result<(), String> {
    let device = info.open().wait().map_err(|e| {
        format!(
            "cannot open USB {:04x}:{:04x} ({e}); on Windows bind WinUSB once with Zadig",
            info.vendor_id(),
            info.product_id()
        )
    })?;
    let interface = device
        .detach_and_claim_interface(0)
        .wait()
        .map_err(|e| format!("cannot claim USB interface 0 for AOA handshake: {e}"))?;
    let mut handshake = AoaHandshake::new();
    while let Some(action) = handshake.action() {
        let result = match action {
            AoaAction::GetProtocolVersion => probe_version(&interface).and_then(|version| {
                if version >= 1 {
                    Ok(())
                } else {
                    Err("device does not support Android Open Accessory".into())
                }
            }),
            AoaAction::SendString { id, text } => send_string(&interface, id, text),
            AoaAction::StartAccessory => start_accessory(&interface),
        };
        match result {
            Ok(()) => handshake.advance(),
            Err(err) => {
                handshake.fail();
                return Err(err);
            }
        }
    }
    Ok(())
}

pub struct UsbLink {
    _interface: Interface,
    ep_in: nusb::Endpoint<Bulk, In>,
    ep_out: nusb::Endpoint<Bulk, Out>,
    decoder: FrameDecoder,
    in_pending: bool,
}

impl UsbLink {
    pub fn open(info: &DeviceInfo) -> Result<Self, String> {
        let device = info.open().wait().map_err(|e| {
            format!("cannot open USB accessory ({e}); on Windows bind WinUSB once with Zadig")
        })?;
        let interface = device
            .detach_and_claim_interface(0)
            .wait()
            .map_err(|e| format!("cannot claim USB accessory interface: {e}"))?;
        let endpoints: Vec<(u8, bool)> = interface
            .descriptor()
            .map(|descriptor| {
                descriptor
                    .endpoints()
                    .map(|endpoint| {
                        (
                            endpoint.address(),
                            endpoint.transfer_type() == nusb::descriptors::TransferType::Bulk,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (out_address, in_address) = select_bulk_endpoints(&endpoints)
            .ok_or_else(|| "USB accessory exposes no bulk pipe".to_string())?;
        let ep_in = interface
            .endpoint::<Bulk, In>(in_address)
            .map_err(|e| format!("USB accessory bulk IN endpoint: {e}"))?;
        let ep_out = interface
            .endpoint::<Bulk, Out>(out_address)
            .map_err(|e| format!("USB accessory bulk OUT endpoint: {e}"))?;
        Ok(Self {
            _interface: interface,
            ep_in,
            ep_out,
            decoder: FrameDecoder::new(),
            in_pending: false,
        })
    }

    fn fill(&mut self, wait: Duration) -> Result<bool, ProtocolError> {
        if !self.in_pending {
            let buffer = self.ep_in.allocate(16 * 1024);
            self.ep_in.submit(buffer);
            self.in_pending = true;
        }
        let Some(completion) = self.ep_in.wait_next_complete(wait) else {
            return Ok(false);
        };
        self.in_pending = false;
        completion
            .status
            .map_err(|e| ProtocolError::Io(format!("USB bulk IN failed: {e:?}")))?;
        let received = completion.buffer;
        if !received.is_empty() {
            self.decoder.feed(&received);
        }
        Ok(true)
    }
}

impl Link for UsbLink {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), ProtocolError> {
        let bytes = encode_frame(frame)?;
        let expected = bytes.len();
        let completion = self
            .ep_out
            .transfer_blocking(bytes.into(), Duration::from_secs(5));
        completion
            .status
            .map_err(|e| ProtocolError::Io(format!("USB bulk OUT failed: {e:?}")))?;
        if completion.actual_len != expected {
            return Err(ProtocolError::Io(format!(
                "USB bulk OUT sent {} of {expected} bytes",
                completion.actual_len
            )));
        }
        Ok(())
    }

    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Frame>, ProtocolError> {
        loop {
            if let Some(frame) = self.decoder.try_decode()? {
                return Ok(Some(frame));
            }
            let wait = timeout.max(Duration::from_millis(1));
            if !self.fill(wait)? {
                return Ok(None);
            }
        }
    }
}

/// Scan USB for an accessory to attach, or switch a candidate Android device into AOA mode.
/// One candidate switch is attempted at a time; re-enumeration shows up on a later scan.
pub fn scan_usb(
    session: &mut HostSession,
    last_probe: &mut Option<nusb::DeviceId>,
) -> Result<(), String> {
    let devices: Vec<DeviceInfo> = nusb::list_devices()
        .wait()
        .map_err(|e| format!("USB enumeration failed: {e}"))?
        .collect();
    if let Some(accessory) = devices
        .iter()
        .find(|device| is_accessory(device.vendor_id(), device.product_id()))
    {
        let link = UsbLink::open(accessory)?;
        session.attach_usb_link(Box::new(link));
        return Ok(());
    }
    if let Some(candidate) = devices.iter().find(|device| {
        is_android_candidate(device.vendor_id(), device.product_id())
            && last_probe.as_ref() != Some(&device.id())
    }) {
        *last_probe = Some(candidate.id());
        switch_to_accessory(candidate)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_accessory_and_android_candidates_but_not_other_usb_devices() {
        assert!(is_accessory(0x18d1, 0x2d00));
        assert!(is_accessory(0x18d1, 0x2d05));
        assert!(!is_accessory(0x18d1, 0x2d06));
        assert!(!is_accessory(0x1234, 0x2d00));

        assert!(is_android_candidate(0x18d1, 0x4ee1));
        assert!(is_android_candidate(0x04e8, 0x6860));
        assert!(!is_android_candidate(0x18d1, 0x2d00));
        assert!(!is_android_candidate(0x05ac, 0x12a8));
        assert!(!is_android_candidate(0x046d, 0xc52b));
    }

    #[test]
    fn handshake_sends_probe_six_strings_then_start_and_waits() {
        let mut handshake = AoaHandshake::new();
        assert_eq!(handshake.action(), Some(AoaAction::GetProtocolVersion));
        handshake.advance();
        let expected = [
            (AOA_STRING_MANUFACTURER, "OpenMirror"),
            (AOA_STRING_MODEL, "OpenMirror Host"),
            (AOA_STRING_DESCRIPTION, "OpenMirror USB Link"),
            (AOA_STRING_VERSION, "1"),
            (AOA_STRING_URI, ""),
            (AOA_STRING_SERIAL, ""),
        ];
        for (id, text) in expected {
            assert_eq!(handshake.action(), Some(AoaAction::SendString { id, text }));
            handshake.advance();
        }
        assert_eq!(handshake.action(), Some(AoaAction::StartAccessory));
        handshake.advance();
        assert_eq!(handshake.phase(), AoaPhase::AwaitingAccessory);
        assert_eq!(handshake.action(), None);
        assert!(!handshake.is_done());
        handshake.accessory_attached();
        assert!(handshake.is_done());
        assert_eq!(handshake.phase(), AoaPhase::Done);
    }

    #[test]
    fn handshake_failure_is_terminal_and_only_after_probe_advances() {
        let mut handshake = AoaHandshake::new();
        handshake.fail();
        assert!(handshake.is_failed());
        assert_eq!(handshake.action(), None);
        handshake.advance();
        assert!(handshake.is_failed());

        let mut handshake = AoaHandshake::new();
        handshake.accessory_attached();
        assert_eq!(handshake.phase(), AoaPhase::Probe);
    }

    #[test]
    fn strings_are_nul_terminated_utf8() {
        assert_eq!(string_data("OpenMirror"), b"OpenMirror\0");
        assert_eq!(string_data(""), b"\0");
    }

    #[test]
    fn selects_first_bulk_out_in_pair_ignoring_non_bulk_and_missing_direction() {
        assert_eq!(
            select_bulk_endpoints(&[(0x81, true), (0x02, true), (0x83, true), (0x04, true)]),
            Some((0x02, 0x81))
        );
        assert_eq!(select_bulk_endpoints(&[(0x81, false), (0x02, true)]), None);
        assert_eq!(select_bulk_endpoints(&[(0x81, true), (0x02, false)]), None);
        assert_eq!(select_bulk_endpoints(&[]), None);
    }
}
