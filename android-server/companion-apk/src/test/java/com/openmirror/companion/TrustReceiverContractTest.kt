package com.openmirror.companion

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * F1 (appsec 🔴, mirrored from server-apk's TrustReceiverContractTest):
 * trust-grant receiver spoofability — source contract for the wiring that
 * stops a third-party app from granting itself remote control over this
 * phone. The companion previously shipped the G1④ receiver with NO
 * permission on API 26–32 (minSdk 26 keeps that path live): any locally
 * installed app could broadcast ACTION_TRUST_DESKTOP → trustCurrentDesktop()
 * → TOFU pin + controlAuthorized=true, bypassing the SAS confirmation that
 * gates remote input injection.
 *
 * Trust-grant flow under contract:
 *  notification "Trust" action → PendingIntent broadcast
 *  ACTION_TRUST_DESKTOP (same app, holds the signature permission) →
 *  trustReceiver (onCreate, permission-gated pre-33 / not-exported on 33+) →
 *  MirrorService.trustReceiver → QuicServer.trustCurrentDesktop().
 *
 * Spoofable ingresses this locks down:
 *  1. pre-API 33 `registerReceiver(trustReceiver, filter)` was exported —
 *     any app could send TRUST_DESKTOP → signature permission now;
 *  2. `MirrorService android:exported="true"` — any app could start/stop
 *     the service with forged extras → exported=false (already held; pinned
 *     here so it can't regress);
 *  3. registration hygiene: exactly one registration site (two API branches)
 *     in onCreate, never re-registered in onStartCommand, unregistered in
 *     onDestroy (the server-apk G1④ guard, mirrored).
 */
class TrustReceiverContractTest {

    private val manifest: String by lazy {
        companionApkSource("src/main/AndroidManifest.xml")
    }
    private val service: String by lazy {
        companionApkSource("src/main/java/com/openmirror/companion/MirrorService.kt")
    }

    @Test
    fun manifestDeclaresSignaturePermissionForTrustBroadcast() {
        // substringAfter skips <uses-permission ...> (no literal "<permission").
        val perm = manifest.substringAfter("<permission", missingDelimiterValue = "")
            .substringBefore("/>")
        assertTrue("manifest must declare <permission>", perm.isNotEmpty())
        assertTrue(
            "permission name must match MirrorService.TRUST_PERMISSION",
            perm.contains("com.openmirror.companion.permission.TRUST"),
        )
        assertTrue(
            "protectionLevel must be signature (same-key apps only)",
            perm.contains("protectionLevel=\"signature\""),
        )
    }

    @Test
    fun manifestRequestsItsOwnTrustPermission() {
        // Same-app senders (the notification PendingIntent at
        // MirrorService.createNotification) must hold it too — signature
        // match makes the grant install-time automatic for us.
        assertTrue(
            "must <uses-permission> the TRUST permission we enforce",
            manifest.contains(
                "<uses-permission android:name=\"com.openmirror.companion.permission.TRUST\" />",
            ),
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
            service.contains("TRUST_PERMISSION = \"com.openmirror.companion.permission.TRUST\""),
        )
        assertFalse(
            "the permissionless pre-33 registration must not come back",
            service.contains("registerReceiver(trustReceiver, filter)\n"),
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

        // Exactly one registration site (two API branches) inside onCreate.
        val registered = Regex("registerReceiver\\(trustReceiver").findAll(createBlock).count()
        assertTrue(
            "expected the two API branches of ONE registration in onCreate, found $registered",
            registered == 2,
        )
        assertFalse(
            "onStartCommand must not re-register the receiver",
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
