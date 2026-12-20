plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
}

android {
    namespace = "com.openmirror.server"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.openmirror.server"
        minSdk = 23
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        resources {
            // BouncyCastle 1.78 jars share this manifest; only the OSGi
            // header differs and it is unused on Android.
            excludes += "META-INF/versions/9/OSGI-INF/MANIFEST.MF"
        }
    }
}

dependencies {
    implementation(libs.kotlin.stdlib)
    implementation(libs.androidx.activity)
    implementation("org.bouncycastle:bcprov-jdk18on:1.78.1")
    // Phase 2e LAN QUIC server (pure-Java QUIC, Blueprint §3) + bcpkix for
    // the in-memory self-signed EC certificate kwik requires.
    implementation("tech.kwik:kwik:0.10.3")
    implementation("org.bouncycastle:bcpkix-jdk18on:1.78.1")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20231013")
}
