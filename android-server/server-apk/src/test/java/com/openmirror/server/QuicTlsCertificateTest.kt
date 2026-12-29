package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.log.NullLogger
import tech.kwik.core.server.ServerConnectionConfig
import tech.kwik.core.server.ServerConnector
import java.net.DatagramSocket
import java.security.KeyStore
import java.security.cert.X509Certificate
import java.security.interfaces.ECPublicKey

class QuicTlsCertificateTest {

    @Test
    fun generatedCertificateIsAcceptedWithExplicitCurve() {
        val method = QuicLanServer::class.java.getDeclaredMethod("generateKeyStore")
        method.isAccessible = true
        val keyStore = method.invoke(QuicLanServer()) as KeyStore
        val certificate = keyStore.getCertificate("server") as X509Certificate
        val key = certificate.publicKey as ECPublicKey
        assertEquals("EC", key.algorithm)
        assertEquals(256, key.params.curve.field.fieldSize)
        DatagramSocket(0).use { socket ->
            ServerConnector.builder()
                .withPort(7200)
                .withSocket(socket)
                .withKeyStore(keyStore, "server", "openmirror".toCharArray(), "secp256r1")
                .withConfiguration(ServerConnectionConfig.builder().build())
                .withLogger(NullLogger())
                .build()
                .use { }
        }
    }

    @Test
    fun serverPassesExplicitEcCurveToKwik() {
        val source = serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
        assertTrue(source.contains("ECGenParameterSpec(KEY_EC_CURVE)"))
        assertTrue(source.contains("withKeyStore(keyStore, KEY_ALIAS, KEY_PASSWORD, KEY_EC_CURVE)"))
        assertTrue(source.contains("KEY_EC_CURVE = \"secp256r1\""))
        assertTrue(source.contains(".withLogger(NullLogger())"))
    }
}
