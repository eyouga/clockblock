// The Rust core (../../mobile) is built with cargo-ndk and its Kotlin
// bindings generated with uniffi-bindgen before Kotlin compiles. Run inside
// `nix develop` (repository root) so cargo and cargo-ndk are on the PATH.

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val repoRoot: File = rootDir.resolve("../..").canonicalFile
val rustAbis = (findProperty("clockblock.abis") as String? ?: "arm64-v8a").split(",")
val rustProfile = if (findProperty("clockblock.rustDebug") == "true") "dev" else "release"
// Dev mode in a release build, for alpha testing (ADR 0036). Debug Rust
// builds (clockblock.rustDebug) always have it.
val rustDevMode = findProperty("clockblock.dev") == "true"
// One version for the daemon, the server and the apps: the workspace's.
val appVersion = Regex("(?m)^version = \"(\\d+)\\.(\\d+)\\.(\\d+)\"").find(repoRoot.resolve("Cargo.toml").readText())!!
    .groupValues.drop(1).map { it.toInt() }
// The key the published APK is signed with (ADR 0044). Without it, this
// computer's debug key: such builds can't replace a published one.
val publishKey: String? = System.getenv("CLOCKBLOCK_ANDROID_KEYSTORE")
val jniOut = layout.projectDirectory.dir("src/main/jniLibs")
val bindingsOut = layout.buildDirectory.dir("generated/uniffi/kotlin")

android {
    namespace = "org.clockblock.android"
    compileSdk = 36
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "org.clockblock.android"
        minSdk = 26
        targetSdk = 36
        versionCode = appVersion.let { (major, minor, patch) -> major * 1_000_000 + minor * 1_000 + patch }
        versionName = appVersion.joinToString(".")
        ndk { abiFilters += rustAbis }
    }

    signingConfigs {
        publishKey?.let { path ->
            create("publish") {
                storeFile = file(path)
                storePassword = System.getenv("CLOCKBLOCK_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = "clockblock"
                keyPassword = storePassword
            }
        }
    }
    buildTypes {
        release {
            // Shrinks the icon library; keeps JNA and the bindings (reflection).
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName(if (publishKey == null) "debug" else "publish")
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
    sourceSets["main"].java.srcDir(bindingsOut)
    packaging { jniLibs { keepDebugSymbols += "**/*.so" } }
}

kotlin { jvmToolchain(17) }

val cargoBuild by tasks.registering(Exec::class) {
    description = "Builds the Rust core for Android with cargo-ndk."
    workingDir = repoRoot
    val ndk = androidComponents.sdkComponents.ndkDirectory
    inputs.dir(repoRoot.resolve("mobile/src"))
    inputs.dir(repoRoot.resolve("core/src"))
    inputs.dir(repoRoot.resolve("core/presets"))
    inputs.dir(repoRoot.resolve("model/src"))
    outputs.dir(jniOut)
    doFirst {
        environment("ANDROID_NDK_HOME", ndk.get().asFile.absolutePath)
    }
    val args = mutableListOf("cargo", "ndk")
    rustAbis.forEach { args += listOf("-t", it) }
    args += listOf("--platform", "26", "-o", jniOut.asFile.absolutePath, "build", "-p", "clockblock-mobile")
    if (rustProfile == "release") args += "--release"
    if (rustDevMode) args += listOf("--features", "clockblock-core/dev-mode")
    commandLine(args)
}

val uniffiBindings by tasks.registering(Exec::class) {
    description = "Generates the Kotlin bindings of the Rust core."
    workingDir = repoRoot
    inputs.dir(repoRoot.resolve("mobile/src"))
    outputs.dir(bindingsOut)
    val hostLib = repoRoot.resolve(
        "target/debug/" + if (System.getProperty("os.name").startsWith("Mac")) "libclockblock_mobile.dylib" else "libclockblock_mobile.so"
    )
    commandLine(
        "sh", "-c",
        "cargo build -q -p clockblock-mobile && " +
            "cargo run -q -p clockblock-mobile --features bindgen --bin uniffi-bindgen -- generate " +
            "--library '$hostLib' --language kotlin --no-format --out-dir '${bindingsOut.get().asFile.absolutePath}'",
    )
}

tasks.named("preBuild") { dependsOn(cargoBuild, uniffiBindings) }

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.06.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.9.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.1")
    implementation("androidx.core:core-ktx:1.16.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.8.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    // Pauses: a live picture and codes (ADR 0048). No Google Play services.
    val camerax = "1.6.2"
    implementation("androidx.camera:camera-camera2:$camerax")
    implementation("androidx.camera:camera-lifecycle:$camerax")
    implementation("androidx.camera:camera-view:$camerax")
    implementation("com.google.zxing:core:3.6.0")
    testImplementation("junit:junit:4.13.2")
}
