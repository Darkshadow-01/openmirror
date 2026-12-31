package com.openmirror.app

import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.PublicKey
import com.openmirror.protocol.TrustStore
import com.openmirror.protocol.TrustedPeer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.nio.file.attribute.PosixFilePermissions
import java.util.Base64

// Private local Trust store; only Host public keys, names, endpoints and timestamps are persisted.
class FileTrustStore(private val file: File) : TrustStore {
    private val json = Json { ignoreUnknownKeys = true }
    private var peers = HashMap<PublicKey, TrustedPeer>()

    init {
        load()
    }

    @Synchronized
    override fun add(peer: TrustedPeer) {
        val next = HashMap(peers)
        next[peer.publicKey] = peer
        save(next)
        peers = next
    }

    @Synchronized
    override fun get(publicKey: PublicKey): TrustedPeer? = peers[publicKey]

    @Synchronized
    override fun list(): List<TrustedPeer> =
        peers.values.sortedWith { a, b -> compareUnsigned(a.publicKey.bytes, b.publicKey.bytes) }

    @Synchronized
    override fun remove(publicKey: PublicKey): Boolean {
        if (!peers.containsKey(publicKey)) return false
        val next = HashMap(peers)
        next.remove(publicKey)
        save(next)
        peers = next
        return true
    }

    private fun load() {
        if (!file.isFile) return
        val array = try {
            json.parseToJsonElement(file.readText()).jsonObject["peers"]?.jsonArray
        } catch (_: Exception) {
            null
        } ?: return
        for (element in array) {
            try {
                val obj = element.jsonObject
                val keyBytes = Base64.getUrlDecoder()
                    .decode(obj.getValue("public_key").jsonPrimitive.content)
                val publicKey = PublicKey(keyBytes)
                val name = obj["name"]?.jsonPrimitive?.content ?: ""
                val endpoint = (obj["endpoint"] as? JsonObject)?.let { ep ->
                    Endpoint(
                        ep.getValue("address").jsonPrimitive.content,
                        ep.getValue("port").jsonPrimitive.content.toInt(),
                    )
                }
                val pairedAt = obj["paired_at"]?.jsonPrimitive?.content?.toLong() ?: 0L
                peers[publicKey] = TrustedPeer(publicKey, name, endpoint, pairedAt)
            } catch (_: Exception) {
                // Skip malformed entries; never invent trust from partial data.
            }
        }
    }

    private fun save(peersToSave: Map<PublicKey, TrustedPeer>) {
        val peersJson = buildJsonArray {
            for (peer in peersToSave.values.sortedWith { a, b ->
                compareUnsigned(a.publicKey.bytes, b.publicKey.bytes)
            }) {
                add(
                    buildJsonObject {
                        put(
                            "public_key",
                            JsonPrimitive(
                                Base64.getUrlEncoder().withoutPadding()
                                    .encodeToString(peer.publicKey.bytes),
                            ),
                        )
                        put("name", JsonPrimitive(peer.name))
                        peer.endpoint?.let { endpoint ->
                            put(
                                "endpoint",
                                buildJsonObject {
                                    put("address", JsonPrimitive(endpoint.address))
                                    put("port", JsonPrimitive(endpoint.port))
                                },
                            )
                        }
                        put("paired_at", JsonPrimitive(peer.pairedAt))
                    },
                )
            }
        }
        val root = buildJsonObject {
            put("version", JsonPrimitive(1))
            put("peers", peersJson)
        }
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, "${file.name}.tmp")
        if (tmp.exists() && !tmp.delete()) {
            throw IOException("Could not remove stale temporary trust file")
        }
        val bytes = root.toString().toByteArray(Charsets.UTF_8)
        try {
            val createdPrivate = try {
                Files.createFile(
                    tmp.toPath(),
                    PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rw-------")),
                )
                true
            } catch (_: Exception) {
                false
            }
            if (!createdPrivate) {
                if (!tmp.createNewFile()) {
                    throw IOException("Could not create temporary trust file")
                }
                tmp.setReadable(true, true)
                tmp.setWritable(true, true)
                tmp.setExecutable(false, false)
            }
            FileOutputStream(tmp, false).use { output ->
                output.write(bytes)
                output.fd.sync()
            }
            try {
                Files.move(
                    tmp.toPath(),
                    file.toPath(),
                    StandardCopyOption.ATOMIC_MOVE,
                    StandardCopyOption.REPLACE_EXISTING,
                )
            } catch (_: Exception) {
                Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING)
            }
        } catch (e: Exception) {
            if (tmp.isFile) runCatching { tmp.delete() }
            throw e
        }
    }

    private fun compareUnsigned(a: ByteArray, b: ByteArray): Int {
        val length = minOf(a.size, b.size)
        for (i in 0 until length) {
            val av = a[i].toInt() and 0xFF
            val bv = b[i].toInt() and 0xFF
            if (av != bv) return av - bv
        }
        return a.size - b.size
    }
}
