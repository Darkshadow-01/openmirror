package com.openmirror.protocol

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

const val NOTIFICATION_VERSION: Int = 1

data class NotificationPayload(
    val version: Int,
    val appLabel: String,
    val title: String,
    val text: String,
)

fun encodeNotification(payload: NotificationPayload): ByteArray {
    if (payload.version != NOTIFICATION_VERSION) {
        throw ProtocolException("unsupported protocol version: ${payload.version}")
    }
    val obj = buildJsonObject {
        put("version", payload.version)
        put("app_label", payload.appLabel)
        put("title", payload.title)
        put("text", payload.text)
    }
    return protocolJson.encodeToString(JsonObject.serializer(), obj).toByteArray(Charsets.UTF_8)
}

fun decodeNotification(payload: ByteArray): NotificationPayload {
    val context = "malformed frame"
    val obj = parseJsonObject(payload, context)
    val expectedKeys = setOf("version", "app_label", "title", "text")
    if (obj.keys != expectedKeys) {
        throw ProtocolException("$context: invalid notification payload fields")
    }
    val version = obj.requireInt("version", context)
    val appLabel = obj.requireString("app_label", context)
    val title = obj.requireString("title", context)
    val text = obj.requireString("text", context)
    if (version != NOTIFICATION_VERSION) {
        throw ProtocolException("unsupported protocol version: $version")
    }
    return NotificationPayload(version, appLabel, title, text)
}
