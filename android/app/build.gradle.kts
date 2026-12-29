plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.openmirror.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.openmirror.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.3.0"
    }
}

dependencies {
    // Added as the mirror core is implemented; keep dependencies minimal.
}
