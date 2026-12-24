use thiserror::Error;

#[derive(Error, Debug)]
pub enum CryptoError {
    #[error("key derivation failed")]
    KeyDerivationFailed,

    #[error("encryption failed")]
    EncryptionFailed,

    #[error("decryption failed")]
    DecryptionFailed,

    #[error("replay detected: {0}")]
    ReplayDetected(String),

    #[error("invalid key length")]
    InvalidKeyLength,

    #[error("invalid peer name: {0}")]
    InvalidPeerName(String),

    #[error("invalid base64 encoding")]
    InvalidBase64,

    #[error("invalid frame type: {0}")]
    InvalidFrameType(u8),

    #[error("serialization failed: {0}")]
    Serialization(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Error, Debug)]
pub enum ProtocolError {
    #[error("invalid frame: {0}")]
    InvalidFrame(String),

    #[error("incomplete frame: need {needed} bytes, have {available}")]
    IncompleteFrame { needed: usize, available: usize },

    #[error("frame too large: {0} bytes")]
    FrameTooLarge(usize),

    #[error("unexpected frame type: {0}")]
    UnexpectedFrame(u8),
}

#[derive(Error, Debug)]
pub enum TransportError {
    #[error("connection failed: {0}")]
    Connection(String),

    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),

    #[error("timeout")]
    Timeout,

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Error, Debug)]
pub enum DiscoveryError {
    #[error("invalid discovery record: {0}")]
    InvalidRecord(String),

    #[error("invalid LAN endpoint: {0}")]
    InvalidEndpoint(String),

    #[error("peer key does not match the pinned key")]
    PeerKeyMismatch,

    #[error("keychain error: {0}")]
    Keychain(String),
}

#[derive(Error, Clone, Debug, PartialEq, Eq)]
pub enum PairingError {
    #[error("invalid pairing URI: {0}")]
    InvalidUri(String),

    #[error("invalid pairing TTL")]
    InvalidTtl,

    #[error("pairing mode is not active")]
    Inactive,

    #[error("pairing offer expired")]
    Expired,

    #[error("peer identity does not match the pairing offer")]
    IdentityMismatch,

    #[error("invalid pairing proof: {0}")]
    InvalidProof(String),

    #[error("pairing proof rejected")]
    ProofMismatch,

    #[error("too many failed pairing attempts")]
    TooManyAttempts,
}

#[derive(Error, Debug)]
pub enum StorageError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("migration error: {0}")]
    Migration(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid data: {0}")]
    InvalidData(String),
}
