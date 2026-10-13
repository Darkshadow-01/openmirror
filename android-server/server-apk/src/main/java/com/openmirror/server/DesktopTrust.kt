package com.openmirror.server

import android.content.Context
import android.util.Base64
import java.security.MessageDigest

/**
 * Device-side desktop authorization (Wave 0 / P1, council security F1).
 *
 * The desktop's raw X25519 public key captured during the handshake is compared
 * against a single persisted TOFU pin. Control events (touch/key/scroll) are
 * dispatched only when the current peer matches the pin — fail closed, no silent
 * auto-trust. Explicit user confirmation on-device (SAS notification action) is
 * what writes the pin.
 *
 * Mirrors the companion-apk pattern in QuicServer.kt (PREFS_NAME
 * "openmirror_trusted" / KEY "trusted_desktop_pubkey") so both APKs share one
 * trust store per device. Comparison uses MessageDigest.isEqual (constant-time);
 * the companion's contentEquals compare is equivalent in outcome for public keys.
 *
 * [store] is injectable so the authorization decision is pure and JVM-unit-tested
 * (DesktopTrustTest) without an Android Context. This class intentionally makes
 * no android.util.Log calls so it runs under plain JUnit.
 */
class DesktopTrust(private val store: TrustStore) {

    interface TrustStore {
        fun getTrustedPubKey(): ByteArray?
        fun trust(pubKey: ByteArray)
        fun forget()
    }

    /** True when [peerPubKey] matches the persisted pin; false when absent, empty, or different. */
    fun isTrusted(peerPubKey: ByteArray?): Boolean {
        if (peerPubKey == null || peerPubKey.isEmpty()) return false
        val stored = store.getTrustedPubKey() ?: return false
        return MessageDigest.isEqual(stored, peerPubKey)
    }

    /** Pin [peerPubKey] as the trusted desktop — call ONLY after explicit user confirmation. */
    fun trust(peerPubKey: ByteArray) {
        store.trust(peerPubKey)
    }

    /** Remove the pin (forget this desktop). */
    fun forget() {
        store.forget()
    }

    /** SharedPreferences-backed store — same on-disk format as companion-apk. */
    class PrefsTrustStore(context: Context) : TrustStore {
        private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

        override fun getTrustedPubKey(): ByteArray? {
            val stored = prefs.getString(KEY_TRUSTED_DESKTOP, null) ?: return null
            return Base64.decode(stored, Base64.NO_WRAP)
        }

        override fun trust(pubKey: ByteArray) {
            prefs.edit()
                .putString(KEY_TRUSTED_DESKTOP, Base64.encodeToString(pubKey, Base64.NO_WRAP))
                .apply()
        }

        override fun forget() {
            prefs.edit().remove(KEY_TRUSTED_DESKTOP).apply()
        }

        companion object {
            // Shared with companion-apk (QuicServer.kt companion object).
            const val PREFS_NAME = "openmirror_trusted"
            const val KEY_TRUSTED_DESKTOP = "trusted_desktop_pubkey"
        }
    }
}
