package com.openmirror.server

import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.params.X25519KeyGenerationParameters
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import java.io.InputStream
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.spec.PKCS8EncodedKeySpec
import java.security.spec.X509EncodedKeySpec
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

class HandshakeVectorTest {

    @Test
    fun testCryptoVectors() {
        val v = loadVectors()

        val alicePriv = pkcs8X25519(decodeHex(v.getString("alice_private_hex")))
        val alicePub = x509X25519(base64Decode(v.getString("alice_public_base64")))
        val bobPriv = pkcs8X25519(decodeHex(v.getString("bob_private_hex")))
        val bobPub = x509X25519(base64Decode(v.getString("bob_public_base64")))

        // Shared secret: Alice private + Bob public
        val sharedAlice = ecdh(alicePriv, bobPub)
        assertEquals("shared_secret", v.getString("shared_secret_base64"), base64Encode(sharedAlice))

        // Symmetry: Bob private + Alice public
        val sharedBob = ecdh(bobPriv, alicePub)
        assertArrayEquals("shared_secret symmetric", sharedAlice, sharedBob)

        // HKDF session keys
        val salt = "openmirror-v1".toByteArray()
        val d2s = hkdf(salt, sharedAlice, "openmirror-v1-d2s-enc".toByteArray(), 32)
        assertEquals("d2s_key", v.getString("d2s_key_base64"), base64Encode(d2s))

        val s2d = hkdf(salt, sharedAlice, "openmirror-v1-s2d-enc".toByteArray(), 32)
        assertEquals("s2d_key", v.getString("s2d_key_base64"), base64Encode(s2d))

        // Combined fingerprint + SAS
        val fp = combinedFingerprint(base64Decode(v.getString("alice_public_base64")),
            base64Decode(v.getString("bob_public_base64")))
        assertEquals("fingerprint", v.getString("combined_fingerprint_hex"), hex(fp))
        assertEquals("android_sas", v.getString("android_sas_hex"), hex(fp.take(6).toByteArray()))

        // AEAD encrypt
        val aead = v.getJSONObject("aead_encrypt")
        val pt = base64Decode(aead.getString("plaintext_base64"))
        val aad = base64Decode(aead.getString("aad_base64"))
        val nonce = decodeHex(aead.getString("nonce_hex"))
        val wantCt = base64Decode(aead.getString("ciphertext_data_base64"))
        val wantTag = decodeHex(aead.getString("ciphertext_tag_hex"))

        val cipher = Cipher.getInstance("ChaCha20-Poly1305")
        cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(d2s, "ChaCha20-Poly1305"), IvParameterSpec(nonce))
        cipher.updateAAD(aad)
        val out = cipher.doFinal(pt)

        assertArrayEquals("ciphertext data", wantCt, out.copyOfRange(0, out.size - 16))
        assertArrayEquals("ciphertext tag", wantTag, out.copyOfRange(out.size - 16, out.size))

        // Decrypt round-trip
        val dec = Cipher.getInstance("ChaCha20-Poly1305")
        dec.init(Cipher.DECRYPT_MODE, SecretKeySpec(d2s, "ChaCha20-Poly1305"), IvParameterSpec(nonce))
        dec.updateAAD(aad)
        assertArrayEquals("decrypt", pt, dec.doFinal(out))
    }

    @Test
    fun bouncyCastleX25519MatchesVectors() {
        val v = loadVectors()
        val alicePriv = decodeHex(v.getString("alice_private_hex"))
        val alicePub = base64Decode(v.getString("alice_public_base64"))
        val bobPub = base64Decode(v.getString("bob_public_base64"))

        // SocketServer's on-device handshake uses BouncyCastle (Android JCA has
        // no X25519): the shared secret must match the cross-generated vectors.
        val shared = ByteArray(32)
        X25519Agreement().apply { init(X25519PrivateKeyParameters(alicePriv, 0)) }
            .calculateAgreement(X25519PublicKeyParameters(bobPub, 0), shared, 0)
        assertEquals("bc shared_secret", v.getString("shared_secret_base64"), base64Encode(shared))

        // Fresh keypair (as performHandshake generates) must agree symmetrically
        // with the vector peer -- the exact two-sided computation of the handshake.
        val generator = X25519KeyPairGenerator()
        generator.init(X25519KeyGenerationParameters(java.security.SecureRandom()))
        val kp = generator.generateKeyPair()
        val ourPub = kp.public as X25519PublicKeyParameters
        assertEquals("raw pubkey len", 32, ourPub.encoded.size)

        val left = ByteArray(32)
        X25519Agreement().apply { init(kp.private) }
            .calculateAgreement(X25519PublicKeyParameters(alicePub, 0), left, 0)
        val right = ByteArray(32)
        X25519Agreement().apply { init(X25519PrivateKeyParameters(alicePriv, 0)) }
            .calculateAgreement(ourPub, right, 0)
        assertArrayEquals("bc ecdh symmetry", left, right)
    }

    private fun ecdh(priv: java.security.PrivateKey, pub: java.security.PublicKey): ByteArray {
        val ka = KeyAgreement.getInstance("X25519")
        ka.init(priv)
        ka.doPhase(pub, true)
        return ka.generateSecret()
    }

    private fun pkcs8X25519(raw: ByteArray): java.security.PrivateKey {
        // CurvePrivateKey: OCTET STRING wrapping raw 32 bytes
        val curveKey = derConstruct(0x04, raw) // 04 20 <32>
        // privateKey field: OCTET STRING wrapping CurvePrivateKey DER
        val privKeyField = derConstruct(0x04, curveKey) // 04 22 <04 20 <32>>
        // AlgorithmIdentifier: SEQUENCE { OID 1.3.101.110 }
        val algId = derSequence(byteArrayOf(0x06, 0x03, 0x2b, 0x65, 0x6e))
        // PrivateKeyInfo SEQUENCE { version(0), algorithm, privateKey }
        val pki = derSequence(byteArrayOf(0x02, 0x01, 0x00) + algId + privKeyField)
        return KeyFactory.getInstance("X25519").generatePrivate(PKCS8EncodedKeySpec(pki))
    }

    private fun x509X25519(raw: ByteArray): java.security.PublicKey {
        val oid = byteArrayOf(0x06, 0x03, 0x2b, 0x65, 0x6e)
        val algId = derSequence(oid)
        val bitString = derConstruct(0x03, byteArrayOf(0x00) + raw)
        val spki = derSequence(algId + bitString)
        return KeyFactory.getInstance("X25519").generatePublic(X509EncodedKeySpec(spki))
    }

    private fun combinedFingerprint(a: ByteArray, b: ByteArray): ByteArray {
        val aHex = hex(a); val bHex = hex(b)
        val combined = if (aHex <= bHex) a + b else b + a
        return MessageDigest.getInstance("SHA-256").digest(combined)
    }

    private fun hkdf(salt: ByteArray, ikm: ByteArray, info: ByteArray, len: Int): ByteArray {
        val prk = Mac.getInstance("HmacSHA256").apply {
            init(SecretKeySpec(salt, "HmacSHA256"))
        }.doFinal(ikm)
        return Mac.getInstance("HmacSHA256").apply {
            init(SecretKeySpec(prk, "HmacSHA256"))
            update(info)
            update(byteArrayOf(0x01))
        }.doFinal().copyOf(len)
    }

    private fun loadVectors(): JSONObject {
        val stream = javaClass.classLoader!!.getResourceAsStream("crypto-vectors.json")
            ?: throw RuntimeException("crypto-vectors.json not found")
        return JSONObject(String(stream.readBytes()))
    }

    private fun base64Encode(b: ByteArray) = Base64.getEncoder().encodeToString(b)
    private fun base64Decode(s: String) = Base64.getDecoder().decode(s)
    private fun decodeHex(s: String) = s.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    private fun derSequence(content: ByteArray) = derConstruct(0x30, content)

    private fun derConstruct(tag: Int, content: ByteArray): ByteArray {
        val len = when {
            content.size < 0x80 -> byteArrayOf(content.size.toByte())
            content.size < 0x100 -> byteArrayOf(0x81.toByte(), content.size.toByte())
            content.size < 0x10000 -> byteArrayOf(0x82.toByte(), (content.size shr 8).toByte(), content.size.toByte())
            else -> throw RuntimeException("content too large")
        }
        return byteArrayOf(tag.toByte()) + len + content
    }
}
