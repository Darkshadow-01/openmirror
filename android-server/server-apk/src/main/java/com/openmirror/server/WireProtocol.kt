package com.openmirror.server

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction

/**
 * Phase 2a append-only wire protocol mirror (Rust source of truth:
 * `crates/core/src/protocol/{control,frame,continuity}.rs`).
 *
 * Payload layout matches bincode's default format (little-endian fixed ints,
 * u64 length prefixes). Decoding is fail-closed: every length is checked
 * against its field cap and remaining input BEFORE allocation, invalid UTF-8
 * or trailing bytes reject to null, and caps are byte-identical to Rust.
 */

// SESSION_INFO frame type (Rust SESSION_INFO_FRAME_TYPE / WireProtocol Rust).
internal const val SESSION_INFO_FRAME_TYPE: Int = 0x05
internal const val SESSION_INFO_MAX_BYTES: Int = 64
internal const val CLIPBOARD_TEXT_MAX_BYTES: Int = 262_144
internal const val TEXT_INPUT_MAX_BYTES: Int = 4096

// #96 append-only ControlEvent::MultiTouch variant 7 bounds (Rust mirror:
// crates/core/src/protocol/control.rs).
internal const val MULTI_TOUCH_VARIANT: Int = 7
internal const val DEVICE_CONTROL_VARIANT: Int = 8
internal const val INPUT_MODE_VARIANT: Int = 9
internal const val RELATIVE_MOUSE_VARIANT: Int = 10
internal const val MULTI_TOUCH_MAX_POINTERS: Int = 10
internal const val MULTI_TOUCH_MAX_POINTER_ID: Int = 31

// Append-only raw envelope frame types after existing 0x02/0x03/0x05.
internal const val FRAME_TYPE_AUDIO: Int = 0x06
internal const val FRAME_TYPE_NOTIFICATION: Int = 0x07
internal const val FRAME_TYPE_NOTIFICATION_REPLY: Int = 0x08
internal const val FRAME_TYPE_FILE_TRANSFER_HEADER: Int = 0x09
internal const val FRAME_TYPE_FILE_CHUNK: Int = 0x0A
internal const val FRAME_TYPE_FILE_RESUME: Int = 0x0B
internal const val FRAME_TYPE_FILE_HASH: Int = 0x0C
internal const val FRAME_TYPE_CAPABILITY_NEGOTIATION: Int = 0x0D
internal const val FRAME_TYPE_HEARTBEAT: Int = 0x0E
internal const val FRAME_TYPE_ABR_FEEDBACK: Int = 0x0F
internal const val FRAME_TYPE_PAIRING_PROOF: Int = 0x11
internal const val FRAME_TYPE_PAIRING_ACK: Int = 0x12
internal const val FRAME_TYPE_VIDEO_CAPABILITIES: Int = 0x13
internal const val FRAME_TYPE_VIDEO_SETTINGS: Int = 0x14

internal const val AUDIO_OPUS_SAMPLE_RATE_HZ: Int = 48_000
internal const val AUDIO_OPUS_FRAME_DURATION_MS: Int = 20
internal const val AUDIO_OPUS_MAX_BYTES: Int = 8_192
internal const val AUDIO_MAX_CHANNELS: Int = 2

internal const val NOTIFICATION_APP_NAME_MAX_BYTES: Int = 128
internal const val NOTIFICATION_TITLE_MAX_BYTES: Int = 256
internal const val NOTIFICATION_BODY_MAX_BYTES: Int = 4096
internal const val NOTIFICATION_ICON_MAX_BYTES: Int = 65_536
internal const val QUICK_REPLY_TEXT_MAX_BYTES: Int = 4096

internal const val FILE_CHUNK_DEFAULT_BYTES: Int = 262_144
internal const val FILE_CHUNK_MAX_BYTES: Int = 262_144
internal const val FILE_NAME_MAX_BYTES: Int = 255
internal const val FILE_SHA256_LEN: Int = 32

// PROTOCOL_VERSION, MIN_SUPPORTED_PROTOCOL_VERSION, CAPABILITY_* and
// KNOWN_CAPABILITIES are generated in CapabilitiesGenerated.kt from
// protocol/v0/capabilities.json.
internal const val CAPABILITY_DISPLAY_NAME_MAX_BYTES: Int = 64

internal const val ABR_MIN_BITRATE_KBPS: Int = 1_000
internal const val ABR_MAX_BITRATE_KBPS: Int = 25_000
internal const val ABR_MAX_RTT_US: Int = 60_000_000
internal const val ABR_MAX_DECODE_P50_US: Int = 60_000_000

// Video codec ids are append-only (Rust protocol::continuity #100).
internal const val VIDEO_CODEC_H264: Int = 0
internal const val VIDEO_CODEC_H265: Int = 1
internal const val VIDEO_CAPABILITIES_MAX_CODECS: Int = 2
internal const val VIDEO_MAX_DIMENSION: Int = 8_192
internal const val VIDEO_MIN_MAX_SIZE: Int = 64
internal const val VIDEO_MAX_FPS: Int = 120

internal data class AudioFrame(
    val seq: Long,
    val timestampUs: Long,
    val sampleRateHz: Int,
    val channels: Int,
    val opus: ByteArray,
)

internal data class NotificationMessage(
    val id: Long,
    val appName: String,
    val title: String,
    val body: String,
    val timestampMs: Long,
    val supportsQuickReply: Boolean,
    val icon: ByteArray?,
)

internal data class QuickReply(val notificationId: Long, val text: String)

internal data class FileTransferHeader(
    val transferId: Long,
    val fileName: String,
    val totalSize: Long,
    val chunkSize: Int,
    val resumeOffset: Long,
    val sha256: ByteArray,
)

internal data class FileChunk(val transferId: Long, val offset: Long, val data: ByteArray)

internal data class FileResume(val transferId: Long, val nextOffset: Long)

internal data class FileHashHeader(val transferId: Long, val offset: Long, val sha256: ByteArray)

internal data class CapabilityNegotiation(
    val protocolVersion: Int,
    val capabilities: Int,
    val displayName: String,
)

internal data class Heartbeat(val seq: Long, val timestampUs: Long, val replyTo: Long?)

internal data class AbrFeedback(
    val seq: Long,
    val rttUs: Int,
    val decodeP50Us: Int,
    val targetBitrateKbps: Int,
)

internal data class VideoCodecSupport(
    val codec: Int,
    val maxWidth: Int,
    val maxHeight: Int,
    val maxFps: Int,
    val minBitrateKbps: Int,
    val maxBitrateKbps: Int,
)

internal data class VideoCapabilities(val codecs: List<VideoCodecSupport>)

internal data class VideoSettings(
    val codec: Int,
    val maxSize: Int,
    val maxFps: Int,
    val bitrateKbps: Int,
)

private class WireFormatException : Exception()

private fun failFormat(): Nothing = throw WireFormatException()

internal fun strictUtf8(data: ByteArray, offset: Int, length: Int): String? = try {
    val buf = ByteBuffer.wrap(data, offset, length).slice()
    Charsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
        .decode(buf)
        .toString()
} catch (_: CharacterCodingException) {
    null
}

internal fun validateDisplayName(name: String): Boolean =
    name.isNotEmpty() &&
        name.toByteArray(Charsets.UTF_8).size <= CAPABILITY_DISPLAY_NAME_MAX_BYTES &&
        name.isNotBlank() &&
        name.none { it.isISOControl() }

internal fun validateFileName(name: String): Boolean =
    name.isNotEmpty() &&
        name.toByteArray(Charsets.UTF_8).size <= FILE_NAME_MAX_BYTES &&
        name != "." &&
        name != ".." &&
        name.none { it.isISOControl() || it == '/' || it == '\\' }

/** Strict raw clipboard text validation (1..=262144 UTF-8 bytes). */
internal fun parseClipboardText(textBytes: ByteArray): String? {
    if (textBytes.isEmpty() || textBytes.size > CLIPBOARD_TEXT_MAX_BYTES) return null
    val text = strictUtf8(textBytes, 0, textBytes.size) ?: return null
    return text.takeIf { it.isNotEmpty() }
}

/** Encode ControlEvent::Clipboard (append-only variant 5) like Rust bincode. */
internal fun encodeClipboardEvent(text: String): ByteArray? {
    val encoded = text.toByteArray(Charsets.UTF_8)
    if (encoded.isEmpty() || encoded.size > CLIPBOARD_TEXT_MAX_BYTES) return null
    return WireWriter().apply {
        u32(5)
        bytes(encoded)
    }.toByteArray()
}

/**
 * Parse a decrypted ControlEvent bincode payload as variant 5 Clipboard.
 * Checks the variant, length cap and remaining bytes before allocating.
 */
internal fun parseClipboardEvent(data: ByteArray): String? {
    if (data.size < 12) return null
    val buf = ByteBuffer.wrap(data, 0, 12).order(ByteOrder.LITTLE_ENDIAN)
    if (buf.int != 5) return null
    val len = buf.long
    if (len <= 0 || len > CLIPBOARD_TEXT_MAX_BYTES.toLong() || len != (data.size - 12).toLong()) {
        return null
    }
    val text = strictUtf8(data, 12, len.toInt()) ?: return null
    return text.takeIf { it.isNotEmpty() }
}

private class WireReader(private val data: ByteArray) {
    private var pos = 0

    private fun remaining(): Int = data.size - pos

    fun u8(): Int {
        if (remaining() < 1) failFormat()
        return data[pos++].toInt() and 0xff
    }

    fun bool(): Boolean = when (u8()) {
        0 -> false
        1 -> true
        else -> failFormat()
    }

    fun u16(): Int = u8() or (u8() shl 8)

    fun u32(): Int {
        var v = 0
        for (i in 0 until 4) v = v or (u8() shl (8 * i))
        return v
    }

    fun u64(): Long {
        var v = 0L
        for (i in 0 until 8) v = v or ((u8().toLong() shl (8 * i)))
        return v
    }

    fun array(n: Int): ByteArray {
        if (n < 0 || remaining() < n) failFormat()
        val out = data.copyOfRange(pos, pos + n)
        pos += n
        return out
    }

    fun bytes(max: Int): ByteArray {
        val len = u64()
        if (len < 0 || len > max.toLong() || len > remaining().toLong()) failFormat()
        return array(len.toInt())
    }

    fun string(max: Int): String {
        val len = u64()
        if (len < 0 || len > max.toLong() || len > remaining().toLong()) failFormat()
        val n = len.toInt()
        val raw = strictUtf8(data, pos, n) ?: failFormat()
        pos += n
        return raw
    }

    fun optionalBytes(max: Int): ByteArray? = when (u8()) {
        0 -> null
        1 -> bytes(max)
        else -> failFormat()
    }

    fun optionalU64(): Long? = when (u8()) {
        0 -> null
        1 -> u64()
        else -> failFormat()
    }

    fun finish() {
        if (pos != data.size) failFormat()
    }
}

private class WireWriter {
    private val out = ByteArrayOutputStream()

    fun u8(v: Int) {
        out.write(v and 0xff)
    }

    fun bool(v: Boolean) = u8(if (v) 1 else 0)

    fun u16(v: Int) {
        u8(v)
        u8(v shr 8)
    }

    fun u32(v: Int) {
        for (i in 0 until 4) u8(v shr (8 * i))
    }

    fun u64(v: Long) {
        for (i in 0 until 8) u8((v shr (8 * i)).toInt())
    }

    fun bytes(b: ByteArray) {
        u64(b.size.toLong())
        out.write(b)
    }

    fun rawBytes(b: ByteArray) {
        out.write(b)
    }

    fun string(s: String) = bytes(s.toByteArray(Charsets.UTF_8))

    fun optionalBytes(b: ByteArray?) {
        if (b == null) {
            u8(0)
        } else {
            u8(1)
            bytes(b)
        }
    }

    fun optionalU64(v: Long?) {
        if (v == null) {
            u8(0)
        } else {
            u8(1)
            u64(v)
        }
    }

    fun toByteArray(): ByteArray = out.toByteArray()
}

internal fun encodeAudioFrame(frame: AudioFrame): ByteArray? {
    if (frame.sampleRateHz != AUDIO_OPUS_SAMPLE_RATE_HZ) return null
    if (frame.channels !in 1..AUDIO_MAX_CHANNELS) return null
    if (frame.opus.isEmpty() || frame.opus.size > AUDIO_OPUS_MAX_BYTES) return null
    return WireWriter().apply {
        u64(frame.seq)
        u64(frame.timestampUs)
        u32(frame.sampleRateHz)
        u8(frame.channels)
        bytes(frame.opus)
    }.toByteArray()
}

internal fun decodeAudioFrame(data: ByteArray): AudioFrame? = try {
    val r = WireReader(data)
    val frame = AudioFrame(
        seq = r.u64(),
        timestampUs = r.u64(),
        sampleRateHz = r.u32(),
        channels = r.u8(),
        opus = r.bytes(AUDIO_OPUS_MAX_BYTES),
    )
    r.finish()
    if (frame.sampleRateHz == AUDIO_OPUS_SAMPLE_RATE_HZ &&
        frame.channels in 1..AUDIO_MAX_CHANNELS &&
        frame.opus.isNotEmpty() && frame.opus.size <= AUDIO_OPUS_MAX_BYTES
    ) frame else null
} catch (_: WireFormatException) {
    null
}

private fun notificationBytes(n: NotificationMessage): Int = n.appName.toByteArray(Charsets.UTF_8).size

internal fun encodeNotification(n: NotificationMessage): ByteArray? {
    val appBytes = notificationBytes(n)
    val titleBytes = n.title.toByteArray(Charsets.UTF_8).size
    val bodyBytes = n.body.toByteArray(Charsets.UTF_8).size
    if (appBytes !in 1..NOTIFICATION_APP_NAME_MAX_BYTES) return null
    if (titleBytes > NOTIFICATION_TITLE_MAX_BYTES) return null
    if (bodyBytes > NOTIFICATION_BODY_MAX_BYTES) return null
    n.icon?.let { if (it.isEmpty() || it.size > NOTIFICATION_ICON_MAX_BYTES) return null }
    return WireWriter().apply {
        u64(n.id)
        string(n.appName)
        string(n.title)
        string(n.body)
        u64(n.timestampMs)
        bool(n.supportsQuickReply)
        optionalBytes(n.icon)
    }.toByteArray()
}

internal fun decodeNotification(data: ByteArray): NotificationMessage? = try {
    val r = WireReader(data)
    val n = NotificationMessage(
        id = r.u64(),
        appName = r.string(NOTIFICATION_APP_NAME_MAX_BYTES),
        title = r.string(NOTIFICATION_TITLE_MAX_BYTES),
        body = r.string(NOTIFICATION_BODY_MAX_BYTES),
        timestampMs = r.u64(),
        supportsQuickReply = r.bool(),
        icon = r.optionalBytes(NOTIFICATION_ICON_MAX_BYTES),
    )
    r.finish()
    val appBytes = n.appName.toByteArray(Charsets.UTF_8).size
    val icon = n.icon
    if (n.appName.isEmpty() || appBytes > NOTIFICATION_APP_NAME_MAX_BYTES) {
        null
    } else if (n.title.toByteArray(Charsets.UTF_8).size > NOTIFICATION_TITLE_MAX_BYTES) {
        null
    } else if (n.body.toByteArray(Charsets.UTF_8).size > NOTIFICATION_BODY_MAX_BYTES) {
        null
    } else if (icon != null && (icon.isEmpty() || icon.size > NOTIFICATION_ICON_MAX_BYTES)) {
        null
    } else {
        n
    }
} catch (_: WireFormatException) {
    null
}

internal fun encodeQuickReply(reply: QuickReply): ByteArray? {
    val textBytes = reply.text.toByteArray(Charsets.UTF_8).size
    if (textBytes !in 1..QUICK_REPLY_TEXT_MAX_BYTES) return null
    return WireWriter().apply {
        u64(reply.notificationId)
        string(reply.text)
    }.toByteArray()
}

internal fun decodeQuickReply(data: ByteArray): QuickReply? = try {
    val r = WireReader(data)
    val reply = QuickReply(r.u64(), r.string(QUICK_REPLY_TEXT_MAX_BYTES))
    r.finish()
    val bytes = reply.text.toByteArray(Charsets.UTF_8).size
    if (bytes !in 1..QUICK_REPLY_TEXT_MAX_BYTES) null else reply
} catch (_: WireFormatException) {
    null
}

internal fun encodeFileTransferHeader(h: FileTransferHeader): ByteArray? {
    if (!validateFileName(h.fileName)) return null
    if (h.chunkSize !in 1..FILE_CHUNK_MAX_BYTES) return null
    if (unsignedCompare(h.resumeOffset, h.totalSize) > 0) return null
    if (h.sha256.size != FILE_SHA256_LEN) return null
    return WireWriter().apply {
        u64(h.transferId)
        string(h.fileName)
        u64(h.totalSize)
        u32(h.chunkSize)
        u64(h.resumeOffset)
        rawBytes(h.sha256)
    }.toByteArray()
}

internal fun decodeFileTransferHeader(data: ByteArray): FileTransferHeader? = try {
    val r = WireReader(data)
    val h = FileTransferHeader(
        transferId = r.u64(),
        fileName = r.string(FILE_NAME_MAX_BYTES),
        totalSize = r.u64(),
        chunkSize = r.u32(),
        resumeOffset = r.u64(),
        sha256 = r.array(FILE_SHA256_LEN),
    )
    r.finish()
    if (!validateFileName(h.fileName)) null
    else if (h.chunkSize <= 0 || h.chunkSize > FILE_CHUNK_MAX_BYTES) null
    else if (unsignedCompare(h.resumeOffset, h.totalSize) > 0) null
    else h
} catch (_: WireFormatException) {
    null
}

internal fun encodeFileChunk(chunk: FileChunk): ByteArray? {
    if (chunk.data.isEmpty() || chunk.data.size > FILE_CHUNK_MAX_BYTES) return null
    if (unsignedCompare(chunk.offset, -1L - chunk.data.size) > 0) return null
    return WireWriter().apply {
        u64(chunk.transferId)
        u64(chunk.offset)
        bytes(chunk.data)
    }.toByteArray()
}

internal fun decodeFileChunk(data: ByteArray): FileChunk? = try {
    val r = WireReader(data)
    val chunk = FileChunk(r.u64(), r.u64(), r.bytes(FILE_CHUNK_MAX_BYTES))
    r.finish()
    if (chunk.data.isEmpty() || chunk.data.size > FILE_CHUNK_MAX_BYTES) null
    else if (unsignedCompare(chunk.offset, -1L - chunk.data.size) > 0) null
    else chunk
} catch (_: WireFormatException) {
    null
}

internal fun encodeFileResume(resume: FileResume): ByteArray? = WireWriter().apply {
    u64(resume.transferId)
    u64(resume.nextOffset)
}.toByteArray()

internal fun decodeFileResume(data: ByteArray): FileResume? = try {
    val r = WireReader(data)
    val resume = FileResume(r.u64(), r.u64())
    r.finish()
    resume
} catch (_: WireFormatException) {
    null
}

internal fun encodeFileHashHeader(h: FileHashHeader): ByteArray? {
    if (h.sha256.size != FILE_SHA256_LEN) return null
    return WireWriter().apply {
        u64(h.transferId)
        u64(h.offset)
        rawBytes(h.sha256)
    }.toByteArray()
}

internal fun decodeFileHashHeader(data: ByteArray): FileHashHeader? = try {
    val r = WireReader(data)
    val h = FileHashHeader(r.u64(), r.u64(), r.array(FILE_SHA256_LEN))
    r.finish()
    h
} catch (_: WireFormatException) {
    null
}

internal fun encodeCapabilityNegotiation(n: CapabilityNegotiation): ByteArray? {
    if (n.protocolVersion !in MIN_SUPPORTED_PROTOCOL_VERSION..PROTOCOL_VERSION) return null
    if ((n.capabilities and KNOWN_CAPABILITIES.inv()) != 0) return null
    if (!validateDisplayName(n.displayName)) return null
    return WireWriter().apply {
        u16(n.protocolVersion)
        u32(n.capabilities)
        string(n.displayName)
    }.toByteArray()
}

internal fun decodeCapabilityNegotiation(data: ByteArray): CapabilityNegotiation? = try {
    val r = WireReader(data)
    val n = CapabilityNegotiation(
        protocolVersion = r.u16(),
        capabilities = r.u32(),
        displayName = r.string(CAPABILITY_DISPLAY_NAME_MAX_BYTES),
    )
    r.finish()
    if (n.protocolVersion !in MIN_SUPPORTED_PROTOCOL_VERSION..PROTOCOL_VERSION) null
    else if ((n.capabilities and KNOWN_CAPABILITIES.inv()) != 0) null
    else if (!validateDisplayName(n.displayName)) null
    else n
} catch (_: WireFormatException) {
    null
}

internal fun encodeHeartbeat(h: Heartbeat): ByteArray? = WireWriter().apply {
    u64(h.seq)
    u64(h.timestampUs)
    optionalU64(h.replyTo)
}.toByteArray()

internal fun decodeHeartbeat(data: ByteArray): Heartbeat? = try {
    val r = WireReader(data)
    val h = Heartbeat(r.u64(), r.u64(), r.optionalU64())
    r.finish()
    h
} catch (_: WireFormatException) {
    null
}

internal fun encodeAbrFeedback(f: AbrFeedback): ByteArray? {
    if (f.rttUs < 0 || f.rttUs > ABR_MAX_RTT_US) return null
    if (f.decodeP50Us < 0 || f.decodeP50Us > ABR_MAX_DECODE_P50_US) return null
    if (f.targetBitrateKbps !in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS) return null
    return WireWriter().apply {
        u64(f.seq)
        u32(f.rttUs)
        u32(f.decodeP50Us)
        u32(f.targetBitrateKbps)
    }.toByteArray()
}

internal fun decodeAbrFeedback(data: ByteArray): AbrFeedback? = try {
    val r = WireReader(data)
    val f = AbrFeedback(r.u64(), r.u32(), r.u32(), r.u32())
    r.finish()
    if (f.rttUs !in 0..ABR_MAX_RTT_US) null
    else if (f.decodeP50Us !in 0..ABR_MAX_DECODE_P50_US) null
    else if (f.targetBitrateKbps !in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS) null
    else f
} catch (_: WireFormatException) {
    null
}

internal fun validVideoCodec(codec: Int): Boolean =
    codec == VIDEO_CODEC_H264 || codec == VIDEO_CODEC_H265

internal fun validVideoCodecSupport(s: VideoCodecSupport): Boolean =
    validVideoCodec(s.codec) &&
        s.maxWidth in 1..VIDEO_MAX_DIMENSION &&
        s.maxHeight in 1..VIDEO_MAX_DIMENSION &&
        s.maxFps in 1..VIDEO_MAX_FPS &&
        s.minBitrateKbps in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS &&
        s.maxBitrateKbps in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS &&
        s.minBitrateKbps <= s.maxBitrateKbps

internal fun validVideoCapabilities(c: VideoCapabilities): Boolean {
    if (c.codecs.size > VIDEO_CAPABILITIES_MAX_CODECS) return false
    val seen = HashSet<Int>()
    for (support in c.codecs) {
        if (!validVideoCodecSupport(support)) return false
        if (!seen.add(support.codec)) return false
    }
    return true
}

internal fun validVideoSettings(s: VideoSettings): Boolean =
    validVideoCodec(s.codec) &&
        (s.maxSize == 0 || s.maxSize in VIDEO_MIN_MAX_SIZE..VIDEO_MAX_DIMENSION) &&
        s.maxFps in 1..VIDEO_MAX_FPS &&
        s.bitrateKbps in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS

/** #101 fail-closed negotiation: settings must fit one advertised encoder. */
internal fun videoCapabilitiesSupportSettings(c: VideoCapabilities, s: VideoSettings): Boolean {
    if (!validVideoCapabilities(c) || !validVideoSettings(s)) return false
    val support = c.codecs.firstOrNull { it.codec == s.codec } ?: return false
    if (s.maxFps > support.maxFps) return false
    if (s.bitrateKbps !in support.minBitrateKbps..support.maxBitrateKbps) return false
    if (s.maxSize != 0 && s.maxSize > maxOf(support.maxWidth, support.maxHeight)) return false
    return true
}

internal fun encodeVideoCapabilities(c: VideoCapabilities): ByteArray? {
    if (!validVideoCapabilities(c)) return null
    return WireWriter().apply {
        u64(c.codecs.size.toLong())
        for (support in c.codecs) {
            u8(support.codec)
            u32(support.maxWidth)
            u32(support.maxHeight)
            u16(support.maxFps)
            u32(support.minBitrateKbps)
            u32(support.maxBitrateKbps)
        }
    }.toByteArray()
}

internal fun decodeVideoCapabilities(data: ByteArray): VideoCapabilities? = try {
    val r = WireReader(data)
    val count = r.u64()
    if (count < 0 || count > VIDEO_CAPABILITIES_MAX_CODECS.toLong()) null
    else {
        val codecs = ArrayList<VideoCodecSupport>(count.toInt())
        for (i in 0 until count.toInt()) {
            codecs += VideoCodecSupport(
                codec = r.u8(),
                maxWidth = r.u32(),
                maxHeight = r.u32(),
                maxFps = r.u16(),
                minBitrateKbps = r.u32(),
                maxBitrateKbps = r.u32(),
            )
        }
        r.finish()
        VideoCapabilities(codecs).takeIf { validVideoCapabilities(it) }
    }
} catch (_: WireFormatException) {
    null
}

internal fun encodeVideoSettings(s: VideoSettings): ByteArray? {
    if (!validVideoSettings(s)) return null
    return WireWriter().apply {
        u8(s.codec)
        u32(s.maxSize)
        u16(s.maxFps)
        u32(s.bitrateKbps)
    }.toByteArray()
}

internal fun decodeVideoSettings(data: ByteArray): VideoSettings? = try {
    val r = WireReader(data)
    val settings = VideoSettings(
        codec = r.u8(),
        maxSize = r.u32(),
        maxFps = r.u16(),
        bitrateKbps = r.u32(),
    )
    r.finish()
    settings.takeIf { validVideoSettings(it) }
} catch (_: WireFormatException) {
    null
}

private fun unsignedCompare(a: Long, b: Long): Int {
    val x = a xor Long.MIN_VALUE
    val y = b xor Long.MIN_VALUE
    return if (x < y) -1 else if (x > y) 1 else 0
}
