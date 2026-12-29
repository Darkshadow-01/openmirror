package com.openmirror.protocol

// Protocol, framing, crypto, and handshake failures share one checked exception type.
class ProtocolException(message: String, cause: Throwable? = null) : Exception(message, cause)
