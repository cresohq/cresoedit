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

val repository: Directory = rootProject.layout.projectDirectory.dir("..")
val licenses = listOf("LICENSE", "mobile/LICENSE", "licenses/Lucide.txt").map(repository::file)

kotlin {
    android {
        namespace = "dev.creso.edit.shared"
        compileSdk { version = release(37) { minorApiLevel = 1 } }
        minSdk = 26
        compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
        androidResources { enable = true }
        withHostTest {}
    }

    // `iosApp` links this framework; Xcode builds it through `iosApp/build-shared.sh`.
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
        // The Android implementations of `platform` are in `androidApp`, the ones for iOS in `iosMain`.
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
    // The app shows copies of these; a test compares them.
    inputs.files(licenses).withPropertyName("licenses").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir("src/commonMain/composeResources/files/licenses").withPropertyName("licenseTexts")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty("creso.repository", repository.asFile.absolutePath)
}
