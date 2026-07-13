package com.openmirror.companion

import android.os.Build
import android.security.KeyPairGeneratorSpec
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import java.math.BigInteger
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.PublicKey
import java.security.spec.ECGenParameterSpec
import java.util.Calendar
import javax.security.auth.x500.X500Principal

/**
 * Manages EC P-256 keypair persistence in Android Keystore.
 *
 * On API 23+ (Android 6.0), the keypair is hardware-backed (TEE/StrongBox)
 * and survives app restarts. On API 21-22, falls back to ephemeral generation
 * with a warning log.
 */
object KeyStoreHelper {
    private const val TAG = "KeyStoreHelper"
    private const val KEY_ALIAS = "openmirror-companion-key"
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"

    /**
     * Load existing keypair from Keystore, or generate a new one and store it.
     * Returns null on API 21-22 (caller should generate ephemeral).
     */
    fun loadOrGenerate(): KeyPair? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) {
            Log.w(TAG, "API ${Build.VERSION.SDK_INT} < 23: Keystore persistence unavailable, using ephemeral key")
            return null
        }

        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

        // Try loading existing keypair
        val existing = loadFromKeystore(keyStore)
        if (existing != null) {
            Log.i(TAG, "Loaded persisted keypair from Keystore")
            return existing
        }

        // Generate and store new keypair
        Log.i(TAG, "Generating new keypair and storing in Keystore")
        return generateAndStore(keyStore)
    }

    private fun loadFromKeystore(keyStore: KeyStore): KeyPair? {
        return try {
            val entry = keyStore.getEntry(KEY_ALIAS, null) as? KeyStore.PrivateKeyEntry ?: return null
            val publicKey = entry.certificate.publicKey
            val privateKey = entry.privateKey
            KeyPair(publicKey, privateKey)
        } catch (e: Exception) {
            Log.w(TAG, "Failed to load key from Keystore: ${e.message}")
            null
        }
    }

    private fun generateAndStore(keyStore: KeyStore): KeyPair? {
        return try {
            val kpg = KeyPairGenerator.getInstance(
                KeyProperties.KEY_ALGORITHM_EC,
                ANDROID_KEYSTORE
            )
            val spec = KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_SIGN or KeyProperties.PURPOSE_VERIFY
            )
                .setDigests(KeyProperties.DIGEST_SHA256)
                .setSignaturePaddings(KeyProperties.SIGNATURE_PADDING_RSA_PKCS1)
                .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                .setUserAuthenticationRequired(false)
                .build()

            kpg.initialize(spec)
            val keyPair = kpg.generateKeyPair()
            Log.i(TAG, "Generated and stored new keypair in Keystore")
            keyPair
        } catch (e: Exception) {
            Log.e(TAG, "Failed to generate keypair in Keystore: ${e.message}")
            null
        }
    }

    /**
     * Delete the keypair from Keystore. Used for development/testing.
     */
    fun delete(): Boolean {
        return try {
            val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            keyStore.deleteEntry(KEY_ALIAS)
            Log.i(TAG, "Deleted keypair from Keystore")
            true
        } catch (e: Exception) {
            Log.e(TAG, "Failed to delete key from Keystore: ${e.message}")
            false
        }
    }
}
