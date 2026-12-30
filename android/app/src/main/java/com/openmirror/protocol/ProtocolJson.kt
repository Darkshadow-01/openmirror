package com.openmirror.protocol

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.longOrNull

internal val protocolJson = Json { ignoreUnknownKeys = true }

internal fun parseJsonObject(bytes: ByteArray, context: String): JsonObject =
    try {
        protocolJson.parseToJsonElement(bytes.toString(Charsets.UTF_8)) as JsonObject
    } catch (e: Exception) {
        throw ProtocolException("$context: ${e.message}", e)
    }

internal fun parseJsonObject(text: String, context: String): JsonObject =
    parseJsonObject(text.toByteArray(Charsets.UTF_8), context)

internal fun JsonObject.requireString(name: String, context: String): String {
    val element = this[name] ?: throw ProtocolException("$context: missing $name")
    if (element !is JsonPrimitive || !element.isString) {
        throw ProtocolException("$context: invalid $name")
    }
    return element.content
}

internal fun JsonObject.optionalString(name: String, context: String): String? {
    val element = this[name] ?: return null
    if (element !is JsonPrimitive || !element.isString) {
        throw ProtocolException("$context: invalid $name")
    }
    return element.content
}

internal fun JsonObject.requireLong(name: String, context: String): Long {
    val element = this[name] ?: throw ProtocolException("$context: missing $name")
    if (element !is JsonPrimitive || element.isString) {
        throw ProtocolException("$context: invalid $name")
    }
    return element.longOrNull ?: throw ProtocolException("$context: invalid $name")
}

internal fun JsonObject.requireInt(name: String, context: String): Int {
    val value = requireLong(name, context)
    if (value !in Int.MIN_VALUE..Int.MAX_VALUE) {
        throw ProtocolException("$context: invalid $name")
    }
    return value.toInt()
}

internal fun JsonObject.requireBool(name: String, context: String): Boolean {
    val element = this[name] ?: throw ProtocolException("$context: missing $name")
    if (element !is JsonPrimitive || element.isString) {
        throw ProtocolException("$context: invalid $name")
    }
    return element.booleanOrNull ?: throw ProtocolException("$context: invalid $name")
}

internal fun JsonObject.optionalBytes32(name: String, context: String): ByteArray? =
    if (this[name] == null) null else requireBytes32(name, context)

internal fun JsonObject.requireBytes32(name: String, context: String): ByteArray {
    val bytes = try {
        b64UrlDecode(requireString(name, context))
    } catch (e: ProtocolException) {
        throw ProtocolException("$context: invalid $name", e)
    }
    if (bytes.size != 32) throw ProtocolException("$context: invalid $name")
    return bytes
}

internal fun JsonObject.requirePublicKey(name: String, context: String): PublicKey =
    try {
        PublicKey(requireBytes32(name, context))
    } catch (e: ProtocolException) {
        throw ProtocolException("$context: invalid $name", e)
    }
