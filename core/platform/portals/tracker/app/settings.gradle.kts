rootProject.name = "dashapp-tracker"

pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
    }
}

// The shared SDUI packages live in core/platform/sdui/kotlin (the theme); included exactly as the DashApp Client app includes them.
include(":sdui-core", ":sdui-compose", ":composeApp")
project(":sdui-core").projectDir = file("../../../sdui/kotlin/sdui-core")
project(":sdui-compose").projectDir = file("../../../sdui/kotlin/sdui-compose")
