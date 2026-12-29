# kwik references ChaCha20ParameterSpec (API 28+) only for the optional
# TLS_CHACHA20_POLY1305_SHA256 suite; AES-GCM is negotiated on our path and
# ChaCha20 is covered by the API 28+ LAN gate in QuicLanServer.
-dontwarn javax.crypto.spec.ChaCha20ParameterSpec
