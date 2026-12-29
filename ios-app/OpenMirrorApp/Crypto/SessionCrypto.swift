import Foundation
import CryptoKit

/// Session cryptography matching OpenMirror's Rust core (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`).
/// Never writes plaintext frames or stores private keys in plain files/SQLite.
struct SessionCrypto {
    private let sendingKey: SymmetricKey
    private let receivingKey: SymmetricKey
    private var sendSeq: UInt64 = 0
    private var lastRecvSeq: UInt64?

    let sasFingerprintHex: String

    init(localPrivateKey: Curve25519.KeyAgreement.PrivateKey, remotePublicKeyBytes: Data, isInitiator: Bool) throws {
        let remotePublicKey = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: remotePublicKeyBytes)
        let sharedSecret = try localPrivateKey.sharedSecretFromKeyAgreement(with: remotePublicKey)

        let d2sKey = sharedSecret.hkdfDerivedSymmetricKey(
            using: SHA256.self,
            salt: Data(),
            sharedInfo: Data("openmirror-v1-d2s-enc".utf8),
            outputByteCount: 32
        )
        let s2dKey = sharedSecret.hkdfDerivedSymmetricKey(
            using: SHA256.self,
            salt: Data(),
            sharedInfo: Data("openmirror-v1-s2d-enc".utf8),
            outputByteCount: 32
        )

        self.sendingKey = isInitiator ? d2sKey : s2dKey
        self.receivingKey = isInitiator ? s2dKey : d2sKey

        var hashInput = Data()
        if isInitiator {
            hashInput.append(localPrivateKey.publicKey.rawRepresentation)
            hashInput.append(remotePublicKeyBytes)
        } else {
            hashInput.append(remotePublicKeyBytes)
            hashInput.append(localPrivateKey.publicKey.rawRepresentation)
        }
        let digest = SHA256.hash(data: hashInput)
        self.sasFingerprintHex = digest.prefix(6).map { String(format: "%02x", $0) }.joined().uppercased()
    }

    mutating func seal(_ plaintext: Data, aad: Data) throws -> (seq: UInt64, sealedBox: Data) {
        sendSeq += 1
        let nonce = try makeNonce(seq: sendSeq)
        let box = try ChaChaPoly.seal(plaintext, using: sendingKey, nonce: nonce, authenticating: aad)
        return (sendSeq, box.combined)
    }

    mutating func open(seq: UInt64, combined: Data, aad: Data) throws -> Data {
        if let prev = lastRecvSeq, seq <= prev {
            throw SessionCryptoError.replayedSequence
        }
        let nonce = try makeNonce(seq: seq)
        let box = try ChaChaPoly.SealedBox(combined: combined)
        let plaintext = try ChaChaPoly.open(box, using: receivingKey, nonce: nonce, authenticating: aad)
        lastRecvSeq = seq
        return plaintext
    }

    private func makeNonce(seq: UInt64) throws -> ChaChaPoly.Nonce {
        var bytes = Data(count: 12)
        var le = seq.littleEndian
        withUnsafeBytes(of: &le) { bytes.replaceSubrange(0..<8, with: $0) }
        return try ChaChaPoly.Nonce(data: bytes)
    }
}

enum SessionCryptoError: Error {
    case replayedSequence
}
