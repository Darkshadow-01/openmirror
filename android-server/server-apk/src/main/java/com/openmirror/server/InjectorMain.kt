package com.openmirror.server

import android.util.Log
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket

/**
 * Shell-UID input injector helper, launched by the desktop over ADB:
 *   app_process / com.openmirror.server.InjectorMain <port> <token-hex>
 *
 * On stock Android INJECT_EVENTS is signature-level, so the sideloaded app
 * process cannot call InputManager.injectInputEvent() itself. The app sends
 * already-decrypted, user-trusted control commands over a token-authenticated
 * loopback connection and this helper injects them with the shell UID's
 * INJECT_EVENTS grant (the same mechanism scrcpy uses).
 */
object InjectorMain {
    private const val TAG = "OpenMirrorInjector"
    private const val AUTH_TIMEOUT_MS = 2000
    private const val AUTH_ACK = 0x01

    @JvmStatic
    fun main(args: Array<String>) {
        val port = args.getOrNull(0)?.toIntOrNull()
        val token = args.getOrNull(1)?.let(::decodeInjectorToken)
        if (port == null || port !in 1..65535 || token == null) {
            Log.e(TAG, "usage: InjectorMain <port> <32-byte-hex-token>")
            return
        }

        val server = try {
            ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(InetAddress.getByName("127.0.0.1"), port))
            }
        } catch (e: IOException) {
            Log.e(TAG, "bind failed: ${e.javaClass.simpleName}: ${e.message}")
            return
        }
        Log.i(TAG, "listening on 127.0.0.1:$port")

        while (true) {
            val socket = try {
                server.accept()
            } catch (e: IOException) {
                Log.e(TAG, "accept failed: ${e.javaClass.simpleName}")
                break
            }
            try {
                socket.soTimeout = AUTH_TIMEOUT_MS
                val input = DataInputStream(socket.getInputStream())
                val output = DataOutputStream(socket.getOutputStream())
                val provided = ByteArray(INJECTOR_TOKEN_LEN)
                input.readFully(provided)
                if (!isInjectorTokenValid(token, provided)) {
                    Log.w(TAG, "authentication failed")
                    socket.close()
                    continue
                }
                output.writeByte(AUTH_ACK)
                output.flush()
                socket.soTimeout = 0
                Log.i(TAG, "local app authenticated")

                try {
                    while (true) {
                        when (val command = InjectionCommand.readFrom(input)) {
                            is InjectionCommand.Touch ->
                                InputInjector.injectTouch(command.action, command.x, command.y)
                            is InjectionCommand.MultiTouch ->
                                InputInjector.injectMultiTouch(command.pointers)
                            is InjectionCommand.Key ->
                                if (!UhidInput.key(command.keycode, command.action)) {
                                    // UHID disabled/unavailable or key unmapped: normal injection.
                                    InputInjector.injectKey(
                                        command.keycode,
                                        command.action,
                                        command.character,
                                        command.modifiers,
                                    )
                                }
                            is InjectionCommand.Scroll ->
                                InputInjector.injectScroll(command.hscroll, command.vscroll)
                            is InjectionCommand.Text ->
                                InputInjector.injectText(command.text)
                            is InjectionCommand.DeviceControl ->
                                InputInjector.applyDeviceControl(command.action)
                            is InjectionCommand.Rotate ->
                                DisplayRotation.apply(command.rotation)
                            is InjectionCommand.InputMode -> {
                                if (!UhidInput.setMode(command.mode)) {
                                    Log.w(TAG, "UHID unavailable; using injected input")
                                }
                            }
                            is InjectionCommand.RelativeMouse -> {
                                if (!UhidInput.mouse(command.dx, command.dy, command.buttons)) {
                                    Log.d(TAG, "relative mouse dropped: UHID mode not active")
                                }
                            }
                        }
                    }
                } catch (_: EOFException) {
                    Log.i(TAG, "app disconnected")
                } catch (e: IOException) {
                    Log.w(TAG, "session read failed: ${e.javaClass.simpleName}")
                } finally {
                    // No HID device or stay-awake override survives a lost app session.
                    UhidInput.disable()
                    InputInjector.restoreStayAwakeAfterSession()
                }
                try {
                    socket.close()
                } catch (_: IOException) {}
                // Keep listening: the app may reconnect after its own socket
                // error without the helper being restarted by the desktop.
            } catch (e: IOException) {
                Log.w(TAG, "connection failed: ${e.javaClass.simpleName}")
                try {
                    socket.close()
                } catch (_: IOException) {}
            }
        }
        try {
            server.close()
        } catch (_: IOException) {}
    }
}
