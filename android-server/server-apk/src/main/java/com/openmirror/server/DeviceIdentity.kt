package com.openmirror.server

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Stable X25519 device identity.
 *
 * The private seed is generated once, wrapped by a non-exportable
 * AndroidKeyStore AES-256-GCM key, and persisted as ciphertext in app-private
 * SharedPreferences. The public half is both the handshake identity and the
 * advertised discovery fingerprint, so a desktop pin survives restarts.
 *
 * A stored-but-unreadable key never triggers silent regeneration: callers get
 * [RotationRequired] until [rotate] is invoked explicitly.
 */
internal class DeviceIdentity(private val store: Store) {
    constructor(context: Context) : this(AndroidKeystoreStore(context))

    enum class RotationReason { NONE, FIRST_PROVISION, LEGACY_SEED_MIGRATION, EXPLICIT }

    data class Snapshot(
        val publicKey: ByteArray,
        val generation: Int,
        val rotationReason: RotationReason,
    )

    class RotationRequired(val generation: Int, message: String) : IllegalStateException(message)

    private data class Loaded(
        val privateKey: X25519PrivateKeyParameters,
        val publicKey: ByteArray,
        val generation: Int,
        val rotationReason: RotationReason,
    )

    @Volatile
    private var cached: Loaded? = null

    @Synchronized
    fun snapshot(): Snapshot {
        val loaded = load()
        return Snapshot(loaded.publicKey.copyOf(), loaded.generation, loaded.rotationReason)
    }

    fun publicKey(): ByteArray = snapshot().publicKey

    fun fingerprintHex(): String = discoveryFingerprint(publicKey())

    fun agree(peerPublicKey: ByteArray): ByteArray {
        require(peerPublicKey.size == 32) { "X25519 public key must be 32 bytes" }
        val agreement = X25519Agreement()
        agreement.init(load().privateKey)
        val secret = ByteArray(32)
        agreement.calculateAgreement(X25519PublicKeyParameters(peerPublicKey, 0), secret, 0)
        return secret
    }

    @Synchronized
    fun rotate(): Snapshot {
        val previousGeneration = try {
            store.read()?.generation
        } catch (_: Exception) {
            null
        }
        val loaded = provision((previousGeneration ?: 0) + 1, RotationReason.EXPLICIT)
        cached = loaded
        return Snapshot(loaded.publicKey.copyOf(), loaded.generation, loaded.rotationReason)
    }

    @Synchronized
    private fun load(): Loaded {
        cached?.let { return it }
        val stored = try {
            store.read()
        } catch (_: Exception) {
            throw RotationRequired(0, "device identity storage is corrupt; explicit rotation required")
        }
        if (stored != null) {
            val seed = store.decrypt(stored.encrypted)
                ?: throw RotationRequired(
                    stored.generation,
                    "device identity key is unreadable; explicit rotation required",
                )
            if (seed.size != 32) {
                seed.fill(0)
                throw RotationRequired(
                    stored.generation,
                    "device identity key is invalid; explicit rotation required",
                )
            }
            return loadedFromSeed(seed, stored.generation, RotationReason.NONE).also { cached = it }
        }
        val legacySeed = try {
            store.readLegacySeed()
        } catch (_: Exception) {
            null
        }
        val hasLegacySeed = legacySeed != null
        legacySeed?.fill(0)
        val reason = if (hasLegacySeed) {
            RotationReason.LEGACY_SEED_MIGRATION
        } else {
            RotationReason.FIRST_PROVISION
        }
        return provision(1, reason).also { cached = it }
    }

    private fun provision(generation: Int, reason: RotationReason): Loaded {
        val seed = ByteArray(32)
        SecureRandom().nextBytes(seed)
        val encrypted = store.encrypt(seed)
        store.write(StoredIdentity(encrypted, generation))
        store.clearLegacySeed()
        return loadedFromSeed(seed, generation, reason)
    }

    private fun loadedFromSeed(seed: ByteArray, generation: Int, reason: RotationReason): Loaded {
        val privateKey = X25519PrivateKeyParameters(seed.copyOf(), 0)
        val publicKey = privateKey.generatePublicKey().encoded
        seed.fill(0)
        return Loaded(privateKey, publicKey, generation, reason)
    }

    data class EncryptedIdentity(val iv: ByteArray, val ciphertext: ByteArray)

    data class StoredIdentity(val encrypted: EncryptedIdentity, val generation: Int)

    interface Store {
        fun read(): StoredIdentity?
        fun write(stored: StoredIdentity)
        fun encrypt(seed: ByteArray): EncryptedIdentity
        fun decrypt(encrypted: EncryptedIdentity): ByteArray?
        fun readLegacySeed(): ByteArray?
        fun clearLegacySeed()
    }

    private class AndroidKeystoreStore(context: Context) : Store {
        private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        private val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

        override fun read(): StoredIdentity? {
            val iv = prefs.getString(KEY_IV, null)
            val ciphertext = prefs.getString(KEY_CIPHERTEXT, null)
            val generation = prefs.getInt(KEY_GENERATION, 0)
            if (iv == null && ciphertext == null && generation == 0) return null
            check(iv != null && ciphertext != null && generation > 0) {
                "partial identity record"
            }
            return StoredIdentity(
                EncryptedIdentity(
                    Base64.decode(iv, Base64.NO_WRAP),
                    Base64.decode(ciphertext, Base64.NO_WRAP),
                ),
                generation,
            )
        }

        override fun write(stored: StoredIdentity) {
            check(
                prefs.edit()
                    .putString(KEY_IV, Base64.encodeToString(stored.encrypted.iv, Base64.NO_WRAP))
                    .putString(
                        KEY_CIPHERTEXT,
                        Base64.encodeToString(stored.encrypted.ciphertext, Base64.NO_WRAP),
                    )
                    .putInt(KEY_GENERATION, stored.generation)
                    .remove(KEY_LEGACY_SEED)
                    .commit()
            ) { "failed to persist device identity" }
        }

        override fun encrypt(seed: ByteArray): EncryptedIdentity {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, wrappingKey())
            return EncryptedIdentity(cipher.iv, cipher.doFinal(seed))
        }

        override fun decrypt(encrypted: EncryptedIdentity): ByteArray? = try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, wrappingKey(), GCMParameterSpec(128, encrypted.iv))
            cipher.doFinal(encrypted.ciphertext)
        } catch (_: Exception) {
            null
        }

        override fun readLegacySeed(): ByteArray? =
            prefs.getString(KEY_LEGACY_SEED, null)?.let { Base64.decode(it, Base64.NO_WRAP) }

        override fun clearLegacySeed() {
            if (prefs.contains(KEY_LEGACY_SEED)) {
                prefs.edit().remove(KEY_LEGACY_SEED).commit()
            }
        }

        @Synchronized
        private fun wrappingKey(): SecretKey {
            (keyStore.getKey(WRAP_ALIAS, null) as? SecretKey)?.let { return it }
            val generator = KeyGenerator.getInstance(
                KeyProperties.KEY_ALGORITHM_AES,
                ANDROID_KEYSTORE,
            )
            generator.init(
                KeyGenParameterSpec.Builder(
                    WRAP_ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                )
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
            )
            return generator.generateKey()
        }

        companion object {
            private const val ANDROID_KEYSTORE = "AndroidKeyStore"
            private const val WRAP_ALIAS = "openmirror_device_identity_wrap"
            private const val TRANSFORMATION = "AES/GCM/NoPadding"
            private const val PREFS_NAME = "openmirror_identity"
            private const val KEY_IV = "identity_iv"
            private const val KEY_CIPHERTEXT = "identity_wrapped"
            private const val KEY_GENERATION = "identity_generation"
            private const val KEY_LEGACY_SEED = "discovery_seed"
        }
    }
}
