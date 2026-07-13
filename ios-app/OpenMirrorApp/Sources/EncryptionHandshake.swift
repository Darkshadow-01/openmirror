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
        // Sort keys lexicographically to match Rust's compute_combined_fingerprint
        let (first, second): (Data, Data)
        if localKey <= remoteKey {
            (first, second) = (localKey, remoteKey)
        } else {
            (first, second) = (remoteKey, localKey)
        }
        let combined = first + second
        let digest = SHA256.hash(data: combined)
        return Data(digest)
    }
    
    static func fingerprintToSAS(_ fingerprint: Data) -> String {
        // 6-word SAS: each byte maps to a word from a 256-word list
        let wordlist = [
            "abandon", "ability", "able", "about", "above", "absent", "absorb", "abstract",
            "absurd", "abuse", "access", "accident", "account", "accuse", "achieve", "acid",
            "acoustic", "acquire", "across", "act", "action", "actor", "actress", "actual",
            "adapt", "add", "addict", "address", "adjust", "admit", "adult", "advance",
            "advice", "aerobic", "affair", "afford", "afraid", "again", "age", "agent",
            "agree", "ahead", "aim", "air", "airport", "aisle", "alarm", "album",
            "alcohol", "alert", "alien", "all", "alley", "allow", "almost", "alone",
            "alpha", "already", "also", "alter", "always", "amateur", "amazing", "among",
            "amount", "amused", "analyst", "anchor", "ancient", "anger", "angle", "angry",
            "animal", "ankle", "announce", "annual", "another", "answer", "antenna", "antique",
            "anxiety", "any", "apart", "apology", "appear", "apple", "approve", "april",
            "arch", "arctic", "area", "arena", "argue", "arm", "armed", "armor",
            "army", "around", "arrange", "arrest", "arrive", "arrow", "art", "artefact",
            "artist", "artwork", "ask", "aspect", "assault", "asset", "assist", "assume",
            "asthma", "athlete", "atom", "attack", "attend", "attitude", "attract", "auction",
            "audit", "august", "aunt", "author", "auto", "autumn", "average", "avocado",
            "avoid", "awake", "aware", "awesome", "awful", "awkward", "axis", "baby",
            "bachelor", "bacon", "badge", "bag", "balance", "balcony", "ball", "bamboo",
            "banana", "banner", "bar", "barely", "bargain", "barrel", "base", "basic",
            "basket", "battle", "beach", "bean", "beauty", "because", "become", "beef",
            "before", "begin", "behave", "behind", "believe", "below", "belt", "bench",
            "benefit", "best", "betray", "better", "between", "beyond", "bicycle", "bid",
            "bike", "bind", "biology", "bird", "birth", "bitter", "black", "blade",
            "blame", "blanket", "blast", "bleak", "bless", "blind", "blood", "blossom",
            "blow", "blue", "blur", "blush", "board", "boat", "body", "boil",
            "bomb", "bone", "bonus", "book", "boost", "border", "boring", "borrow",
            "boss", "bottom", "bounce", "box", "boy", "bracket", "brain", "brand",
            "brass", "brave", "bread", "breeze", "brick", "bridge", "brief", "bright",
            "bring", "brisk", "broccoli", "broken", "bronze", "broom", "brother", "brown",
            "brush", "bubble", "buddy", "budget", "buffalo", "build", "bulb", "bulk",
            "bullet", "bundle", "bunny", "burden", "burger", "burst", "bus", "business",
            "busy", "butter", "buyer", "buzz", "cabbage", "cabin", "cable", "cactus",
            "cage", "cake", "call", "calm", "camera", "camp", "can", "canal",
            "cancel", "candy", "cannon", "canoe", "canvas", "canyon", "capable", "capital",
            "captain", "car", "carbon", "card", "cargo", "carpet", "carry", "cart",
            "case", "cash", "casino", "castle", "casual", "cat", "catalog", "catch",
            "category", "cattle", "caught", "cause", "caution", "cave", "ceiling", "celery",
        ]
        
        var words: [String] = []
        for i in 0..<min(6, fingerprint.count) {
            let byte = fingerprint[fingerprint.startIndex + i]
            words.append(wordlist[Int(byte)])
        }
        return words.joined(separator: " ")
    }
}
