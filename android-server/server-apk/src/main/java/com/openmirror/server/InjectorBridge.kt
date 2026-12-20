package com.openmirror.server

import android.util.Log
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket

/**
 * App-side client to the shell-UID injector helper. Control events reach this
 * bridge only after SocketServer has authenticated the desktop, checked the
 * device-side TOFU pin and replayed/decrypted the frame. The loopback socket
 * is local to the device and token-authenticated per deployment; the desktop
 * transport stays E2E encrypted.
 */
internal object InjectorBridge {
    private const val TAG = "OpenMirrorInput"
    private const val CONNECT_TIMEOUT_MS = 500
    private const val AUTH_TIMEOUT_MS = 1500
    private const val AUTH_ACK = 0x01

    private val lock = Any()
    private var port: Int? = null
    private var token: ByteArray? = null
    private var socket: Socket? = null
    private var output: DataOutputStream? = null
    private var warnedUnconfigured = false

    fun configure(port: Int, tokenHex: String?) {
        synchronized(lock) {
            closeLocked()
            warnedUnconfigured = false
            val decoded = tokenHex?.let(::decodeInjectorToken)
            if (port !in 1..65535 || decoded == null) {
                this.port = null
                this.token = null
                Log.w(TAG, "injector not configured (missing/invalid launch extras)")
                return
            }
            this.port = port
            this.token = decoded
            Log.i(TAG, "injector configured on 127.0.0.1:$port")
        }
    }

    fun send(command: InjectionCommand) {
        synchronized(lock) {
            val p = port
            val t = token
            if (p == null || t == null) {
                if (!warnedUnconfigured) {
                    Log.w(TAG, "injector not configured; dropping control event")
                    warnedUnconfigured = true
                }
                return
            }
            try {
                val out = ensureConnectedLocked(p, t)
                command.writeTo(out)
                out.flush()
            } catch (e: Exception) {
                Log.e(TAG, "injector send failed: ${e.javaClass.simpleName}: ${e.message}")
                closeLocked()
            }
        }
    }

    fun close() {
        synchronized(lock) { closeLocked() }
    }

    private fun ensureConnectedLocked(p: Int, t: ByteArray): DataOutputStream {
        val existingOutput = output
        val existingSocket = socket
        if (existingOutput != null && existingSocket != null && !existingSocket.isClosed) {
            return existingOutput
        }

        val sock = Socket()
        try {
            sock.connect(InetSocketAddress(InetAddress.getByName("127.0.0.1"), p), CONNECT_TIMEOUT_MS)
            sock.soTimeout = AUTH_TIMEOUT_MS
            val out = DataOutputStream(sock.getOutputStream())
            out.write(t)
            out.flush()
            val ack = DataInputStream(sock.getInputStream()).read()
            if (ack != AUTH_ACK) throw IOException("injector auth rejected")
            sock.soTimeout = 0
            socket = sock
            output = out
            Log.i(TAG, "connected to shell injector")
            return out
        } catch (e: Exception) {
            try {
                sock.close()
            } catch (_: Exception) {}
            throw e
        }
    }

    private fun closeLocked() {
        try {
            socket?.close()
        } catch (_: Exception) {}
        socket = null
        output = null
    }
}
