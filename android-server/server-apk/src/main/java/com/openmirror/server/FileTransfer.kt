package com.openmirror.server

import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest

/**
 * Phase 2e resumable, SHA-256-verified file transfer (PHASE_2 §3, stream 6).
 *
 * Pure JVM state machines over an append-only sink/source so resume, chunk
 * ordering and hash verification are unit-tested without a device. The QUIC
 * adapter only moves the encoded frames ([FileTransferReceiver] /
 * [FileTransferSender] never touch the wire).
 *
 * Layout is the Phase 2a bincode message set: header `0x09`, chunk `0x0A`,
 * resume `0x0B`, hash `0x0C` (see WireProtocol.kt).
 */

/** Maximum accepted file size (sanity cap; the wire allows u64). */
internal const val FILE_TRANSFER_MAX_BYTES: Long = 16L * 1024 * 1024 * 1024

internal interface FileSink {
    fun size(): Long
    fun read(offset: Long, length: Int): ByteArray
    fun append(data: ByteArray)
    fun truncate(size: Long)
    fun close()
    fun abort()
}

internal interface FileSource {
    fun size(): Long
    fun read(offset: Long, length: Int): ByteArray
}

/**
 * Receives one transfer. Call [start] with the header, then [onChunk] per
 * chunk, optionally [onHash] to verify the sender's prefix digest, and
 * [finish] after the last byte.
 */
internal class FileTransferReceiver(
    private val sink: FileSink,
    private val maxBytes: Long = FILE_TRANSFER_MAX_BYTES,
) {
    private var header: FileTransferHeader? = null
    private var received: Long = 0
    private var digest: MessageDigest? = null

    fun start(h: FileTransferHeader): Boolean {
        if (header != null) return false
        if (h.totalSize < 0 || h.totalSize > maxBytes) return false
        if (h.chunkSize !in 1..FILE_CHUNK_MAX_BYTES) return false
        if (!validateFileName(h.fileName)) return false
        if (h.sha256.size != FILE_SHA256_LEN) return false
        if (h.resumeOffset < 0 || h.resumeOffset > h.totalSize) return false
        if (sink.size() < h.resumeOffset) return false
        if (sink.size() > h.resumeOffset) sink.truncate(h.resumeOffset)

        val d = MessageDigest.getInstance("SHA-256")
        var offset = 0L
        while (offset < h.resumeOffset) {
            val n = minOf(64L * 1024, h.resumeOffset - offset).toInt()
            d.update(sink.read(offset, n))
            offset += n
        }
        header = h
        received = h.resumeOffset
        digest = d
        return true
    }

    fun nextOffset(): Long = received

    fun isComplete(): Boolean {
        val h = header ?: return false
        return received == h.totalSize
    }

    /** Resume message telling the sender where to continue. */
    fun resumeMessage(): FileResume? = header?.let { FileResume(it.transferId, received) }

    fun onChunk(chunk: FileChunk): Boolean {
        val h = header ?: return false
        if (chunk.transferId != h.transferId) return false
        if (chunk.offset != received) return false
        if (chunk.data.isEmpty() || chunk.data.size > h.chunkSize) return false
        if (received > h.totalSize - chunk.data.size) return false
        sink.append(chunk.data)
        digest?.update(chunk.data)
        received += chunk.data.size
        return true
    }

    /** Verify the sender's SHA-256 of everything received so far. */
    fun onHash(h: FileHashHeader): Boolean {
        val header = header ?: return false
        if (h.transferId != header.transferId || h.offset != received) return false
        if (h.sha256.size != FILE_SHA256_LEN) return false
        return MessageDigest.isEqual(digestOfSink(0, received), h.sha256)
    }

    /** Complete the transfer; closes the sink on success, aborts it otherwise. */
    fun finish(): Boolean {
        val h = header ?: return false
        val ok = received == h.totalSize &&
            MessageDigest.isEqual(digest?.digest() ?: ByteArray(0), h.sha256)
        if (ok) sink.close() else sink.abort()
        header = null
        digest = null
        received = 0
        return ok
    }

    fun abort() {
        header = null
        digest = null
        received = 0
        sink.abort()
    }

    private fun digestOfSink(from: Long, to: Long): ByteArray {
        val d = MessageDigest.getInstance("SHA-256")
        var offset = from
        while (offset < to) {
            val n = minOf(64L * 1024, to - offset).toInt()
            d.update(sink.read(offset, n))
            offset += n
        }
        return d.digest()
    }
}

/** Produces header/chunk/hash messages for one outgoing transfer. */
internal class FileTransferSender(
    private val source: FileSource,
    private val transferId: Long,
    private val fileName: String,
    private val chunkSize: Int = FILE_CHUNK_DEFAULT_BYTES,
) {
    val totalSize: Long = source.size()

    /** SHA-256 of the whole file, computed once. */
    val sha256: ByteArray = digestOf(source, totalSize)

    fun header(resumeOffset: Long): FileTransferHeader? {
        if (totalSize < 0 || totalSize > FILE_TRANSFER_MAX_BYTES) return null
        if (chunkSize !in 1..FILE_CHUNK_MAX_BYTES) return null
        if (resumeOffset < 0 || resumeOffset > totalSize) return null
        if (!validateFileName(fileName)) return null
        return FileTransferHeader(transferId, fileName, totalSize, chunkSize, resumeOffset, sha256)
    }

    /** Next chunk at [offset], or null at end of file. */
    fun chunkAt(offset: Long): FileChunk? {
        if (offset < 0 || offset >= totalSize) return null
        val n = minOf(chunkSize.toLong(), totalSize - offset).toInt()
        val data = source.read(offset, n)
        if (data.size != n) return null
        return FileChunk(transferId, offset, data)
    }

    /** SHA-256 of the file prefix [0, offset) — resume handshake. */
    fun hashAt(offset: Long): FileHashHeader? {
        if (offset < 0 || offset > totalSize) return null
        return FileHashHeader(transferId, offset, digestOf(source, offset))
    }

    private fun digestOf(source: FileSource, length: Long): ByteArray {
        val d = MessageDigest.getInstance("SHA-256")
        var offset = 0L
        while (offset < length) {
            val n = minOf(64L * 1024, length - offset).toInt()
            d.update(source.read(offset, n))
            offset += n
        }
        return d.digest()
    }
}

/** File-backed sink used by the Android adapter and the JVM tests. */
internal class RandomAccessFileSink(private val file: File) : FileSink {
    private val raf = RandomAccessFile(file, "rw")

    override fun size(): Long = raf.length()

    override fun read(offset: Long, length: Int): ByteArray {
        val out = ByteArray(length)
        raf.seek(offset)
        raf.readFully(out)
        return out
    }

    override fun append(data: ByteArray) {
        raf.seek(raf.length())
        raf.write(data)
    }

    override fun truncate(size: Long) {
        raf.setLength(size)
    }

    override fun close() {
        raf.close()
    }

    override fun abort() {
        try {
            raf.close()
        } finally {
            file.delete()
        }
    }
}

/** File-backed source for outgoing transfers. */
internal class RandomAccessFileSource(private val file: File) : FileSource {
    override fun size(): Long = file.length()

    override fun read(offset: Long, length: Int): ByteArray {
        RandomAccessFile(file, "r").use { raf ->
            val out = ByteArray(length)
            raf.seek(offset)
            raf.readFully(out)
            return out
        }
    }
}
