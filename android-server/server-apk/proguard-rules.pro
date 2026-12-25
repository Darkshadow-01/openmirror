# kwik's ChaCha20 header-protection path references this JDK/Android 28+
# class even when the QUIC connection uses AES-GCM. It is absent from older
# Android boot classpaths and R8's library model, so suppress the warning.
-dontwarn javax.crypto.spec.ChaCha20ParameterSpec
