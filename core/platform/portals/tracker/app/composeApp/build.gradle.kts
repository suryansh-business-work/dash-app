import io.gitlab.arturbosch.detekt.Detekt
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// Time Tracker for Android and iOS: the phone app of the Time Tracker portal (core/platform/portals/tracker). It speaks the
// portal's device API (../../DEVICE_API.md) like the desktop app, with the shared DashApp theme from sdui-compose.
plugins {
    alias(libs.plugins.kotlin.multiplatform)
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.multiplatform)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.kover)
    alias(libs.plugins.detekt)
}

kotlin {
    androidTarget { compilerOptions { jvmTarget.set(JvmTarget.JVM_17) } }
    // Host target for the shared tests only (Compose UI tests and Kover on the JVM, no emulator). Nothing ships for it.
    jvm { compilerOptions { jvmTarget.set(JvmTarget.JVM_17) } }
    listOf(iosArm64(), iosSimulatorArm64()).forEach { target ->
        target.binaries.framework {
            baseName = "ComposeApp"
            isStatic = true
        }
    }

    sourceSets {
        commonMain.dependencies {
            implementation(project(":sdui-compose"))
            implementation(libs.ktor.client.core)
            implementation(libs.kotlinx.coroutines.core)
            implementation(libs.kotlinx.serialization.json)
        }
        androidMain.dependencies {
            implementation(libs.androidx.activity.compose)
            implementation(libs.androidx.core.splashscreen)
            implementation(libs.ktor.client.okhttp)
        }
        iosMain.dependencies {
            implementation(libs.ktor.client.darwin)
        }
        jvmMain.dependencies {
            implementation(libs.ktor.client.okhttp)
        }
        commonTest.dependencies {
            implementation(libs.kotlin.test)
            implementation(libs.kotlinx.coroutines.test)
            implementation(libs.ktor.client.mock)
            implementation(libs.compose.ui.test)
        }
        jvmTest.dependencies {
            implementation(libs.kotlinx.coroutines.swing)
            implementation(compose.desktop.currentOs)
        }
    }
}

android {
    namespace = "cloud.dashapp.tracker"
    compileSdk = libs.versions.android.compileSdk.get().toInt()

    defaultConfig {
        applicationId = "cloud.dashapp.tracker"
        minSdk = libs.versions.android.minSdk.get().toInt()
        targetSdk = libs.versions.android.targetSdk.get().toInt()
        versionName = providers.gradleProperty("APP_VERSION_NAME").get()
        versionCode = providers.gradleProperty("APP_BUILD_NUMBER").orElse("1").get().toInt()
    }

    buildFeatures {
        buildConfig = true
    }

    // Release signing comes from the environment; without it the release build is unsigned.
    val keystorePath = System.getenv("ANDROID_KEYSTORE_PATH")
    signingConfigs {
        if (!keystorePath.isNullOrBlank()) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        getByName("release") {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        resources { excludes += "/META-INF/{AL2.0,LGPL2.1,INDEX.LIST,io.netty.versions.properties}" }
    }
}

kover {
    reports {
        filters {
            excludes {
                // Platform code that needs a phone: entry points, the Keystore and Keychain, the foreground service, screen
                // capture and the camera. The rules they follow live in the shared classes.
                classes(
                    "cloud.dashapp.tracker.BuildConfig",
                    "cloud.dashapp.tracker.MainActivity*",
                    "cloud.dashapp.tracker.AndroidPlatform*",
                    "cloud.dashapp.tracker.TrackerProcess*",
                    "cloud.dashapp.tracker.KeystoreStore",
                    "cloud.dashapp.tracker.KeepAliveService*",
                    "cloud.dashapp.tracker.ScreenCapture*",
                    "cloud.dashapp.tracker.FrontCamera*",
                    "cloud.dashapp.tracker.Pictures*",
                    "cloud.dashapp.tracker.MainViewControllerKt",
                    "cloud.dashapp.tracker.IosPlatform*",
                    "cloud.dashapp.tracker.KeychainStore",
                )
                // Composables: covered by the UI tests in jvmTest; the rules live in plain classes.
                annotatedBy("androidx.compose.runtime.Composable")
            }
        }
        verify {
            rule {
                bound { minValue = 85 }
            }
        }
    }
}

detekt {
    buildUponDefaultConfig = true
    config.setFrom(rootProject.file("config/detekt/detekt.yml"))
    source.setFrom(files("src"))
}

tasks.withType<Detekt>().configureEach {
    include("**/*.kt")
    jvmTarget = "17"
}
