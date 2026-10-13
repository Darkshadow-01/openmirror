package com.openmirror.companion

import java.io.File

/**
 * Resolve companion-apk source files for source-contract tests — the Kotlin
 * counterpart of crates/core/tests/android_wire_contract.rs (which asserts
 * the same kinds of markers from the Rust side inside `cargo test`).
 * Mirrors server-apk's ServerApkSources.kt; crates/ is never touched here.
 *
 * Walks up from the test JVM's working dir so it works whether Gradle runs
 * the tests from the module dir (android-server/companion-apk) or the repo root.
 */
internal fun companionApkSource(relative: String): String {
    val file = File(companionApkDir(), relative)
    check(file.isFile) { "missing companion-apk source: $file" }
    return file.readText()
}

private fun companionApkDir(): File {
    val nested = "android-server/companion-apk"
    var dir: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
    repeat(10) {
        val cur = dir ?: return@repeat
        if (File(cur, "src/main/AndroidManifest.xml").isFile) return cur
        if (File(cur, "$nested/src/main/AndroidManifest.xml").isFile) return File(cur, nested)
        dir = cur.parentFile
    }
    error("companion-apk module dir not found above ${System.getProperty("user.dir")}")
}
