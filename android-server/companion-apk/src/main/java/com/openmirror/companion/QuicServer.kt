package com.openmirror.companion

import android.util.Log
import net.luminis.quic.QuicServer
import java.net.InetSocketAddress
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.SecureRandom
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.util.Date
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext

/**
 * QUIC server for WiFi mirroring.
 * Uses quic-jvm library for the QUIC protocol.
 */
class QuicServer(private val port: Int) {
    private var server: QuicServer? = null
    @Volatile private var running = false
    private var acceptThread: Thread? = null

    fun start() {
        try {
            val keyPairGen = KeyPairGenerator.getInstance("EC")
            keyPairGen.initialize(ECGenParameterSpec("secp256r1"))
            val keyPair = keyPairGen.generateKeyPair()

            val cert = generateSelfSignedCert(keyPair.public, keyPair.private)

            val keyStore = KeyStore.getInstance(KeyStore.getDefaultType())
            keyStore.load(null, null)
            keyStore.setKeyEntry("server", keyPair.private, charArrayOf(), arrayOf(cert))

            val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
            kmf.init(keyStore, charArrayOf())

            val sslContext = SSLContext.getInstance("TLS")
            sslContext.init(kmf.keyManagers, null, SecureRandom())

            server = QuicServer.create(InetSocketAddress("0.0.0.0", port))
            running = true

            acceptThread = Thread({
                try {
                    while (running) {
                        val connection = server?.acceptConnection()?.get() ?: continue
                        handleConnection(connection)
                    }
                } catch (e: InterruptedException) {
                    // Normal shutdown
                } catch (e: Exception) {
                    if (running) Log.e(TAG, "Connection accept error", e)
                }
            }, "quic-accept").apply { isDaemon = true; start() }

            Log.i(TAG, "QUIC server started on port $port")
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start QUIC server", e)
        }
    }

    private fun handleConnection(connection: net.luminis.quic.QuicConnection) {
        Thread({
            try {
                val streamManager = connection.streamManager
                val controlStream = streamManager.acceptUniStream().get()
                val videoStream = streamManager.createUniStream().get()
                currentVideoStream = videoStream

                while (running) {
                    val data = ByteArray(4096)
                    val read = controlStream.read(data).get()
                    if (read > 0) {
                        handleControlEvent(data.copyOf(read))
                    }
                }
            } catch (e: InterruptedException) {
                // Normal shutdown
            } catch (e: Exception) {
                if (running) Log.e(TAG, "Stream handling error", e)
            }
        }, "quic-stream").apply { isDaemon = true; start() }
    }

    @Volatile
    private var currentVideoStream: net.luminis.quic.stream.QuicStream? = null

    fun sendVideoFrame(frame: ByteArray) {
        currentVideoStream?.let { stream ->
            try {
                val lenBytes = ByteArray(4)
                lenBytes[0] = (frame.size shr 24).toByte()
                lenBytes[1] = (frame.size shr 16).toByte()
                lenBytes[2] = (frame.size shr 8).toByte()
                lenBytes[3] = frame.size.toByte()

                stream.write(lenBytes, false)
                stream.write(frame, false)
                stream.flush()
            } catch (e: Exception) {
                Log.e(TAG, "Send frame error", e)
            }
        }
    }

    private fun handleControlEvent(data: ByteArray) {
        Log.d(TAG, "Control event received: ${data.size} bytes")
    }

    fun stop() {
        running = false
        acceptThread?.interrupt()
        acceptThread = null
        try {
            // quic-jvm: close() is the correct API, suppress deprecation warning
            @Suppress("DEPRECATION")
            server?.close()
        } catch (e: Exception) {
            Log.w(TAG, "Error closing QUIC server", e)
        }
        server = null
        currentVideoStream = null
        Log.i(TAG, "QUIC server stopped")
    }

    private fun generateSelfSignedCert(
        publicKey: java.security.PublicKey,
        privateKey: PrivateKey
    ): X509Certificate {
        val bcProvider = org.bouncycastle.jce.provider.BouncyCastleProvider()
        val builder = org.bouncycastle.cert.jcajce.JcaX509v3CertificateBuilder(
            javax.security.auth.x500.X500Principal("CN=openmirror.local"),
            java.math.BigInteger.valueOf(System.currentTimeMillis()),
            Date(),
            Date(System.currentTimeMillis() + 365L * 24 * 60 * 60 * 1000),
            org.bouncycastle.cert.jcajce.JcaX509CertificateHolderBuilder(
                org.bouncycastle.asn1.x500.X500Name("CN=openmirror.local"),
                java.math.BigInteger.valueOf(System.currentTimeMillis())
            ).apply {
                setPublicKey(publicKey)
                setNotBefore(Date())
                setNotAfter(Date(System.currentTimeMillis() + 365L * 24 * 60 * 60 * 1000))
            }
        )

        val signer = org.bouncycastle.operator.jcajce.JcaContentSignerBuilder("SHA256withECDSA")
            .setProvider(bcProvider)
            .build(privateKey)

        val holder = org.bouncycastle.cert.jcajce.JcaX509CertificateHolderBuilder(
            org.bouncycastle.asn1.x500.X500Name("CN=openmirror.local"),
            java.math.BigInteger.valueOf(System.currentTimeMillis())
        ).apply {
            setPublicKey(publicKey)
            setNotBefore(Date())
            setNotAfter(Date(System.currentTimeMillis() + 365L * 24 * 60 * 60 * 1000))
        }.build(signer)

        return org.bouncycastle.cert.jcajce.JcaX509CertificateConverter()
            .setProvider(bcProvider)
            .getCertificate(holder)
    }

    companion object {
        private const val TAG = "QuicServer"
    }
}
