package com.openmirror.app

import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.KeyPair
import com.openmirror.protocol.TrustedPeer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files
import java.nio.file.attribute.PosixFilePermissions

class FileTrustStoreTest {
    @Test
    fun persistsTrustedHostsWithoutPrivateKeys() {
        val dir = Files.createTempDirectory("openmirror-trust").toFile()
        val file = java.io.File(dir, "trust.json")
        val hostKey = KeyPair.generate().public
        val secondKey = KeyPair.generate().public
        val first = TrustedPeer(hostKey, "Office Desktop", Endpoint("192.168.1.20", 47654), 100)
        val second = TrustedPeer(secondKey, "Home Desktop", null, 200)

        val store = FileTrustStore(file)
        store.add(first)
        store.add(second)

        val raw = file.readText()
        assertTrue(raw.contains("public_key"))
        assertFalse(raw.contains("private"))
        assertTrue(raw.contains("192.168.1.20"))

        val reloaded = FileTrustStore(file)
        assertEquals(2, reloaded.list().size)
        assertEquals(first, reloaded.get(hostKey))
        assertEquals(second, reloaded.get(secondKey))

        assertTrue(reloaded.remove(hostKey))
        assertNull(reloaded.get(hostKey))
        assertFalse(reloaded.remove(hostKey))
        assertEquals(listOf(second), FileTrustStore(file).list())

        val emptyFile = java.io.File(dir, "empty-trust.json")
        assertEquals(emptyList<TrustedPeer>(), FileTrustStore(emptyFile).list())
    }

    @Test
    fun createsPrivateTempBeforeAtomicRenameAndRestrictsStaleTemp() {
        val dir = Files.createTempDirectory("openmirror-trust-perms").toFile()
        val file = java.io.File(dir, "trust.json")
        val stale = java.io.File(dir, "trust.json.tmp")
        stale.writeText("stale")
        // Simulate broad permissions left by an older version/crash.
        runCatching {
            Files.setPosixFilePermissions(
                stale.toPath(),
                PosixFilePermissions.fromString("rw-r--r--"),
            )
        }

        val store = FileTrustStore(file)
        store.add(TrustedPeer(KeyPair.generate().public, "Office Desktop", null, 1))

        assertFalse(stale.exists())
        val perms = Files.getPosixFilePermissions(file.toPath())
        assertEquals(PosixFilePermissions.fromString("rw-------"), perms)
    }
}
