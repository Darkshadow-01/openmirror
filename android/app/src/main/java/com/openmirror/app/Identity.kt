package com.openmirror.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import com.openmirror.protocol.KeyPair
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

interface IdentityStore {
    fun loadPrivateKey(): ByteArray?
    fun savePrivateKey(privateKey: ByteArray)
}

class IdentityManager(private val store: IdentityStore) {
    private var cached: KeyPair? = null

    @Synchronized
    fun loadOrCreate(): KeyPair {
        cached?.let { return it }
        val existing = store.loadPrivateKey()
        val keyPair = if (existing != null) {
            KeyPair.fromPrivateBytes(existing)
        } else {
            KeyPair.generate().also { store.savePrivateKey(it.privateBytes()) }
        }
        cached = keyPair
        return keyPair
    }
}

// Wraps the Companion identity private key with a non-exportable Android Keystore AES-GCM key.
// Only the wrapped blob lives in app-private SharedPreferences.
class KeystoreIdentityStore(context: Context) : IdentityStore {
    private val prefs = context.applicationContext
        .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

    override fun loadPrivateKey(): ByteArray? {
        val wrapped = prefs.getString(KEY_PRIVATE, null) ?: return null
        return try {
            val raw = Base64.getDecoder().decode(wrapped)
            if (raw.size <= IV_LEN) return null
            val iv = raw.copyOfRange(0, IV_LEN)
            val ciphertext = raw.copyOfRange(IV_LEN, raw.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, wrappingKey(), GCMParameterSpec(TAG_BITS, iv))
            cipher.doFinal(ciphertext)
        } catch (_: Exception) {
            null
        }
    }

    override fun savePrivateKey(privateKey: ByteArray) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, wrappingKey())
        val ciphertext = cipher.doFinal(privateKey)
        val wrapped = Base64.getEncoder().encodeToString(cipher.iv + ciphertext)
        prefs.edit().putString(KEY_PRIVATE, wrapped).commit()
    }

    private fun wrappingKey(): SecretKey {
        (keyStore.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val PREFS_NAME = "openmirror_identity"
        const val KEY_PRIVATE = "wrapped_private_key"
        const val KEY_ALIAS = "openmirror.identity.wrap"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_LEN = 12
        const val TAG_BITS = 128
    }
}
