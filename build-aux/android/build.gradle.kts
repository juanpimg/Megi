plugins {
    id("com.android.application") version "8.6.0"
    kotlin("android") version "2.0.20"
}

android {
    namespace = "org.megi.browser"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.megi.browser"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")
}

// Native engine artifact (`libmegi_webview.so`) built via cargo-ndk from `megi-webview`.
val megiEngineCrate = "megi_webview"
