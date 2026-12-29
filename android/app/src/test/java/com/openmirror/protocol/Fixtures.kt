package com.openmirror.protocol

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import java.io.File
import java.util.Base64

object Fixtures {
    private val repoRoot: File by lazy {
        var dir = File(System.getProperty("user.dir") ?: ".").absoluteFile
        while (true) {
            if (File(dir, "crates/core/tests").isDirectory) return@lazy dir
            dir = dir.parentFile ?: error("cannot locate crates/core/tests from ${System.getProperty("user.dir")}")
        }
        @Suppress("UNREACHABLE_CODE")
        error("unreachable")
    }

    fun readText(name: String): String = File(File(repoRoot, "crates/core/tests"), name).readText()

    fun loadJson(name: String): JsonObject =
        Json.parseToJsonElement(readText(name)).jsonObject

    fun parseJson(text: String): JsonElement = Json.parseToJsonElement(text)

    fun hexToBytes(hex: String): ByteArray {
        require(hex.length % 2 == 0) { "odd hex length" }
        return ByteArray(hex.length / 2) { i ->
            hex.substring(i * 2, i * 2 + 2).toInt(16).toByte()
        }
    }

    fun bytesToHex(bytes: ByteArray): String =
        bytes.joinToString("") { "%02x".format(it.toInt() and 0xFF) }

    fun b64UrlDecode(text: String): ByteArray = Base64.getUrlDecoder().decode(text)

    fun b64UrlEncode(bytes: ByteArray): String =
        Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    fun b64StdDecode(text: String): ByteArray = Base64.getDecoder().decode(text)
}
