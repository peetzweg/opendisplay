import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val versionPropsFile = rootProject.layout.projectDirectory.file("version.properties")
val versionPropsText = providers.fileContents(versionPropsFile).asText.orNull
    ?: error("Missing ${versionPropsFile.asFile.path}; Android release version must be tracked in Android/version.properties.")
val versionProps = Properties().apply {
    versionPropsText.reader().use { load(it) }
}
val trackedVersionName = versionProps.getProperty("versionName")?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: error("Missing versionName in ${versionPropsFile.asFile.path}")
val trackedVersionCode = versionProps.getProperty("versionCode")?.trim()?.toIntOrNull()
    ?.takeIf { it > 0 }
    ?: error("Missing or invalid versionCode in ${versionPropsFile.asFile.path}")

android {
    namespace = "app.opendisplay.android"
    compileSdk = 36
    // Match the SDK build tools used for alignment and signing in CI.
    buildToolsVersion = "35.0.0"

    defaultConfig {
        applicationId = "com.peetzweg.opendisplay"
        // Google Play rejects bundles below API 24 (its automatic protection
        // requires it), so Play builds pass -PappMinSdk=24. The GitHub APK
        // keeps 21 for Android 5 and 6 devices.
        minSdk = (findProperty("appMinSdk") as String?)?.toInt() ?: 21
        targetSdk = 36
        // Read from Android/version.properties (updated by the release PR) so a
        // plain `./gradlew assembleRelease` on a tag builds the release version.
        // Keep -PappVersionCode as an optional override for manual Google Play
        // re-uploads (rebuild > 0).
        versionCode = (findProperty("appVersionCode") as String?)?.let { raw ->
            raw.trim().toIntOrNull()?.takeIf { it > 0 }
                ?: error("Invalid -PappVersionCode=$raw; expected a positive integer.")
        } ?: trackedVersionCode
        versionName = trackedVersionName
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            resValue("string", "app_name", "OpenDisplay Dev")
        }
        release {
            isMinifyEnabled = false
            resValue("string", "app_name", "OpenDisplay")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    testOptions {
        unitTests.isReturnDefaultValues = true
    }
    dependenciesInfo {
        // Omit the Google Play dependency-metadata block from APKs (checked by
        // F-Droid); leave includeInBundle untouched for the Play App Bundle.
        includeInApk = false
    }
}

dependencies {
    // Off-the-shelf Android UI for the receiver's own screens (settings,
    // onboarding, log), the counterpart of SwiftUI's Form/sheet on iOS.
    // All three still support minSdk 21.
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.preference:preference:1.2.1")
    // android.jar only stubs org.json; JVM unit tests need the real thing.
    testImplementation("org.json:json:20240303")
    testImplementation("junit:junit:4.13.2")
}
