// 256-word list for SAS display (subset of BIP39 English).
// Each byte of the fingerprint maps to one word, giving 6 words = 48 bits of SAS.

use crate::crypto::fingerprint::Fingerprint;

pub const WORDLIST: [&str; 256] = [
    "abandon", "ability", "able", "about", "above", "absent", "absorb", "abstract", "absurd",
    "abuse", "access", "accident", "account", "accuse", "achieve", "acid", "acoustic", "acquire",
    "across", "act", "action", "actor", "actress", "actual", "adapt", "add", "addict", "address",
    "adjust", "admit", "adult", "advance", "advice", "aerobic", "affair", "afford", "afraid",
    "again", "age", "agent", "agree", "ahead", "aim", "air", "airport", "aisle", "alarm", "album",
    "alcohol", "alert", "alien", "all", "alley", "allow", "almost", "alone", "alpha", "already",
    "also", "alter", "always", "amateur", "amazing", "among", "amount", "amused", "analyst",
    "anchor", "ancient", "anger", "angle", "angry", "animal", "ankle", "announce", "annual",
    "another", "answer", "antenna", "antique", "anxiety", "any", "apart", "apology", "appear",
    "apple", "approve", "april", "arch", "arctic", "area", "arena", "argue", "arm", "armed",
    "armor", "army", "around", "arrange", "arrest", "arrive", "arrow", "art", "artefact", "artist",
    "artwork", "ask", "aspect", "assault", "asset", "assist", "assume", "asthma", "athlete",
    "atom", "attack", "attend", "attitude", "attract", "auction", "audit", "august", "aunt",
    "author", "auto", "autumn", "average", "avocado", "avoid", "awake", "aware", "awesome",
    "awful", "awkward", "axis", "baby", "bachelor", "bacon", "badge", "bag", "balance", "balcony",
    "ball", "bamboo", "banana", "banner", "bar", "barely", "bargain", "barrel", "base", "basic",
    "basket", "battle", "beach", "bean", "beauty", "because", "become", "beef", "before", "begin",
    "behave", "behind", "believe", "below", "belt", "bench", "benefit", "best", "betray", "better",
    "between", "beyond", "bicycle", "bid", "bike", "bind", "biology", "bird", "birth", "bitter",
    "black", "blade", "blame", "blanket", "blast", "bleak", "bless", "blind", "blood", "blossom",
    "blow", "blue", "blur", "blush", "board", "boat", "body", "boil", "bomb", "bone", "bonus",
    "book", "boost", "border", "boring", "borrow", "boss", "bottom", "bounce", "box", "boy",
    "bracket", "brain", "brand", "brass", "brave", "bread", "breeze", "brick", "bridge", "brief",
    "bright", "bring", "brisk", "broccoli", "broken", "bronze", "broom", "brother", "brown",
    "brush", "bubble", "buddy", "budget", "buffalo", "build", "bulb", "bulk", "bullet", "bundle",
    "bunny", "burden", "burger", "burst", "bus", "business", "busy", "butter", "buyer", "buzz",
    "cabbage", "cabin", "cable", "cactus",
];

/// Convert a fingerprint to a 6-word SAS string.
/// Each byte of the first 6 bytes maps to a word from the 256-word list.
pub fn fingerprint_to_sas_string(fingerprint: &Fingerprint) -> String {
    let bytes = &fingerprint.as_bytes()[..6];
    let words: Vec<&str> = bytes.iter().map(|&b| WORDLIST[b as usize]).collect();
    words.join(" ")
}

/// Convert a fingerprint to a 6-digit numeric SAS for compact UI display.
/// Big-endian u32 of the first 4 fingerprint bytes modulo 1,000,000, zero-padded.
pub fn fingerprint_to_sas_digits(fingerprint: &Fingerprint) -> String {
    let bytes = fingerprint.as_bytes();
    let value = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
    format!("{value:06}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::fingerprint::Fingerprint;

    #[test]
    fn test_sas_words() {
        let fp = Fingerprint([0u8; 32]);
        let sas = fingerprint_to_sas_string(&fp);
        assert_eq!(sas, "abandon abandon abandon abandon abandon abandon");
    }

    #[test]
    fn test_sas_unique_words() {
        let fp = Fingerprint([
            0, 1, 2, 3, 4, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ]);
        let sas = fingerprint_to_sas_string(&fp);
        assert_eq!(sas, "abandon ability able about above absent");
    }

    #[test]
    fn test_sas_digits() {
        let zero = Fingerprint([0u8; 32]);
        assert_eq!(fingerprint_to_sas_digits(&zero), "000000");
        let mut fp = [0u8; 32];
        fp[..4].copy_from_slice(&[0x45, 0x91, 0x01, 0x3e]);
        assert_eq!(fingerprint_to_sas_digits(&Fingerprint(fp)), "130942");
    }
}
