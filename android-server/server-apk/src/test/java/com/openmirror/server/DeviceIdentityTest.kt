package com.openmirror.server

import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.params.X25519KeyGenerationParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.security.SecureRandom

/**
 * P0-1: the Android X25519 identity is stable across process restarts so a
 * desktop pin still matches on reconnect, and rotation never happens silently.
 */
class DeviceIdentityTest {

    private class MemoryStore : DeviceIdentity.Store {
        private var stored: DeviceIdentity.StoredIdentity? = null
        private var legacySeed: ByteArray? = null
        var writeCount = 0
        var failDecrypt = false

        override fun read(): DeviceIdentity.StoredIdentity? = stored?.let { copy(it) }

        override fun write(stored: DeviceIdentity.StoredIdentity) {
            writeCount++
            this.stored = copy(stored)
        }

        override fun encrypt(seed: ByteArray): DeviceIdentity.EncryptedIdentity =
            DeviceIdentity.EncryptedIdentity(
                iv = ByteArray(12) { 7 },
                ciphertext = seed.copyOf(),
            )

        override fun decrypt(encrypted: DeviceIdentity.EncryptedIdentity): ByteArray? =
            if (failDecrypt) null else encrypted.ciphertext.copyOf()

        override fun readLegacySeed(): ByteArray? = legacySeed?.copyOf()

        override fun clearLegacySeed() {
            legacySeed = null
        }

        fun installLegacySeed(seed: ByteArray) {
            legacySeed = seed.copyOf()
        }

        private fun copy(stored: DeviceIdentity.StoredIdentity) = DeviceIdentity.StoredIdentity(
            DeviceIdentity.EncryptedIdentity(
                stored.encrypted.iv.copyOf(),
                stored.encrypted.ciphertext.copyOf(),
            ),
            stored.generation,
        )
    }

    private fun freshDesktopPublicKey(): ByteArray {
        val generator = X25519KeyPairGenerator()
        generator.init(X25519KeyGenerationParameters(SecureRandom()))
        return (generator.generateKeyPair().public as X25519PublicKeyParameters).encoded
    }

    @Test
    fun pinnedIdentitySurvivesRestartAndReconnect() {
        val store = MemoryStore()
        val first = DeviceIdentity(store)
        val pinnedPublicKey = first.publicKey()
        val pinnedFingerprint = first.fingerprintHex()
        val desktopPublicKey = freshDesktopPublicKey()
        val expectedSecret = first.agree(desktopPublicKey)

        assertTrue(isDiscoveryFingerprint(pinnedFingerprint))
        assertEquals(discoveryFingerprint(pinnedPublicKey), pinnedFingerprint)
        assertEquals(DeviceIdentity.RotationReason.FIRST_PROVISION, first.snapshot().rotationReason)
        assertEquals(1, first.snapshot().generation)

        // New instance + same persisted backend = process restart.
        val restarted = DeviceIdentity(store)
        assertArrayEquals(pinnedPublicKey, restarted.publicKey())
        assertEquals(pinnedFingerprint, restarted.fingerprintHex())
        assertArrayEquals(expectedSecret, restarted.agree(desktopPublicKey))
        assertEquals(1, restarted.snapshot().generation)
        assertEquals(DeviceIdentity.RotationReason.NONE, restarted.snapshot().rotationReason)
        assertEquals(1, store.writeCount)
    }

    @Test
    fun unreadableIdentityFailsClosedUntilExplicitRotation() {
        val store = MemoryStore()
        val first = DeviceIdentity(store)
        val originalPublicKey = first.publicKey()
        store.failDecrypt = true

        val restarted = DeviceIdentity(store)
        val error = try {
            restarted.publicKey()
            null
        } catch (e: DeviceIdentity.RotationRequired) {
            e
        }
        assertNotNull("unreadable key must not silently regenerate", error)
        assertEquals(1, error!!.generation)
        assertEquals("failed load must not write a replacement", 1, store.writeCount)

        store.failDecrypt = false
        assertArrayEquals(originalPublicKey, DeviceIdentity(store).publicKey())
    }

    @Test
    fun explicitRotationReplacesKeyAndPersistsGeneration() {
        val store = MemoryStore()
        val first = DeviceIdentity(store)
        val oldPublicKey = first.publicKey()
        val oldFingerprint = first.fingerprintHex()

        val rotated = first.rotate()
        assertFalse(rotated.publicKey.contentEquals(oldPublicKey))
        assertFalse(first.fingerprintHex() == oldFingerprint)
        assertEquals(2, rotated.generation)
        assertEquals(DeviceIdentity.RotationReason.EXPLICIT, rotated.rotationReason)

        val restarted = DeviceIdentity(store)
        assertArrayEquals(rotated.publicKey, restarted.publicKey())
        assertEquals(2, restarted.snapshot().generation)
        assertEquals(DeviceIdentity.RotationReason.NONE, restarted.snapshot().rotationReason)
        assertEquals(2, store.writeCount)
    }

    @Test
    fun legacyDiscoverySeedIsMigratedOnceThenStable() {
        val store = MemoryStore()
        store.installLegacySeed(ByteArray(32) { 3 })
        val migrated = DeviceIdentity(store)
        val snapshot = migrated.snapshot()
        assertEquals(DeviceIdentity.RotationReason.LEGACY_SEED_MIGRATION, snapshot.rotationReason)
        assertEquals(1, snapshot.generation)
        assertNull(store.readLegacySeed())

        val restarted = DeviceIdentity(store)
        assertArrayEquals(snapshot.publicKey, restarted.publicKey())
        assertEquals(DeviceIdentity.RotationReason.NONE, restarted.snapshot().rotationReason)
    }

    @Test
    fun serversUsePersistentIdentityInsteadOfPerHandshakeGeneration() {
        val socket = serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")
        val lan = serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
        val mirror = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")

        for (source in listOf(socket, lan)) {
            assertFalse(source.contains("X25519KeyPairGenerator"))
            assertTrue(source.contains("private val identity: DeviceIdentity?"))
        }
        assertTrue(socket.contains("deviceIdentity.publicKey()"))
        assertTrue(socket.contains("deviceIdentity.agree(peerRawPubKey)"))
        assertTrue(lan.contains("deviceIdentity.publicKey()"))
        assertTrue(lan.contains("deviceIdentity.agree(peerPub)"))
        assertTrue(mirror.contains("deviceFingerprint = deviceIdentity.fingerprintHex()"))
        assertEquals(2, "identity = deviceIdentity".toRegex().findAll(mirror).count())
    }
}
