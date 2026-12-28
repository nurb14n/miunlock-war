plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val keystoreFile = System.getenv("ANDROID_KEYSTORE_PATH")
    ?.takeIf { it.isNotBlank() }
    ?.let { file(it) }
val hasReleaseKeystore = keystoreFile?.exists() == true

// Build release manual tanpa signing env diam-diam menghasilkan APK unsigned
// dengan versionCode 1/versionName 0.3.0. Gagalkan lebih awal agar tidak
// terpublikasi tanpa disadari; debug dan task non-release tetap aman.
listOf("assembleRelease", "bundleRelease", "lintRelease").forEach { taskName ->
    tasks.matching { it.name == taskName }.configureEach {
        doFirst {
            check(hasReleaseKeystore) {
                "Signing release belum dikonfigurasi: set ANDROID_KEYSTORE_PATH ke keystore release, " +
                    "lalu ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS, dan ANDROID_KEY_PASSWORD."
            }
            check(!System.getenv("ANDROID_VERSION_CODE").isNullOrBlank()) {
                "ANDROID_VERSION_CODE wajib diset untuk build release (script: scripts/release-local.sh)."
            }
            check(!System.getenv("ANDROID_VERSION_NAME").isNullOrBlank()) {
                "ANDROID_VERSION_NAME wajib diset untuk build release (script: scripts/release-local.sh)."
            }
        }
    }
}

android {
    namespace = "id.miwar.login"
    // Compose BOM 2026.12.00 mensyaratkan compileSdk 37.1+.
    compileSdk = 37
    compileSdkMinor = 2

    defaultConfig {
        applicationId = "id.miwar.login"
        minSdk = 24
        targetSdk = 37
        versionCode = (System.getenv("ANDROID_VERSION_CODE") ?: "1").toInt()
        versionName = System.getenv("ANDROID_VERSION_NAME") ?: "0.3.0"
    }

    signingConfigs {
        if (hasReleaseKeystore) {
            create("release") {
                storeFile = keystoreFile
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            if (hasReleaseKeystore) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.core:core-ktx:1.20.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    implementation("com.google.zxing:core:3.5.3")
    debugImplementation("androidx.compose.ui:ui-tooling")
}
