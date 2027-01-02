package com.openmirror.app

import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.PublicKey
import com.openmirror.protocol.TrustStore
import com.openmirror.protocol.TrustedPeer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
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
        val root = try {
            json.parseToJsonElement(file.readText()).jsonObject
        } catch (e: Exception) {
            throw IOException("Could not read trust file: ${e.message}", e)
        }
        val version = requireLong(root, "version", "trust file")
        if (version != 1L) {
            throw IOException("Unsupported trust file version: $version")
        }
        val array = try {
            root.getValue("peers").jsonArray
        } catch (e: Exception) {
            throw IOException("Malformed trust file: missing peers", e)
        }
        for (element in array) {
            try {
                val obj = element.jsonObject
                val publicKey = PublicKey(
                    Base64.getUrlDecoder()
                        .decode(requireString(obj, "public_key", "trust file entry")),
                )
                val name = requireString(obj, "name", "trust file entry")
                val endpoint = parseEndpoint(obj["endpoint"])
                val pairedAt = requireLong(obj, "paired_at", "trust file entry")
                if (pairedAt < 0) {
                    throw IOException("Malformed trust file: negative paired_at")
                }
                peers[publicKey] = TrustedPeer(publicKey, name, endpoint, pairedAt)
            } catch (e: IOException) {
                throw e
            } catch (e: Exception) {
                throw IOException("Malformed trust file entry", e)
            }
        }
    }

    private fun requireString(obj: JsonObject, key: String, context: String): String {
        val value = obj[key] as? JsonPrimitive
        if (value == null || !value.isString) {
            throw IOException("Malformed $context: missing $key")
        }
        return value.content
    }

    private fun requireLong(obj: JsonObject, key: String, context: String): Long {
        val value = obj[key] as? JsonPrimitive
        if (value == null || value.isString) {
            throw IOException("Malformed $context: missing $key")
        }
        return value.content.toLongOrNull()
            ?: throw IOException("Malformed $context: invalid $key")
    }

    private fun parseEndpoint(value: JsonElement?): Endpoint? {
        if (value == null || value is JsonNull) return null
        val obj = value as? JsonObject
            ?: throw IOException("Malformed trust file: invalid endpoint")
        val address = requireString(obj, "address", "trust file endpoint")
        val port = requireLong(obj, "port", "trust file endpoint")
        if (port !in 1L..65535L) {
            throw IOException("Malformed trust file: invalid endpoint port")
        }
        return Endpoint(address, port.toInt())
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
