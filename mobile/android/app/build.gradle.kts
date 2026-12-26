plugins {
    id("com.android.application") version "9.3.1"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
}
// Phones use arm64, many TVs are 32-bit and x86_64 is the emulator. -PstreamAbis=x86_64 speeds up local builds.
val streamAbis = (findProperty("streamAbis") as String?)?.split(",")?.map { it.trim() }?.filter { it.isNotEmpty() }
    ?: listOf("arm64-v8a", "armeabi-v7a", "x86_64")
android {
    buildFeatures { prefab = true; compose = true }
    namespace = "local.stream"
    compileSdk = 36
    ndkVersion = "28.2.13676358"
    defaultConfig {
        applicationId = "local.stream.mobile"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.2.0"
        externalNativeBuild { cmake { arguments += "-DANDROID_STL=c++_shared" } }
        ndk { abiFilters += streamAbis }
    }
    externalNativeBuild { cmake { path = file("src/main/cpp/CMakeLists.txt"); version = "3.22.1" } }
}
val rust by tasks.registering(Exec::class) {
    if (System.getProperty("os.name").lowercase().contains("windows")) {
        commandLine(listOf("python", "../../build-core.py", "android") + streamAbis)
    } else {
        commandLine(listOf("python3", "../../build-core.py", "android") + streamAbis)
    }
}
tasks.named("preBuild") { dependsOn(rust) }

dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20180813")
    implementation("com.google.oboe:oboe:1.9.3")
    implementation("androidx.activity:activity:1.10.1")
    implementation("androidx.compose.material3:material3:1.3.2")
    implementation("com.google.zxing:core:3.5.3")
}
