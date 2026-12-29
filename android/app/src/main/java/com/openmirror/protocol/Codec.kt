package com.openmirror.protocol

import java.util.Base64

internal fun b64UrlEncode(bytes: ByteArray): String =
    Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

internal fun b64UrlDecode(text: String): ByteArray =
    try {
        Base64.getUrlDecoder().decode(text)
    } catch (e: IllegalArgumentException) {
        throw ProtocolException("invalid base64url: ${e.message}", e)
    }
