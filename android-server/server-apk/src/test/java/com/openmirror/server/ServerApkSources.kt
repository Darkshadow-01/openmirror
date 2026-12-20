package com.openmirror.server

import java.io.File

/**
 * Resolve server-apk source files for source-contract tests — the Kotlin
 * counterpart of crates/core/tests/android_wire_contract.rs (which asserts
 * the same kinds of markers from the Rust side inside `cargo test`).
 *
 * Walks up from the test JVM's working dir so it works whether Gradle runs
 * the tests from the module dir (android-server/server-apk) or the repo root.
 */
internal fun serverApkSource(relative: String): String {
    val file = File(serverApkDir(), relative)
    check(file.isFile) { "missing server-apk source: $file" }
    return file.readText()
}

private fun serverApkDir(): File {
    val nested = "android-server/server-apk"
    var dir: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
    repeat(10) {
        val cur = dir ?: return@repeat
        if (File(cur, "src/main/AndroidManifest.xml").isFile) return cur
        if (File(cur, "$nested/src/main/AndroidManifest.xml").isFile) return File(cur, nested)
        dir = cur.parentFile
    }
    error("server-apk module dir not found above ${System.getProperty("user.dir")}")
}
