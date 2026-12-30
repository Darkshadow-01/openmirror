package com.openmirror.app

import com.openmirror.protocol.Frame
import com.openmirror.protocol.FrameDecoder
import com.openmirror.protocol.encodeFrame
import java.io.Closeable
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Link over an AOA USB accessory bulk pipe (ParcelFileDescriptor streams).
 * A reader thread decodes frames so receive() can honour timeouts like TcpLink.
 */
class UsbAccessoryLink(
    private val input: InputStream,
    private val output: OutputStream,
    private val closer: Closeable? = null,
) : Link {
    private sealed interface Incoming {
        class Data(val frame: Frame) : Incoming
        class Closed(val message: String) : Incoming
    }

    private val decoder = FrameDecoder()
    private val incoming = LinkedBlockingQueue<Incoming>()
    @Volatile
    private var closed = false

    private val reader = Thread({
        val buffer = ByteArray(16 * 1024)
        try {
            while (!closed) {
                val read = input.read(buffer)
                if (read < 0) {
                    incoming.offer(Incoming.Closed("Desktop closed the USB link"))
                    break
                }
                if (read == 0) continue
                decoder.feed(buffer.copyOf(read))
                while (true) {
                    val frame = decoder.tryDecode() ?: break
                    incoming.offer(Incoming.Data(frame))
                }
            }
        } catch (e: Exception) {
            if (!closed) {
                incoming.offer(
                    Incoming.Closed(
                        "Could not receive from desktop over USB: ${e.message ?: e.javaClass.simpleName}",
                    ),
                )
            }
        }
    }, "openmirror-usb-reader").apply {
        isDaemon = true
        start()
    }

    override fun send(frame: Frame) {
        if (closed) throw LinkException("USB link is closed")
        try {
            synchronized(output) {
                output.write(encodeFrame(frame))
                output.flush()
            }
        } catch (e: Exception) {
            throw LinkException(
                "Could not send to desktop over USB: ${e.message ?: e.javaClass.simpleName}",
                e,
            )
        }
    }

    override fun receive(timeoutMs: Long): Frame? {
        val event = incoming.poll(timeoutMs.coerceAtLeast(0L), TimeUnit.MILLISECONDS) ?: return null
        return when (event) {
            is Incoming.Data -> event.frame
            is Incoming.Closed -> throw LinkException(event.message)
        }
    }

    override fun close() {
        if (closed) return
        closed = true
        runCatching { input.close() }
        runCatching { output.close() }
        runCatching { closer?.close() }
        reader.interrupt()
    }
}
