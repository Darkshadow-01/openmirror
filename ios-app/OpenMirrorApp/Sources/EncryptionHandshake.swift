import Foundation
import CryptoKit

struct EncryptionHandshake {
    private let privateKey: Curve25519.KeyAgreement.PrivateKey
    let publicKey: Curve25519.KeyAgreement.PublicKey
    
    init() {
        self.privateKey = Curve25519.KeyAgreement.PrivateKey()
        self.publicKey = privateKey.publicKey
    }
    
    func computeSharedSecret(remotePublicKey: Data, isDesktopToDevice: Bool = true) throws -> SymmetricKey {
        let remoteKey = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: remotePublicKey)
        let sharedSecret = try privateKey.sharedSecretFromKeyAgreement(with: remoteKey)
        
        let salt = Data("openmirror-v1".utf8)
        let info = Data((isDesktopToDevice ? "openmirror-v1-d2s-enc" : "openmirror-v1-s2d-enc").utf8)
        
        return sharedSecret.hkdfDerivedSymmetricKey(
            using: SHA256.self,
            salt: salt,
            sharedInfo: info,
            outputByteCount: 32
        )
    }
    
    func encrypt(data: Data, key: SymmetricKey, nonce: Data) throws -> Data {
        let box = try ChaChaPoly.seal(data, using: key, nonce: ChaChaPoly.Nonce(data: nonce))
        return box.combined
    }
    
    func decrypt(data: Data, key: SymmetricKey, nonce: Data) throws -> Data {
        let box = try ChaChaPoly.SealedBox(combined: data)
        return try ChaChaPoly.open(box, using: key, nonce: ChaChaPoly.Nonce(data: nonce))
    }
    
    static func computeFingerprint(localKey: Data, remoteKey: Data) -> Data {
        let combined = localKey + remoteKey
        let digest = SHA256.hash(data: combined)
        return Data(digest)
    }
    
    static func fingerprintToSAS(_ fingerprint: Data) -> String {
        let hex = fingerprint.prefix(6).map { String(format: "%02x", $0) }.joined()
        return hex
    }
}
