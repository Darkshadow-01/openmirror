package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.ConnectionListener
import tech.kwik.core.ConnectionTerminatedEvent
import tech.kwik.core.QuicConnection
import tech.kwik.core.server.ApplicationProtocolConnectionFactory
import java.lang.reflect.Proxy
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/** P0-3: a new LAN session must never silently replace an active one. */
class SessionTakeoverTest {

    private class FakeConnection {
        val closed = AtomicInteger(0)
        val listener = AtomicReference<ConnectionListener?>()
        val connection: QuicConnection = Proxy.newProxyInstance(
            QuicConnection::class.java.classLoader,
            arrayOf(QuicConnection::class.java),
        ) { _, method, args ->
            when (method.name) {
                "close" -> closed.incrementAndGet()
                "setConnectionListener" -> listener.set(args!![0] as ConnectionListener)
            }
            null
        } as QuicConnection
    }

    private fun factory(server: QuicLanServer): ApplicationProtocolConnectionFactory {
        val cls = QuicLanServer::class.java.declaredClasses.first { it.simpleName == "ConnectionFactory" }
        val ctor = cls.getDeclaredConstructor(QuicLanServer::class.java)
        ctor.isAccessible = true
        return ctor.newInstance(server) as ApplicationProtocolConnectionFactory
    }

    private fun activeSession(server: QuicLanServer): Any? {
        val field = QuicLanServer::class.java.getDeclaredField("activeSession")
        field.isAccessible = true
        return field.get(server)
    }

    @Test
    fun secondConnectionIsRejectedWithoutClosingActiveSession() {
        val server = QuicLanServer(port = 0)
        val factory = factory(server)
        val first = FakeConnection()
        val second = FakeConnection()

        factory.createConnection("openmirror-lan-v1", first.connection)
        val active = activeSession(server)
        assertNotNull(active)

        factory.createConnection("openmirror-lan-v1", second.connection)
        assertSame("active session must remain owner", active, activeSession(server))
        assertEquals("old session must not be closed", 0, first.closed.get())
        assertEquals("rejected connection must be closed", 1, second.closed.get())
    }

    @Test
    fun disconnectedActiveSessionAllowsNextConnection() {
        val server = QuicLanServer(port = 0)
        val factory = factory(server)
        val first = FakeConnection()
        factory.createConnection("openmirror-lan-v1", first.connection)
        val listener = requireNotNull(first.listener.get())

        listener.disconnected(
            ConnectionTerminatedEvent(
                first.connection,
                ConnectionTerminatedEvent.CloseReason.ConnectionLost,
                false,
            )
        )
        assertNull(activeSession(server))

        val second = FakeConnection()
        factory.createConnection("openmirror-lan-v1", second.connection)
        assertNotNull(activeSession(server))
        assertEquals(0, second.closed.get())
    }

    @Test
    fun sourceRejectsTakeoverInConnectionFactory() {
        val source = serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
        assertTrue(source.contains("if (!claimActiveSession(session))"))
        val factoryBlock = source
            .substringAfter("private inner class ConnectionFactory")
            .substringBefore("override fun maxConcurrent")
        assertFalse(factoryBlock.contains("activeSession?.close()"))
    }
}
