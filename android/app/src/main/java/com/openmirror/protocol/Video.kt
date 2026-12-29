package com.openmirror.protocol

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

const val VIDEO_PACKET_VERSION: Int = 1
const val VIDEO_PACKET_HEADER_SIZE: Int = 24
const val VIDEO_CAPABILITY_VERSION: Int = 1

enum class VideoPacketType(val code: Int) {
    CONFIG(0x01),
    FRAME(0x02);

    companion object {
        fun fromCode(code: Int): VideoPacketType =
            entries.firstOrNull { it.code == code }
                ?: throw ProtocolException("invalid video packet type: $code")
    }
}

class VideoPacket(
    val type: VideoPacketType,
    val keyframe: Boolean,
    val rotationQuarterTurns: Int,
    val width: Int,
    val height: Int,
    val sequence: Long,
    val timestampUs: Long,
    data: ByteArray,
) {
    val data: ByteArray = data.copyOf()

    override fun equals(other: Any?): Boolean =
        other is VideoPacket &&
            type == other.type &&
            keyframe == other.keyframe &&
            rotationQuarterTurns == other.rotationQuarterTurns &&
            width == other.width &&
            height == other.height &&
            sequence == other.sequence &&
            timestampUs == other.timestampUs &&
            data.contentEquals(other.data)

    override fun hashCode(): Int {
        var result = type.hashCode()
        result = 31 * result + keyframe.hashCode()
        result = 31 * result + rotationQuarterTurns
        result = 31 * result + width
        result = 31 * result + height
        result = 31 * result + sequence.hashCode()
        result = 31 * result + timestampUs.hashCode()
        result = 31 * result + data.contentHashCode()
        return result
    }
}

fun encodeVideoPacket(packet: VideoPacket): ByteArray {
    if (packet.rotationQuarterTurns !in 0..3) {
        throw ProtocolException("invalid video rotation: ${packet.rotationQuarterTurns}")
    }
    if (packet.width !in 1..0xFFFF || packet.height !in 1..0xFFFF) {
        throw ProtocolException("invalid video dimensions: ${packet.width}x${packet.height}")
    }
    if (packet.sequence !in 0..0xFFFFFFFFL) {
        throw ProtocolException("invalid video sequence: ${packet.sequence}")
    }
    if (packet.timestampUs < 0) {
        throw ProtocolException("invalid video timestamp: ${packet.timestampUs}")
    }
    if (packet.data.size > Int.MAX_VALUE - VIDEO_PACKET_HEADER_SIZE) {
        throw ProtocolException("video packet too large: ${packet.data.size} bytes")
    }
    val w = ByteWriter()
    w.u8(VIDEO_PACKET_VERSION)
    w.u8(packet.type.code)
    w.u8(if (packet.keyframe) 1 else 0)
    w.u8(packet.rotationQuarterTurns)
    w.u16le(packet.width)
    w.u16le(packet.height)
    w.u32le(packet.sequence.toInt())
    w.i64le(packet.timestampUs)
    w.u32le(packet.data.size)
    w.bytes(packet.data)
    return w.toByteArray()
}

fun decodeVideoPacket(payload: ByteArray): VideoPacket {
    if (payload.size < VIDEO_PACKET_HEADER_SIZE) {
        throw ProtocolException("malformed frame: video packet is too short")
    }
    val r = ByteReader(payload)
    val version = r.u8()
    if (version != VIDEO_PACKET_VERSION) {
        throw ProtocolException("unsupported protocol version: $version")
    }
    val type = VideoPacketType.fromCode(r.u8())
    val flags = r.u8()
    if (flags and 0x01.inv() != 0) {
        throw ProtocolException("invalid video packet flags: $flags")
    }
    val rotation = r.u8()
    if (rotation !in 0..3) {
        throw ProtocolException("invalid video rotation: $rotation")
    }
    val width = r.u16le()
    val height = r.u16le()
    if (width == 0 || height == 0) {
        throw ProtocolException("invalid video dimensions: ${width}x${height}")
    }
    val sequence = r.u32le().toLong() and 0xFFFFFFFFL
    val timestampUs = r.i64le()
    if (timestampUs < 0) {
        throw ProtocolException("invalid video timestamp: $timestampUs")
    }
    val dataLen = r.u32le()
    if (dataLen < 0 || dataLen != r.remaining) {
        throw ProtocolException(
            "malformed frame: video packet length mismatch: header $dataLen, actual ${r.remaining}",
        )
    }
    val data = r.bytes(dataLen)
    return VideoPacket(
        type = type,
        keyframe = flags and 0x01 != 0,
        rotationQuarterTurns = rotation,
        width = width,
        height = height,
        sequence = sequence,
        timestampUs = timestampUs,
        data = data,
    )
}

data class VideoCapability(
    val version: Int,
    val codecs: List<String>,
    val profiles: List<String>,
) {
    fun supportsH264(): Boolean =
        codecs.contains("h264") && profiles.any { it == "baseline" || it == "main" }

    fun validate() {
        if (version != VIDEO_CAPABILITY_VERSION) {
            throw ProtocolException("unsupported protocol version: $version")
        }
        if (codecs.isEmpty() || profiles.isEmpty()) {
            throw ProtocolException("invalid video capability: missing codecs or profiles")
        }
    }

    companion object {
        val HOST_H264_V1: VideoCapability = VideoCapability(
            version = VIDEO_CAPABILITY_VERSION,
            codecs = listOf("h264"),
            profiles = listOf("baseline", "main"),
        )
    }
}

fun encodeVideoCapability(capability: VideoCapability): ByteArray {
    capability.validate()
    val obj = buildJsonObject {
        put("type", "video_capability")
        put("version", capability.version)
        put("codecs", JsonArray(capability.codecs.map { JsonPrimitive(it) }))
        put("profiles", JsonArray(capability.profiles.map { JsonPrimitive(it) }))
    }
    return protocolJson.encodeToString(kotlinx.serialization.json.JsonObject.serializer(), obj)
        .toByteArray(Charsets.UTF_8)
}

fun decodeVideoCapability(bytes: ByteArray): VideoCapability {
    val context = "serialization failed"
    val obj = parseJsonObject(bytes, context)
    val type = obj.requireString("type", context)
    if (type != "video_capability") {
        throw ProtocolException("$context: unknown capability type: $type")
    }
    val version = obj.requireInt("version", context)
    val codecs = obj.requireStringList("codecs", context)
    val profiles = obj.requireStringList("profiles", context)
    val capability = VideoCapability(version, codecs, profiles)
    capability.validate()
    return capability
}

private fun kotlinx.serialization.json.JsonObject.requireStringList(
    name: String,
    context: String,
): List<String> {
    val element = this[name] ?: throw ProtocolException("$context: missing $name")
    val array = try {
        element.jsonArray
    } catch (e: Exception) {
        throw ProtocolException("$context: invalid $name", e)
    }
    return array.map { item ->
        val primitive = item.jsonPrimitive
        if (!primitive.isString) throw ProtocolException("$context: invalid $name")
        primitive.content
    }
}
