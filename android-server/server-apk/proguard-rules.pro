# kwik's ChaCha20 header-protection path references this JDK/Android 28+
# class even when the QUIC connection uses AES-GCM. It is absent from older
# Android boot classpaths and R8's library model, so suppress the warning.
-dontwarn javax.crypto.spec.ChaCha20ParameterSpec

# R8 8.2 enum unboxing turns CryptoServicePurpose into a primitive int but
# leaves an `instanceof` check in inlined DefaultServiceProperties, producing
# an invalid dex (VerifyError on Android 14). Keep the enum as a class.
-keep class org.bouncycastle.crypto.CryptoServicePurpose { *; }
