package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Phase 2g (#69): permission-denied paths for the Android capture prompt.
 *
 * PermissionActivity needs an Android runtime, so this is a source contract
 * test (same pattern as TrustReceiverContractTest): denying notification or
 * audio permission must still continue to screen capture, and denying the
 * MediaProjection consent must finish without starting MirrorService.
 */
class PermissionDeniedContractTest {

    private val source = serverApkSource(
        "src/main/java/com/openmirror/server/PermissionActivity.kt",
    )
    private val normalized = source.replace(Regex("\\s+"), " ")

    private fun launcherBlock(name: String): String {
        val start = source.indexOf("private val $name = registerForActivityResult(")
        require(start >= 0) { "missing launcher $name" }
        val end = source.indexOf("\n\n", start)
        require(end > start) { "unterminated launcher $name" }
        return source.substring(start, end).replace(Regex("\\s+"), " ")
    }

    @Test
    fun notificationPermissionDenialStillRequestsAudioAndProjection() {
        val block = launcherBlock("notificationPermissionLauncher")
        assertTrue(block, block.contains("{ requestAudioThenProjection() }"))
        assertFalse(block, block.contains("finish()"))
    }

    @Test
    fun audioPermissionDenialStillStartsScreenProjection() {
        val block = launcherBlock("audioPermissionLauncher")
        assertTrue(block, block.contains("{ startProjection() }"))
        assertFalse(block, block.contains("finish()"))
        // Audio is optional: denial lands in the else branch to projection.
        assertTrue(
            normalized,
            normalized.contains(
                "audioPermissionLauncher.launch(android.Manifest.permission.RECORD_AUDIO) } else { startProjection() }",
            ),
        )
    }

    @Test
    fun projectionConsentDenialFinishesWithoutStartingMirrorService() {
        val block = launcherBlock("permissionLauncher")
        assertTrue(block, block.contains("\"permission denied or cancelled\""))
        val deniedBranch = block.substringAfter("} else {")
        assertTrue(deniedBranch, deniedBranch.contains("finish()"))
        assertFalse(deniedBranch, deniedBranch.contains("startForegroundService"))
    }
}
