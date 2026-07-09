import Foundation
import CryptoKit

struct EncryptionHandshake {
    private let privateKey: Curve25519.KeyAgreement.PrivateKey
    let publicKey: Curve25519.KeyAgreement.PublicKey
    
    init() {
        self.privateKey = Curve25519.KeyAgreement.PrivateKey()
        self.publicKey = privateKey.publicKey
    }
    
    func computeSharedSecret(remotePublicKey: Data) throws -> SymmetricKey {
        let remoteKey = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: remotePublicKey)
        let sharedSecret = try privateKey.sharedSecretFromKeyAgreement(with: remoteKey)
        return sharedSecret.hkdfDerivedSymmetricKey(
            using: SHA256.self,
            salt: Data(),
            sharedInfo: Data(),
            outputByteCount: 32
        )
    }
    
    func encrypt(data: Data, key: SymmetricKey, nonce: Data) throws -> Data {
        let sealBox = try AES.GCM.seal(data, using: key, nonce: AES.GCM.Nonce(data: nonce))
        return sealBox.combined!
    }
    
    func decrypt(data: Data, key: SymmetricKey, nonce: Data) throws -> Data {
        let sealBox = try AES.GCM.SealedBox(combined: data)
        return try AES.GCM.open(sealBox, using: key, nonce: AES.GCM.Nonce(data: nonce))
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
