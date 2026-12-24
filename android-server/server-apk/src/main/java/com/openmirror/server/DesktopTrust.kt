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
 * Stored under PREFS_NAME "openmirror_trusted" / KEY "trusted_desktop_pubkey".
 * Comparison uses MessageDigest.isEqual (constant-time).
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
        fun getPermissionsMask(): Int = DEFAULT_PERMISSIONS
        fun setPermissionsMask(mask: Int) {}
    }

    /** True when [peerPubKey] matches the persisted pin; false when absent, empty, or different. */
    fun isTrusted(peerPubKey: ByteArray?): Boolean {
        if (peerPubKey == null || peerPubKey.isEmpty()) return false
        val stored = store.getTrustedPubKey() ?: return false
        return MessageDigest.isEqual(stored, peerPubKey)
    }

    /** Pin [peerPubKey] as the trusted desktop — call ONLY after explicit user confirmation. */
    fun trust(peerPubKey: ByteArray) {
        val replacing = !isTrusted(peerPubKey)
        store.trust(peerPubKey)
        if (replacing) store.setPermissionsMask(DEFAULT_PERMISSIONS)
    }

    /** Remove the pin (forget this desktop). */
    fun forget() {
        store.forget()
        store.setPermissionsMask(DEFAULT_PERMISSIONS)
    }

    /** Persisted feature switches for the pinned desktop (sensitive defaults off). */
    fun permissions(): Int {
        val mask = store.getPermissionsMask()
        return if ((mask and KNOWN_CAPABILITIES.inv()) == 0) mask else DEFAULT_PERMISSIONS
    }

    fun setPermissions(mask: Int) {
        require((mask and KNOWN_CAPABILITIES.inv()) == 0) { "unknown capability in permissions" }
        store.setPermissionsMask(mask)
    }

    /** A trusted peer is allowed inbound for [capability] only if its switch is on. */
    fun allows(peerPubKey: ByteArray?, capability: Int): Boolean =
        isTrusted(peerPubKey) && (permissions() and capability != 0)

    /** SharedPreferences-backed store for the TOFU pin. */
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
            prefs.edit().remove(KEY_TRUSTED_DESKTOP).remove(KEY_PERMISSIONS_MASK).apply()
        }

        override fun getPermissionsMask(): Int =
            prefs.getInt(KEY_PERMISSIONS_MASK, DEFAULT_PERMISSIONS)

        override fun setPermissionsMask(mask: Int) {
            prefs.edit().putInt(KEY_PERMISSIONS_MASK, mask).apply()
        }

        companion object {
            const val PREFS_NAME = "openmirror_trusted"
            const val KEY_TRUSTED_DESKTOP = "trusted_desktop_pubkey"
            const val KEY_PERMISSIONS_MASK = "permissions_mask"
        }
    }

    companion object {
        /** Screen + control stay on for a new desktop; clipboard, notifications,
         *  file transfer and audio are sensitive and default off (#92). */
        const val DEFAULT_PERMISSIONS: Int = CAPABILITY_VIDEO or CAPABILITY_CONTROL
    }
}
