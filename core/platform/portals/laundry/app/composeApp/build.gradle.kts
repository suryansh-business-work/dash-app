import io.gitlab.arturbosch.detekt.Detekt
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// Laundry for Android and iOS: one codebase, three apps (customer, worker, rider). Every page is an SDUI screen of the
// laundry portal (core/platform/portals/laundry/server) rendered with sdui-compose. Android picks the app with a
// product flavour, iOS with the LAUNDRY_FLAVOUR build setting (iosApp/Configuration).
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
    namespace = "cloud.dashapp.laundry"
    compileSdk = libs.versions.android.compileSdk.get().toInt()

    defaultConfig {
        applicationId = "cloud.dashapp.laundry"
        minSdk = libs.versions.android.minSdk.get().toInt()
        targetSdk = libs.versions.android.targetSdk.get().toInt()
        versionName = providers.gradleProperty("APP_VERSION_NAME").get()
        versionCode = providers.gradleProperty("APP_BUILD_NUMBER").orElse("1").get().toInt()
        // The laundry (organization slug) a customer build is made for: -PLAUNDRY_ORG=<slug> or the LAUNDRY_ORG
        // environment variable. Empty asks the customer for their laundry's code. Only slug characters are kept.
        val laundryOrg =
            (providers.gradleProperty("LAUNDRY_ORG").orNull ?: System.getenv("LAUNDRY_ORG") ?: "")
                .lowercase()
                .filter { it in 'a'..'z' || it in '0'..'9' || it == '-' }
        buildConfigField("String", "LAUNDRY_ORG", "\"$laundryOrg\"")
    }

    // BuildConfig.FLAVOR tells the shared code which of the three apps it is.
    buildFeatures {
        buildConfig = true
    }

    // One codebase, three apps: each its own store listing, name and sign-in.
    flavorDimensions += "app"
    productFlavors {
        create("customer") {
            dimension = "app"
            applicationIdSuffix = ".customer"
            manifestPlaceholders["appName"] = "Laundry"
        }
        create("worker") {
            dimension = "app"
            applicationIdSuffix = ".worker"
            manifestPlaceholders["appName"] = "Laundry Worker"
        }
        create("rider") {
            dimension = "app"
            applicationIdSuffix = ".rider"
            manifestPlaceholders["appName"] = "Laundry Rider"
        }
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
                // Platform entry points, generated build configuration and stores that need a device (Android
                // Keystore, iOS Keychain, the browser).
                classes(
                    "cloud.dashapp.laundry.BuildConfig",
                    "cloud.dashapp.laundry.MainActivity",
                    "cloud.dashapp.laundry.MainViewControllerKt",
                    "cloud.dashapp.laundry.KeystoreStore",
                    "cloud.dashapp.laundry.AndroidPlatform",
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
