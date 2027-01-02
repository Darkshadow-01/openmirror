package com.openmirror.app

import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.KeyPair
import com.openmirror.protocol.TrustedPeer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.IOException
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
    fun failedAddAndRemoveLeaveMemoryAndDiskConsistent() {
        val dir = Files.createTempDirectory("openmirror-trust-failure").toFile()
        val file = java.io.File(dir, "trust.json")
        val first = TrustedPeer(KeyPair.generate().public, "Office Desktop", null, 1)
        val second = TrustedPeer(KeyPair.generate().public, "Home Desktop", null, 2)
        val store = FileTrustStore(file)
        store.add(first)

        val tmp = java.io.File(dir, "trust.json.tmp").apply { mkdirs() }
        java.io.File(tmp, "blocker").writeText("stale")

        assertThrows(IOException::class.java) { store.add(second) }
        assertNull(store.get(second.publicKey))
        assertEquals(listOf(first), store.list())
        assertEquals(listOf(first), FileTrustStore(file).list())

        assertThrows(IOException::class.java) { store.remove(first.publicKey) }
        assertEquals(first, store.get(first.publicKey))
        assertEquals(listOf(first), store.list())
        assertEquals(listOf(first), FileTrustStore(file).list())

        tmp.deleteRecursively()
        assertTrue(store.remove(first.publicKey))
        assertTrue(store.list().isEmpty())
        assertTrue(FileTrustStore(file).list().isEmpty())
        dir.deleteRecursively()
    }

    @Test
    fun malformedOrUnsupportedTrustFileFailsLoudlyWithoutOverwriting() {
        val dir = Files.createTempDirectory("openmirror-trust-corrupt").toFile()
        val key = java.util.Base64.getUrlEncoder().withoutPadding()
            .encodeToString(KeyPair.generate().public.bytes)
        val cases = listOf(
            "{not json}",
            """{"version":2,"peers":[]}""",
            """{"version":"1","peers":[]}""",
            """{"version":1,"peers":null}""",
            """{"peers":[]}""",
            """{"version":1,"peers":[{"public_key":"bad"}]}""",
            """{"version":1,"peers":[{"public_key":"$key","name":"Phone"}]}""",
            """{"version":1,"peers":[{"public_key":"$key","paired_at":1}]}""",
            """{"version":1,"peers":[{"public_key":"$key","name":"Phone","paired_at":-1}]}""",
            """{"version":1,"peers":[{"public_key":"$key","name":"Phone","paired_at":"1"}]}""",
            """{"version":1,"peers":[{"public_key":"$key","name":"Phone","endpoint":{"address":"host","port":"1"},"paired_at":1}]}""",
            """{"version":1,"peers":[{"public_key":"$key","name":"Phone","endpoint":{"address":"host","port":70000},"paired_at":1}]}""",
            """{"version":1,"peers":[{"public_key":"$key","name":"Phone","endpoint":"bad","paired_at":1}]}""",
        )
        for (content in cases) {
            val file = java.io.File(dir, "trust.json")
            file.writeText(content)
            assertThrows(IOException::class.java) { FileTrustStore(file) }
            assertEquals(content, file.readText())
        }
        dir.deleteRecursively()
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
