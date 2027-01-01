import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.konan.target.HostManager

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

// Smart Connect in Rust. `build-ios.sh` there builds it for the iPhone.
val smartConnect: Directory = rootProject.layout.projectDirectory.dir("smart-connect")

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
    listOf(iosArm64() to "aarch64-apple-ios", iosSimulatorArm64() to "aarch64-apple-ios-sim").forEach { (target, rustTarget) ->
        // The native library of Smart Connect becomes a part of the framework.
        val library = smartConnect.dir("build/ios/$rustTarget")
        val build = tasks.register<Exec>("buildSmartConnect${target.name.replaceFirstChar(Char::uppercase)}") {
            description = "Builds the native library of Smart Connect for $rustTarget"
            onlyIf("it needs a Mac") { HostManager.hostIsMac }
            // Both may install the same toolchain.
            mustRunAfter(tasks.withType<Exec>().matching { it.name == "buildSmartConnectIosArm64" && it.name != name })
            // Cargo knows best whether something changed.
            outputs.upToDateWhen { false }
            commandLine(smartConnect.file("build-ios.sh").asFile.path, rustTarget)
        }
        target.compilations.getByName("main").cinterops.register("cresoSmart") {
            definitionFile.set(project.file("src/iosMain/cinterop/cresoSmart.def"))
            includeDirs(smartConnect.dir("include"))
            extraOpts("-libraryPath", library.asFile.path)
            tasks.named(interopProcessingTaskName) {
                dependsOn(build)
                inputs.files(library.file("libcreso_smart.a")).withPropertyName("library")
            }
        }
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
            implementation(libs.ktor.http.cio)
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
