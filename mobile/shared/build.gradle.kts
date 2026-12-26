import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.kotlin.multiplatform)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.compose.multiplatform)
    alias(libs.plugins.android.kmp.library)
}

// Recorded by the Rust tests of creso-remote (see src/server/tests/api_fixtures.rs there).
val apiFixtures: Directory =
    rootProject.layout.projectDirectory.dir("../crates/creso-remote/tests/api-fixtures")

kotlin {
    android {
        namespace = "dev.creso.edit.shared"
        compileSdk { version = release(37) { minorApiLevel = 1 } }
        minSdk = 26
        compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
        androidResources { enable = true }
        withHostTest {}
    }

    // The iOS app does not exist yet. The targets keep the shared code ready for it.
    listOf(iosArm64(), iosSimulatorArm64()).forEach { target ->
        target.binaries.framework {
            baseName = "Shared"
            isStatic = true
        }
    }

    compilerOptions { allWarningsAsErrors.set(true) }

    sourceSets {
        commonMain.dependencies {
            api(libs.compose.runtime)
            api(libs.compose.foundation)
            api(libs.compose.material3)
            api(libs.compose.ui)
            api(libs.coroutines.core)
            implementation(libs.compose.resources)
            implementation(libs.datetime)
            implementation(libs.ktor.client.core)
            implementation(libs.ktor.client.websockets)
            implementation(libs.navigationevent.compose)
            implementation(libs.serialization.json)
        }
        // Only the HTTP engine differs by system; there is no platform code in this module.
        androidMain.dependencies { implementation(libs.ktor.client.okhttp) }
        iosMain.dependencies { implementation(libs.ktor.client.darwin) }
        commonTest.dependencies {
            implementation(kotlin("test"))
            implementation(libs.coroutines.test)
        }
        getByName("androidHostTest").dependencies {
            implementation(libs.junit)
            implementation(libs.ktor.server.cio)
            implementation(libs.ktor.server.websockets)
        }
    }
}

compose.resources {
    packageOfResClass = "dev.creso.edit.resources"
}

tasks.withType<Test>().configureEach {
    inputs.dir(apiFixtures).withPropertyName("apiFixtures").withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty("creso.apiFixtures", apiFixtures.asFile.absolutePath)
}
