package com.openmirror.app

import com.openmirror.protocol.Frame
import com.openmirror.protocol.FrameDecoder
import com.openmirror.protocol.encodeFrame
import java.io.Closeable
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException

class LinkException(message: String, cause: Throwable? = null) : IOException(message, cause)

// Byte-stream Link seam: TCP for LAN, in-memory fakes in JVM tests.
interface Link : Closeable {
    fun send(frame: Frame)
    fun receive(timeoutMs: Long): Frame?
}

interface LinkConnector {
    fun connect(address: String, port: Int, timeoutMs: Long): Link
}

class TcpLinkConnector : LinkConnector {
    override fun connect(address: String, port: Int, timeoutMs: Long): Link {
        val socket = Socket()
        try {
            socket.tcpNoDelay = true
            socket.connect(
                InetSocketAddress(address, port),
                timeoutMs.coerceIn(1L, Int.MAX_VALUE.toLong()).toInt(),
            )
            return TcpLink(socket)
        } catch (e: Exception) {
            runCatching { socket.close() }
            val reason = e.message ?: e.javaClass.simpleName
            throw LinkException("Could not reach desktop at $address:$port: $reason", e)
        }
    }
}

class TcpLink(private val socket: Socket) : Link {
    private val decoder = FrameDecoder()
    private val input = socket.getInputStream()
    private val output = socket.getOutputStream()

    override fun send(frame: Frame) {
        try {
            output.write(encodeFrame(frame))
            output.flush()
        } catch (e: Exception) {
            throw LinkException("Could not send to desktop: ${e.message ?: e.javaClass.simpleName}", e)
        }
    }

    override fun receive(timeoutMs: Long): Frame? {
        decoder.tryDecode()?.let { return it }
        try {
            socket.soTimeout = timeoutMs.coerceIn(1L, Int.MAX_VALUE.toLong()).toInt()
            val buffer = ByteArray(16 * 1024)
            while (true) {
                val read = try {
                    input.read(buffer)
                } catch (e: SocketTimeoutException) {
                    return null
                }
                if (read < 0) throw LinkException("Desktop closed the connection")
                if (read == 0) continue
                decoder.feed(buffer.copyOf(read))
                decoder.tryDecode()?.let { return it }
            }
        } catch (e: LinkException) {
            throw e
        } catch (e: Exception) {
            throw LinkException("Could not receive from desktop: ${e.message ?: e.javaClass.simpleName}", e)
        }
    }

    override fun close() {
        runCatching { socket.close() }
    }
}
