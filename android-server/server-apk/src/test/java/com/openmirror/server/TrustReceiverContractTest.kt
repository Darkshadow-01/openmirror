package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * F1 (appsec 🔴): trust-grant receiver spoofability — source contract for the
 * wiring that stops a third-party app from granting itself remote control.
 * Same guard style as crates/core/tests/android_wire_contract.rs, implemented
 * in Kotlin under server-apk/src/test (crates/ is never touched here).
 *
 * Trust-grant flow under contract:
 *  PermissionActivity (exported launcher, same app) → system projection
 *  consent dialog → startForegroundService(MirrorService,
 *  EXTRA_RESULT_CODE/EXTRA_RESULT_DATA) → desktop completes handshake →
 *  SAS notification "Trust" action → PendingIntent broadcast
 *  ACTION_TRUST_DESKTOP → trustReceiver → SocketServer.trustCurrentDesktop().
 *
 * Spoofable ingresses this locks down:
 *  1. pre-API 33 `registerReceiver(trustReceiver, filter)` was exported —
 *     any app could send TRUST_DESKTOP (Intent.setPackage on the sender side
 *     protects nothing on the receiving side) → signature permission now;
 *  2. `MirrorService android:exported="true"` — any app could start the
 *     service with forged EXTRA_RESULT_CODE/EXTRA_RESULT_DATA (and stopSelf
 *     it via the no-extras path) → exported=false (only PermissionActivity,
 *     same app, starts it; the system restarts sticky services itself);
 *  3. G1④: registration moved to onCreate so a restart path can never
 *     re-register the same receiver (duplicate delivery / IllegalArgumentException).
 */
class TrustReceiverContractTest {

    private val manifest: String by lazy {
        serverApkSource("src/main/AndroidManifest.xml")
    }
    private val service: String by lazy {
        serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
    }

    @Test
    fun manifestDeclaresSignaturePermissionForTrustBroadcast() {
        // substringAfter skips <uses-permission ...> (no literal "<permission").
        val perm = manifest.substringAfter("<permission", missingDelimiterValue = "")
            .substringBefore("/>")
        assertTrue("manifest must declare <permission>", perm.isNotEmpty())
        assertTrue(
            "permission name must match MirrorService.TRUST_PERMISSION",
            perm.contains("com.openmirror.server.permission.TRUST"),
        )
        assertTrue(
            "protectionLevel must be signature (same-key apps only)",
            perm.contains("protectionLevel=\"signature\""),
        )
    }

    @Test
    fun manifestRequestsItsOwnTrustPermission() {
        // Same-app senders (the notification PendingIntent) must hold it too —
        // signature match makes the grant install-time automatic for us.
        assertTrue(
            "must <uses-permission> the TRUST permission we enforce",
            manifest.contains("<uses-permission android:name=\"com.openmirror.server.permission.TRUST\" />"),
        )
    }

    @Test
    fun mirrorServiceIsNotExported() {
        val svc = manifest.substringAfter("android:name=\".MirrorService\"")
            .substringBefore("</service>")
        assertTrue("service element not found in manifest", svc.isNotEmpty())
        assertTrue(
            "service must not be startable by other apps",
            svc.contains("android:exported=\"false\""),
        )
        assertFalse(
            "exported=true reopens the forged-extra service ingress",
            svc.contains("android:exported=\"true\""),
        )
    }

    @Test
    fun pre33TrustReceiverRegisteredWithSignaturePermission() {
        assertTrue(
            "pre-API 33 registration must pass the signature permission",
            service.contains("registerReceiver(trustReceiver, filter, TRUST_PERMISSION, null)"),
        )
        assertTrue(
            "TRUST_PERMISSION must match the manifest-declared name",
            service.contains("TRUST_PERMISSION = \"com.openmirror.server.permission.TRUST\""),
        )
    }

    @Test
    fun api33TrustReceiverRegisteredNotExported() {
        assertTrue(
            "API 33+ registration must use RECEIVER_NOT_EXPORTED",
            service.contains("registerReceiver(trustReceiver, filter, Context.RECEIVER_NOT_EXPORTED)"),
        )
    }

    @Test
    fun trustReceiverRegisteredOnceInOnCreateNeverInOnStartCommand() {
        val onCreateAt = service.indexOf("override fun onCreate")
        val onStartAt = service.indexOf("override fun onStartCommand")
        val onDestroyAt = service.indexOf("override fun onDestroy")
        assertTrue(
            "unexpected override order",
            onCreateAt in 0 until onStartAt && onStartAt < onDestroyAt,
        )

        val createBlock = service.substring(onCreateAt, onStartAt)
        val startBlock = service.substring(onStartAt, onDestroyAt)

        // G1④: exactly one registration site (two API branches) inside onCreate.
        val registered = Regex("registerReceiver\\(trustReceiver").findAll(createBlock).count()
        assertTrue(
            "expected the two API branches of ONE registration in onCreate, found $registered",
            registered == 2,
        )
        assertFalse(
            "G1④: onStartCommand must not re-register the receiver",
            startBlock.contains("registerReceiver(trustReceiver"),
        )
    }

    @Test
    fun trustReceiverUnregisteredInOnDestroy() {
        val unregAt = service.indexOf("unregisterReceiver(trustReceiver)")
        assertTrue("receiver must be unregistered", unregAt > 0)
        assertTrue(
            "unregister must live in onDestroy",
            service.indexOf("override fun onDestroy") < unregAt,
        )
    }
}
