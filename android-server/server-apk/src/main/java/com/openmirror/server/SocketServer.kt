package com.openmirror.server

import android.util.Log
import java.io.IOException
import java.io.OutputStream
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean

class SocketServer(private val port: Int = 7100) {

    private var serverSocket: ServerSocket? = null
    @Volatile private var clientSocket: Socket? = null
    private val running = AtomicBoolean(false)
    private var frameCount = 0L
    private val writeQueue = LinkedBlockingQueue<ByteArray>(128)

    fun start() {
        running.set(true)
        serverSocket = ServerSocket(port, 1)
        Log.i(TAG, "ServerSocket listening on port $port")

        // Dedicated writer thread — keeps socket writes off the MediaCodec callback thread.
        Thread({
            while (running.get()) {
                try {
                    val buf = writeQueue.take()
                    val out = getOutputStream() ?: continue
                    out.write(buf)
                    out.flush()
                    frameCount++
                    if (frameCount % 100 == 1L) {
                        Log.i(TAG, "sendFrame: sent $frameCount frames")
                    }
                } catch (_: InterruptedException) {
                    break
                } catch (e: Throwable) {
                    Log.e(TAG, "write failed: ${e.javaClass.simpleName}: ${e.message}")
                    clientSocket = null
                }
            }
            Log.i(TAG, "Writer thread exiting")
        }, "socket-writer").apply { isDaemon = true; start() }

        // Accept thread — waits for desktop to connect, then reads to detect disconnect.
        Thread {
            try {
                Log.i(TAG, "Waiting for accept...")
                val socket = serverSocket!!.accept()
                clientSocket = socket
                Log.i(TAG, "Client connected: ${socket.remoteSocketAddress}")
                onConnected?.invoke()
                val input = socket.getInputStream()
                val buf = ByteArray(4096)
                while (running.get()) {
                    val n = input.read(buf)
                    if (n < 0) {
                        Log.i(TAG, "Client disconnected (EOF)")
                        break
                    }
                }
            } catch (e: IOException) {
                Log.e(TAG, "Socket error: ${e.message}")
                if (running.get()) {
                    onError?.invoke(e)
                }
            } finally {
                Log.i(TAG, "Accept thread exiting, calling stop()")
                stop()
            }
        }.apply { isDaemon = true }.start()
    }

    fun sendFrame(seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, nalData: ByteArray) {
        if (clientSocket == null) return
        val totalLen = HEADER_SIZE + nalData.size
        val buf = ByteBuffer.allocate(totalLen).apply {
            order(ByteOrder.LITTLE_ENDIAN)
            putInt(totalLen)
            putInt(seq.toInt())
            putLong(ts)
            putInt(w)
            putInt(h)
            put(if (keyframe) 1 else 0)
            putInt(nalData.size)
            put(nalData)
        }
        if (!writeQueue.offer(buf.array())) {
            Log.w(TAG, "sendFrame: write queue full, dropping frame seq=$seq")
        }
    }

    fun stop() {
        if (!running.compareAndSet(true, false)) return
        writeQueue.clear()
        try { clientSocket?.close() } catch (_: IOException) {}
        try { serverSocket?.close() } catch (_: IOException) {}
        clientSocket = null
        serverSocket = null
        Log.i(TAG, "stop() called, frames sent=$frameCount")
        onDisconnected?.invoke()
    }

    private fun getOutputStream(): OutputStream? {
        return try {
            clientSocket?.getOutputStream()
        } catch (_: Throwable) {
            clientSocket = null
            null
        }
    }

    var onConnected: (() -> Unit)? = null
    var onDisconnected: (() -> Unit)? = null
    var onError: ((IOException) -> Unit)? = null

    companion object {
        private const val TAG = "OpenMirrorSocket"
        private const val HEADER_SIZE = 29
    }
}
