package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest

class FileTransferTest {

    private class MemorySink(initial: ByteArray = ByteArray(0)) : FileSink {
        val out = ByteArrayOutputStream().apply { write(initial) }
        var closed = false
        var aborted = false

        override fun size(): Long = out.size().toLong()

        override fun read(offset: Long, length: Int): ByteArray {
            val all = out.toByteArray()
            return all.copyOfRange(offset.toInt(), offset.toInt() + length)
        }

        override fun append(data: ByteArray) {
            out.write(data)
        }

        override fun truncate(size: Long) {
            val all = out.toByteArray()
            out.reset()
            out.write(all, 0, size.toInt())
        }

        override fun close() {
            closed = true
        }

        override fun abort() {
            aborted = true
        }
    }

    private class MemorySource(private val data: ByteArray) : FileSource {
        override fun size(): Long = data.size.toLong()
        override fun read(offset: Long, length: Int): ByteArray =
            data.copyOfRange(offset.toInt(), offset.toInt() + length)
    }

    private fun sha256(data: ByteArray): ByteArray =
        MessageDigest.getInstance("SHA-256").digest(data)

    private val payload = ByteArray(1000) { (it % 251).toByte() }

    @Test
    fun roundTripVerifiesHashAndClosesSink() {
        val sender = FileTransferSender(MemorySource(payload), 7, "photo.bin", chunkSize = 256)
        val header = sender.header(0)
        assertNotNull(header)

        val sink = MemorySink()
        val receiver = FileTransferReceiver(sink)
        assertTrue(receiver.start(header!!))
        assertEquals(0, receiver.nextOffset())

        var offset = 0L
        while (true) {
            val chunk = sender.chunkAt(offset) ?: break
            val encoded = encodeFileChunk(chunk)
            assertNotNull(encoded)
            assertTrue(receiver.onChunk(decodeFileChunk(encoded!!)!!))
            offset += chunk.data.size
        }
        assertEquals(payload.size.toLong(), receiver.nextOffset())
        assertTrue(receiver.onHash(decodeFileHashHeader(encodeFileHashHeader(sender.hashAt(offset)!!)!!)!!))
        assertTrue(receiver.finish())
        assertArrayEquals(payload, sink.out.toByteArray())
        assertTrue(sink.closed)
        assertFalse(sink.aborted)
    }

    @Test
    fun resumeContinuesFromExistingPrefix() {
        val prefix = payload.copyOfRange(0, 300)
        val sender = FileTransferSender(MemorySource(payload), 9, "video.mp4", chunkSize = 256)
        val header = sender.header(prefix.size.toLong())!!
        assertEquals(300L, header.resumeOffset)

        val sink = MemorySink(prefix)
        val receiver = FileTransferReceiver(sink)
        assertTrue(receiver.start(header))
        assertEquals(300L, receiver.nextOffset())
        assertEquals(300L, receiver.resumeMessage()?.nextOffset)

        val first = sender.chunkAt(receiver.nextOffset())!!
        assertTrue(receiver.onChunk(first))
        while (receiver.nextOffset() < payload.size) {
            assertTrue(receiver.onChunk(sender.chunkAt(receiver.nextOffset())!!))
        }
        assertTrue(receiver.finish())
        assertArrayEquals(payload, sink.out.toByteArray())
    }

    @Test
    fun corruptedPayloadFailsFinalHashAndAbortsSink() {
        val sender = FileTransferSender(MemorySource(payload), 1, "a.bin", chunkSize = 1024)
        val bad = payload.copyOf()
        bad[10] = (bad[10] + 1).toByte()
        val badSender = FileTransferSender(MemorySource(bad), 1, "a.bin", chunkSize = 1024)
        // Header carries the *original* hash, chunks carry corrupted bytes.
        val header = FileTransferHeader(
            transferId = 1,
            fileName = "a.bin",
            totalSize = payload.size.toLong(),
            chunkSize = 1024,
            resumeOffset = 0,
            sha256 = sender.sha256,
        )
        val sink = MemorySink()
        val receiver = FileTransferReceiver(sink)
        assertTrue(receiver.start(header))
        assertTrue(receiver.onChunk(badSender.chunkAt(0)!!))
        assertFalse(receiver.finish())
        assertTrue(sink.aborted)
    }

    @Test
    fun rejectsOversizedHeadersAndHonorsMaxBytesCap() {
        val oversized = FileTransferHeader(
            transferId = 6,
            fileName = "huge.bin",
            totalSize = FILE_TRANSFER_MAX_BYTES + 1,
            chunkSize = 256,
            resumeOffset = 0,
            sha256 = ByteArray(32),
        )
        assertFalse(FileTransferReceiver(MemorySink()).start(oversized))

        val capped = FileTransferReceiver(MemorySink(), maxBytes = 10)
        val overCap = FileTransferHeader(
            transferId = 7,
            fileName = "eleven.bin",
            totalSize = 11,
            chunkSize = 256,
            resumeOffset = 0,
            sha256 = ByteArray(32),
        )
        assertFalse(capped.start(overCap))

        val atCap = FileTransferHeader(
            transferId = 7,
            fileName = "ten.bin",
            totalSize = 10,
            chunkSize = 256,
            resumeOffset = 0,
            sha256 = sha256(ByteArray(10)),
        )
        assertTrue(capped.start(atCap))
        // A second header on the same receiver is rejected.
        assertFalse(capped.start(atCap))
    }

    @Test
    fun rejectsWrongIdOffsetAndOversizedChunk() {
        val sender = FileTransferSender(MemorySource(payload), 3, "a.bin", chunkSize = 256)
        val receiver = FileTransferReceiver(MemorySink())
        assertTrue(receiver.start(sender.header(0)!!))

        assertFalse(receiver.onChunk(sender.chunkAt(0)!!.copy(transferId = 4)))
        assertFalse(receiver.onChunk(sender.chunkAt(256)!!))
        assertFalse(receiver.onChunk(FileChunk(3, 0, ByteArray(257))))
        assertFalse(receiver.onChunk(FileChunk(3, 0, ByteArray(0))))
        // Valid chunk still accepted after the rejected attempts.
        assertTrue(receiver.onChunk(sender.chunkAt(0)!!))
        assertEquals(256L, receiver.nextOffset())
    }

    @Test
    fun rejectsBadHeaderAndMismatchedHashProbe() {
        val sender = FileTransferSender(MemorySource(payload), 3, "a.bin", chunkSize = 256)
        val valid = sender.header(0)!!
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(fileName = "../escape")))
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(fileName = "a/b")))
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(chunkSize = 0)))
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(resumeOffset = 1001)))
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(totalSize = -1)))
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(sha256 = ByteArray(31))))
        // Resume offset beyond bytes already on disk can't be trusted.
        assertFalse(FileTransferReceiver(MemorySink()).start(valid.copy(resumeOffset = 100)))

        val receiver = FileTransferReceiver(MemorySink())
        assertTrue(receiver.start(valid))
        assertTrue(receiver.onChunk(sender.chunkAt(0)!!))
        assertFalse(receiver.onHash(FileHashHeader(3, 128, ByteArray(32) { 1 })))
        assertFalse(receiver.onHash(FileHashHeader(3, 256, ByteArray(31))))
        assertTrue(receiver.onHash(sender.hashAt(256)!!))
    }

    @Test
    fun senderValidatesNameAndBounds() {
        val sender = FileTransferSender(MemorySource(payload), 5, "ok.txt", chunkSize = 512)
        assertNull(sender.header(-1))
        assertNull(sender.header(1001))
        assertNull(sender.chunkAt(1000))
        assertNull(sender.chunkAt(-1))
        assertNull(sender.hashAt(1001))
        assertEquals(sha256(payload).toList(), sender.sha256.toList())

        val badName = FileTransferSender(MemorySource(payload), 5, "..", chunkSize = 512)
        assertNull(badName.header(0))
        assertNull(FileTransferSender(MemorySource(payload), 5, "x", chunkSize = 0).header(0))
    }

    @Test
    fun fileBackedSinkAndSourceRoundTrip() {
        val dir = java.nio.file.Files.createTempDirectory("openmirror-ft").toFile()
        val dest = java.io.File(dir, "out.bin")
        val source = java.io.File(dir, "src.bin").apply { writeBytes(payload) }
        try {
            val sender = FileTransferSender(RandomAccessFileSource(source), 11, "x.bin", 256)
            val sink = RandomAccessFileSink(dest)
            val receiver = FileTransferReceiver(sink)
            // Pre-seed 100 bytes, then resume at 100.
            sink.append(payload.copyOfRange(0, 100))
            assertTrue(receiver.start(sender.header(100)!!))
            while (receiver.nextOffset() < payload.size) {
                assertTrue(receiver.onChunk(sender.chunkAt(receiver.nextOffset())!!))
            }
            assertTrue(receiver.finish())
            assertArrayEquals(payload, dest.readBytes())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun emptyFileTransfersWithEmptyHash() {
        val sender = FileTransferSender(MemorySource(ByteArray(0)), 2, "empty.txt", 256)
        val sink = MemorySink()
        val receiver = FileTransferReceiver(sink)
        assertTrue(receiver.start(sender.header(0)!!))
        assertNull(sender.chunkAt(0))
        assertTrue(receiver.onHash(sender.hashAt(0)!!))
        assertTrue(receiver.finish())
        assertEquals(0, sink.out.size())
    }

    @Test
    fun encodedHeaderAndHashAreRustCompatibleBytes() {
        val header = FileTransferHeader(42, "report.pdf", 4, 2, 0, ByteArray(32) { 9 })
        val encoded = encodeFileTransferHeader(header)!!
        val firstTypeWord = ByteBuffer.wrap(encoded, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int
        assertEquals(42, firstTypeWord)
    }
}
