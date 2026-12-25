import io.gitlab.arturbosch.detekt.Detekt
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The phone apps of DashApp's businesses: one codebase, and a build says which app it makes (its kind, name, ids, colour
// and organization). Every page is an SDUI screen of a portal rendered with sdui-compose. Android takes the values from
// Gradle properties, iOS from build settings (iosApp/Configuration).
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
    namespace = "cloud.dashapp.mobile"
    compileSdk = libs.versions.android.compileSdk.get().toInt()

    // What makes this build an app of its own: -PAPP_KIND=food or the environment variable of that name.
    fun brand(
        key: String,
        default: String,
    ) = (providers.gradleProperty(key).orNull ?: System.getenv(key))?.trim().orEmpty().ifEmpty { default }

    /** Only these characters are kept: the value ends up in generated code. */
    fun plain(
        key: String,
        default: String,
    ) = brand(key, default).filter { it.isLetterOrDigit() && it.code < 128 || it in "-_#." }

    val kind = plain("APP_KIND", "shop")

    // Links that open this app: `<scheme>://orders`, and `https://<linkHost>/app/orders` when the business has an address.
    val scheme = plain("APP_SCHEME", "dashapp").lowercase()
    val linkHost = plain("APP_LINK_HOST", "").lowercase()

    defaultConfig {
        applicationId = plain("APP_ID", "cloud.dashapp.mobile")
        minSdk = libs.versions.android.minSdk.get().toInt()
        targetSdk = libs.versions.android.targetSdk.get().toInt()
        versionName = providers.gradleProperty("APP_VERSION_NAME").get()
        versionCode = providers.gradleProperty("APP_BUILD_NUMBER").orElse("1").get().toInt()
        manifestPlaceholders["appName"] = brand("APP_NAME", "DashApp")
        manifestPlaceholders["appScheme"] = scheme
        manifestPlaceholders["appLinkHost"] = linkHost
        buildConfigField("String", "APP_KIND", "\"$kind\"")
        buildConfigField("String", "APP_SCHEME", "\"$scheme\"")
        buildConfigField("String", "APP_LINK_HOST", "\"$linkHost\"")
        listOf("APP_ORG", "APP_CODE", "APP_COLOR").forEach { buildConfigField("String", it, "\"${plain(it, "")}\"") }
    }

    buildFeatures {
        buildConfig = true
    }

    // Only a rider's app asks where the phone is; only an app with an address opens that address's links. A build takes one
    // manifest more, so a rider's app has only the links of its own scheme.
    val more =
        when {
            kind == "rider" -> "rider"
            linkHost.isNotEmpty() -> "links"
            else -> null
        }
    if (more != null) {
        listOf("debug", "release").forEach { sourceSets.getByName(it).manifest.srcFile("src/$more/AndroidManifest.xml") }
    }

    // Release signing comes from the environment.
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
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // Without the store's key: signed for trying it on a phone, which no store takes.
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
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
                    "cloud.dashapp.mobile.BuildConfig",
                    "cloud.dashapp.mobile.MainActivity",
                    "cloud.dashapp.mobile.MainViewControllerKt",
                    "cloud.dashapp.mobile.KeystoreStore",
                    "cloud.dashapp.mobile.AndroidPlatform",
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
