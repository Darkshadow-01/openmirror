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
