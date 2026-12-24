plugins {
    id("com.android.application") version "9.0.0"
}

android {
    namespace = "io.github.spreadsheets600.tincan"
    compileSdk { version = release(37) { minorApiLevel = 0 } }
    defaultConfig {
        applicationId = "io.github.spreadsheets600.tincan"
        minSdk = 30
        targetSdk = 36
        versionCode = providers.environmentVariable("GITHUB_RUN_NUMBER").getOrElse("1").toInt()
        versionName = file("../Cargo.toml").readLines().first { it.startsWith("version") }.split('"')[1]
        ndk { abiFilters += providers.gradleProperty("abi").getOrElse("arm64-v8a") }
    }
    val keystore = providers.environmentVariable("TINCAN_KEYSTORE").orNull
    if (keystore != null) {
        signingConfigs.getByName("debug") {
            storeFile = file(keystore)
            storeType = "PKCS12"
            storePassword = providers.environmentVariable("TINCAN_KEYSTORE_PASSWORD").get()
            keyAlias = "tincan"
            keyPassword = storePassword
        }
    }
    buildTypes.getByName("release") { signingConfig = signingConfigs.getByName("debug") }
    sourceSets["main"].java.directories += "../vendor/gpui-mobile/src/android/java"
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint {
        abortOnError = false
        checkReleaseBuilds = false
    }
}

dependencies {
    implementation("androidx.core:core-splashscreen:1.0.1")
}
