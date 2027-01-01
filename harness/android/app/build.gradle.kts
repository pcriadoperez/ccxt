plugins {
    id("com.android.application") version "8.13.2"
    id("org.jetbrains.kotlin.android") version "2.2.21"
}

/** The interface the desktop app has too. `node build.mjs` makes it. */
val copyUi by tasks.registering(Sync::class) {
    val built = rootDir.resolve("../dist/ui")
    doFirst { check(built.resolve("phone.html").exists()) { "Run npm run android, it builds the interface first" } }
    from(built) { exclude("*.map", "index.html"); into("ui") }
    into(layout.buildDirectory.dir("ui"))
}

/** The release workflow picks the version. Otherwise it is the desktop app's. 1.2.3 becomes 1002003, because Android only updates to a higher number. */
val release = System.getenv("RELEASE_VERSION")?.ifEmpty { null }
    ?: Regex("\"version\": \"([^\"]+)\"").find(rootDir.resolve("../package.json").readText())!!.groupValues[1]

/** Where updates come from, fixed into the app. Tests build with their own file, as the desktop app's do. */
@Suppress("UNCHECKED_CAST")
val channel = groovy.json.JsonSlurper().parse(file(System.getenv("RELEASE_CONFIG") ?: rootDir.resolve("../release.json"))) as Map<String, Any?>

android {
    namespace = "com.ccxt.phone"
    compileSdk = 36
    defaultConfig {
        applicationId = "com.ccxt.phone"
        minSdk = 30
        targetSdk = 36
        versionCode = release.split(".").fold(0) { n, part -> n * 1000 + part.toInt() }
        versionName = release
        for ((name, key) in mapOf("FEED" to "feed", "PUBLIC_KEY" to "publicKey", "CERTIFICATE" to "androidCertificate")) buildConfigField("String", name, "\"${channel[key] ?: ""}\"")
        manifestPlaceholders["plain"] = "${channel["feed"]}".startsWith("http:") // only the test's own feed is
        // Phones, and the emulator.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    buildFeatures { buildConfig = true }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("ui"))
    // The desktop builds of iroh that its library also carries.
    packaging { resources.excludes += listOf("linux-*/**", "darwin-*/**", "win32-*/**") }
    // CCXT_KEYSTORE keeps one key across machines, so that a new version installs over the old one.
    System.getenv("CCXT_KEYSTORE")?.let { file ->
        signingConfigs["debug"].apply { storeFile = file(file); storePassword = "android"; keyAlias = "androiddebugkey"; keyPassword = "android" }
    }
    buildTypes { release { signingConfig = signingConfigs["debug"] } }
}
tasks.named("preBuild") { dependsOn(copyUi) }
kotlin { compilerOptions { jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17 } }

dependencies {
    implementation("computer.iroh:iroh-android:2.0.0")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
}
