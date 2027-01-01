import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// The release key lives outside the repository (see README.md). Without it the release build stays
// unsigned.
val keystorePath: String? = providers.environmentVariable("CRESO_ANDROID_KEYSTORE").orNull

android {
    namespace = "dev.creso.edit"
    compileSdk { version = release(37) { minorApiLevel = 1 } }

    defaultConfig {
        // Final: an installed app only updates to one with the same ID and signing key.
        applicationId = "dev.creso.edit"
        minSdk = 26
        targetSdk = 37
        versionCode = 6
        versionName = "1.2.2"
    }

    signingConfigs {
        if (keystorePath != null) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = providers.environmentVariable("CRESO_ANDROID_KEYSTORE_PASSWORD").orNull
                keyAlias = providers.environmentVariable("CRESO_ANDROID_KEY_ALIAS").orNull
                keyPassword = providers.environmentVariable("CRESO_ANDROID_KEY_PASSWORD").orNull
            }
        }
    }

    buildTypes {
        debug {
            // Installs next to the release app, so testing never touches its data.
            applicationIdSuffix = ".debug"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release")
        }
    }

    // Smart Connect, a test: only where `smart-connect/build.sh` ran, and never in a release.
    sourceSets.getByName("debug").jniLibs.directories.add("../smart-connect/build/jniLibs")

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures { compose = true }

    lint {
        warningsAsErrors = true
        // Newer versions of tools and libraries appear at any time; an update is its own change.
        disable += setOf("GradleDependency", "AndroidGradlePluginVersion", "NewerVersionAvailable")
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
        allWarningsAsErrors.set(true)
    }
}

dependencies {
    implementation(project(":shared"))
    implementation(libs.activity.compose)
    implementation(libs.androidx.core)
    implementation(libs.androidx.exifinterface)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.coroutines.android)
    implementation(libs.zxing.core)
    debugImplementation(libs.ktor.client.okhttp)
}
