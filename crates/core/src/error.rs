use thiserror::Error;

#[derive(Error, Debug)]
pub enum CryptoError {
    #[error("key derivation failed")]
    KeyDerivationFailed,

    #[error("encryption failed")]
    EncryptionFailed,

    #[error("decryption failed")]
    DecryptionFailed,

    #[error("invalid key length")]
    InvalidKeyLength,
}

#[derive(Error, Debug)]
pub enum WireError {
    #[error("frame too large: {0} bytes")]
    FrameTooLarge(usize),

    #[error("invalid frame type: {0}")]
    InvalidFrameType(u8),

    #[error("serialization failed: {0}")]
    Serialization(String),
}

#[derive(Error, Debug)]
pub enum ProtocolError {
    #[error("invalid pairing payload: {0}")]
    InvalidPayload(String),

    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u8),

    #[error("pairing payload expired")]
    PairingExpired,

    #[error("pairing token proof invalid")]
    InvalidTokenProof,

    #[error("host public key does not match pairing payload")]
    HostKeyMismatch,

    #[error("peer public key does not match pinned trust")]
    PeerKeyMismatch,

    #[error("unexpected message for current handshake state")]
    UnexpectedMessage,

    #[error("SAS was not confirmed")]
    SasNotConfirmed,

    #[error("handshake is not complete")]
    HandshakeIncomplete,

    #[error("key confirmation failed")]
    KeyConfirmationFailed,

    #[error("peer is not trusted")]
    UntrustedPeer,

    #[error("replayed or rolled back frame")]
    ReplayDetected,

    #[error("sequence number exhausted")]
    SequenceExhausted,

    #[error("malformed frame: {0}")]
    MalformedFrame(String),

    #[error("frame too large: {0} bytes")]
    FrameTooLarge(usize),

    #[error("invalid session state transition")]
    InvalidStateTransition,

    #[error("serialization failed: {0}")]
    Serialization(String),

    #[error("I/O failed: {0}")]
    Io(String),

    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),

    #[error("wire error: {0}")]
    Wire(#[from] WireError),
}

impl From<serde_json::Error> for ProtocolError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialization(error.to_string())
    }
}

impl From<std::io::Error> for ProtocolError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
