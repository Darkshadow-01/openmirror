package com.openmirror.server

import android.content.Context
import android.util.Base64
import java.security.SecureRandom

/**
 * Stable per-install discovery fingerprint (16 hex chars), stored as a random
 * 32-byte seed in app-private SharedPreferences. The seed is never a key and
 * never authenticates anything: the X25519 handshake + SAS stay the trust
 * root. Swapping this for the device's X25519 identity-key fingerprint is
 * pending the identity-key storage work (see PHASE_2_LAN_PROTOCOL §3.2).
 */
internal class DeviceIdentity(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun fingerprintHex(): String {
        val stored = prefs.getString(KEY_SEED, null) ?: run {
            val seed = ByteArray(32)
            SecureRandom().nextBytes(seed)
            val encoded = Base64.encodeToString(seed, Base64.NO_WRAP)
            prefs.edit().putString(KEY_SEED, encoded).apply()
            encoded
        }
        return discoveryFingerprint(Base64.decode(stored, Base64.NO_WRAP))
    }

    companion object {
        const val PREFS_NAME = "openmirror_identity"
        const val KEY_SEED = "discovery_seed"
    }
}
