// Phase 2c (#65): mDNS discovery contract for `_openmirror._tcp.local`
// (PHASE_2 §1). This module owns the bounded TXT encode/parse and the
// discovered-endpoint model; `browser` is the mdns-sd socket adapter and
// `pairing` is the TOFU trust flow.
//
// Trust boundary: TXT records are attacker-controlled. Every value is checked
// against the documented contract before it becomes an endpoint, and record
// counts / key / value lengths are capped before any collection grows.

use std::collections::HashSet;

use ring::digest;
use serde::{Deserialize, Serialize};

use crate::crypto::keypair::PublicKey;
use crate::error::DiscoveryError;
use crate::protocol::continuity::{
    CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER,
    CAPABILITY_NOTIFICATIONS, CAPABILITY_VIDEO, KNOWN_CAPABILITIES, MIN_SUPPORTED_PROTOCOL_VERSION,
    PROTOCOL_VERSION,
};

pub mod browser;
pub mod pairing;
pub mod qr_pairing;

/// Service type used by the Android agent (`_openmirror._tcp.`); mdns-sd
/// reports it with the `.local.` suffix.
pub const LAN_SERVICE_TYPE: &str = "_openmirror._tcp.local.";
pub const LAN_DEFAULT_PORT: u16 = 7200;

/// `fp` is a truncated SHA-256 identity-key fingerprint: 8 bytes, 16 hex chars.
pub const DISCOVERY_FINGERPRINT_HEX_LEN: usize = 16;

// Bounds on attacker-controlled discovery input (RFC 6763 TXT records).
pub const MAX_TXT_RECORDS: usize = 16;
pub const MAX_TXT_KEY_BYTES: usize = 32;
pub const MAX_TXT_VALUE_BYTES: usize = 256;
pub const MAX_LABEL_BYTES: usize = 64;
pub const MAX_HOST_BYTES: usize = 255;

/// TXT capability names, in wire-emission order (PHASE_2 §1).
pub const CAPABILITY_TXT_NAMES: [(&str, u32); 6] = [
    ("video", CAPABILITY_VIDEO),
    ("audio", CAPABILITY_AUDIO),
    ("control", CAPABILITY_CONTROL),
    ("clip", CAPABILITY_CLIPBOARD),
    ("notif", CAPABILITY_NOTIFICATIONS),
    ("file", CAPABILITY_FILE_TRANSFER),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Android,
    Ios,
}

impl Platform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "android" => Some(Self::Android),
            "ios" => Some(Self::Ios),
            _ => None,
        }
    }
}

/// Capability mask → `caps` TXT value (`video,audio,...`); unknown bits are
/// ignored, matching the Android advertiser.
pub fn capability_txt_names(capabilities: u32) -> String {
    CAPABILITY_TXT_NAMES
        .iter()
        .filter(|(_, bit)| capabilities & bit != 0)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(",")
}

/// Strict `caps` parse: empty means no capabilities; any unknown name fails.
pub fn parse_capability_txt(csv: &str) -> Option<u32> {
    if csv.is_empty() {
        return Some(0);
    }
    let mut mask = 0;
    for name in csv.split(',') {
        let bit = CAPABILITY_TXT_NAMES
            .iter()
            .find(|(candidate, _)| *candidate == name)?
            .1;
        mask |= bit;
    }
    Some(mask)
}

/// Canonical `fp` check: exactly 16 lowercase hex chars.
pub fn is_discovery_fingerprint(value: &str) -> bool {
    value.len() == DISCOVERY_FINGERPRINT_HEX_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Truncated SHA-256 of the device X25519 identity key, as advertised in `fp`.
/// Discovery hint only — authentication stays with the handshake + SAS.
pub fn discovery_fingerprint(public: &PublicKey) -> String {
    let digest = digest::digest(&digest::SHA256, public.as_bytes());
    hex::encode(&digest.as_ref()[..DISCOVERY_FINGERPRINT_HEX_LEN / 2])
}

/// The TXT payload of one advertisement (PHASE_2 §1). `port` comes from the
/// SRV record, so parsing TXT alone yields the default LAN port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanAdvertisement {
    pub platform: Platform,
    pub fingerprint_hex: String,
    pub capabilities: u32,
    pub port: u16,
}

impl LanAdvertisement {
    fn validate(&self) -> Result<(), DiscoveryError> {
        if !is_discovery_fingerprint(&self.fingerprint_hex) {
            return Err(DiscoveryError::InvalidRecord(format!(
                "invalid fingerprint: {}",
                self.fingerprint_hex
            )));
        }
        if self.capabilities & !KNOWN_CAPABILITIES != 0 {
            return Err(DiscoveryError::InvalidRecord(
                "capability mask has unknown bits".into(),
            ));
        }
        if self.port == 0 {
            return Err(DiscoveryError::InvalidRecord(
                "port must be non-zero".into(),
            ));
        }
        Ok(())
    }

    /// Emit the contract TXT records in a fixed order.
    pub fn encode_txt(&self) -> Result<Vec<(String, String)>, DiscoveryError> {
        self.validate()?;
        Ok(vec![
            ("v".to_string(), PROTOCOL_VERSION.to_string()),
            ("plat".to_string(), self.platform.as_str().to_string()),
            ("fp".to_string(), self.fingerprint_hex.clone()),
            ("caps".to_string(), capability_txt_names(self.capabilities)),
        ])
    }

    /// Parse a discovered peer's TXT records. Unknown keys are ignored for
    /// forward compatibility; missing, duplicate, or invalid known values fail
    /// closed.
    pub fn parse_txt<'a, I>(records: I) -> Result<Self, DiscoveryError>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut count = 0usize;
        let (mut version, mut platform, mut fingerprint, mut caps) = (None, None, None, None);
        for (key, value) in records {
            count += 1;
            if count > MAX_TXT_RECORDS {
                return Err(DiscoveryError::InvalidRecord(format!(
                    "more than {MAX_TXT_RECORDS} TXT records"
                )));
            }
            if key.len() > MAX_TXT_KEY_BYTES {
                return Err(DiscoveryError::InvalidRecord("TXT key too long".into()));
            }
            if value.len() > MAX_TXT_VALUE_BYTES {
                return Err(DiscoveryError::InvalidRecord("TXT value too long".into()));
            }
            if !seen.insert(key) {
                return Err(DiscoveryError::InvalidRecord(format!(
                    "duplicate TXT key: {key}"
                )));
            }
            match key {
                "v" => version = Some(value),
                "plat" => platform = Some(value),
                "fp" => fingerprint = Some(value),
                "caps" => caps = Some(value),
                _ => {}
            }
        }

        let version = version.ok_or_else(|| missing("v"))?;
        let version: u16 = version
            .parse()
            .map_err(|_| DiscoveryError::InvalidRecord(format!("invalid version: {version}")))?;
        if !(MIN_SUPPORTED_PROTOCOL_VERSION..=PROTOCOL_VERSION).contains(&version) {
            return Err(DiscoveryError::InvalidRecord(format!(
                "unsupported version: {version}"
            )));
        }
        let platform = Platform::parse(platform.ok_or_else(|| missing("plat"))?)
            .ok_or_else(|| DiscoveryError::InvalidRecord("unknown platform".into()))?;
        let fingerprint_hex = fingerprint
            .ok_or_else(|| missing("fp"))?
            .to_ascii_lowercase();
        if !is_discovery_fingerprint(&fingerprint_hex) {
            return Err(DiscoveryError::InvalidRecord("invalid fingerprint".into()));
        }
        let capabilities = parse_capability_txt(caps.ok_or_else(|| missing("caps"))?)
            .ok_or_else(|| DiscoveryError::InvalidRecord("unknown capability".into()))?;

        Ok(Self {
            platform,
            fingerprint_hex,
            capabilities,
            port: LAN_DEFAULT_PORT,
        })
    }
}

fn missing(key: &str) -> DiscoveryError {
    DiscoveryError::InvalidRecord(format!("missing TXT key: {key}"))
}

/// A discovered or saved LAN peer. Persisted metadata only — trust keys live
/// in the OS keychain, never in SQLite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanEndpoint {
    pub fingerprint_hex: String,
    pub label: String,
    pub platform: Platform,
    pub capabilities: u32,
    pub host: String,
    pub port: u16,
}

impl LanEndpoint {
    pub fn validate(&self) -> Result<(), DiscoveryError> {
        if !is_discovery_fingerprint(&self.fingerprint_hex) {
            return Err(DiscoveryError::InvalidEndpoint(
                "fingerprint must be 16 lowercase hex chars".into(),
            ));
        }
        if self.capabilities & !KNOWN_CAPABILITIES != 0 {
            return Err(DiscoveryError::InvalidEndpoint(
                "capability mask has unknown bits".into(),
            ));
        }
        if self.port == 0 {
            return Err(DiscoveryError::InvalidEndpoint(
                "port must be non-zero".into(),
            ));
        }
        if self.host.is_empty() || self.host.len() > MAX_HOST_BYTES {
            return Err(DiscoveryError::InvalidEndpoint(
                "host length out of range".into(),
            ));
        }
        if self
            .host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '\\')
        {
            return Err(DiscoveryError::InvalidEndpoint(
                "host contains an invalid character".into(),
            ));
        }
        if self.label.trim().is_empty() || self.label.len() > MAX_LABEL_BYTES {
            return Err(DiscoveryError::InvalidEndpoint(
                "label length out of range".into(),
            ));
        }
        if self.label.chars().any(char::is_control) {
            return Err(DiscoveryError::InvalidEndpoint(
                "label contains a control character".into(),
            ));
        }
        Ok(())
    }
}
