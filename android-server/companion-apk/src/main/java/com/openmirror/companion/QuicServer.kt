package com.openmirror.companion

import android.util.Log
import net.luminis.quic.QuicServer
import net.luminis.quic.stream.StreamManager
import java.net.InetSocketAddress
import java.security.SecureRandom
import java.security.cert.X509Certificate
import java.time.Duration
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import java.security.KeyPairGenerator
import java.security.spec.ECGenParameterSpec
import java.io.ByteArrayInputStream
import java.security.KeyStore
import java.security.PrivateKey
import java.security.cert.CertificateFactory

/**
 * QUIC server for WiFi mirroring.
 * Uses quic-jvm library for the QUIC protocol.
 */
class QuicServer(private val port: Int) {
    private var server: QuicServer? = null
    private var running = false

    fun start() {
        try {
            val keyPairGen = KeyPairGenerator.getInstance("EC")
            keyPairGen.initialize(ECGenParameterSpec("secp256r1"))
            val keyPair = keyPairGen.generateKeyPair()

            // Generate self-signed certificate
            val cert = generateSelfSignedCert(keyPair.public, keyPair.private)

            val keyStore = KeyStore.getInstance(KeyStore.getDefaultType())
            keyStore.load(null, null)
            keyStore.setKeyEntry("server", keyPair.private, "".toCharArray(), arrayOf(cert))

            val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
            kmf.init(keyStore, "".toCharArray())

            val sslContext = SSLContext.getInstance("TLS")
            sslContext.init(kmf.keyManagers, null, SecureRandom())

            server = QuicServer.create(InetSocketAddress("0.0.0.0", port))
            running = true

            // Accept connections and handle streams
            Thread {
                try {
                    while (running) {
                        val connection = server?.acceptConnection()?.get()
                        if (connection != null) {
                            handleConnection(connection)
                        }
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "Connection accept error", e)
                }
            }.start()

            Log.i(TAG, "QUIC server started on port $port")
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start QUIC server", e)
        }
    }

    private fun handleConnection(connection: net.luminis.quic.QuicConnection) {
        Thread {
            try {
                // Wait for client to open streams
                val streamManager = connection.streamManager

                // Accept control stream (client → server)
                val controlStream = streamManager.acceptUniStream().get()

                // Open video stream (server → client)
                val videoStream = streamManager.createUniStream().get()

                // Store video stream for sending frames
                currentVideoStream = videoStream

                // Read control events from client
                while (running) {
                    val data = ByteArray(4096)
                    val read = controlStream.read(data).get()
                    if (read > 0) {
                        handleControlEvent(data.copyOf(read))
                    }
                }
            } catch (e: Exception) {
                Log.e(TAG, "Stream handling error", e)
            }
        }.start()
    }

    @Volatile
    private var currentVideoStream: net.luminis.quic.stream.QuicStream? = null

    fun sendVideoFrame(frame: ByteArray) {
        currentVideoStream?.let { stream ->
            try {
                // Write frame with 4-byte length prefix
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
        // Parse control event and dispatch (tap, key, scroll)
        Log.d(TAG, "Control event received: ${data.size} bytes")
    }

    fun stop() {
        running = false
        server?.close()
        Log.i(TAG, "QUIC server stopped")
    }

    private fun generateSelfSignedCert(
        publicKey: java.security.PublicKey,
        privateKey: PrivateKey
    ): X509Certificate {
        // Use BouncyCastle for self-signed cert generation
        val bcProvider = org.bouncycastle.jce.provider.BouncyCastleProvider()
        val certInfo = org.bouncycastle.x509.X509V3CertificateGenerator()
        val serial = java.math.BigInteger.valueOf(System.currentTimeMillis())

        certInfo.setSerialNumber(serial)
        certInfo.setIssuerDN(javax.security.auth.x500.X500Principal("CN=openmirror.local"))
        certInfo.setSubjectDN(javax.security.auth.x500.X500Principal("CN=openmirror.local"))
        certInfo.setPublicKey(publicKey)
        certInfo.setNotBefore(java.util.Date())
        certInfo.setNotAfter(java.util.Date(System.currentTimeMillis() + 365L * 24 * 60 * 60 * 1000))
        certInfo.setSignatureAlgorithm("SHA256withECDSA")

        return certInfo.generate(privateKey, bcProvider)
    }

    companion object {
        private const val TAG = "QuicServer"
    }
}
