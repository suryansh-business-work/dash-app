package cloud.dashapp.tracker

import io.ktor.client.engine.HttpClientEngine

/**
 * What the phone's system lets the app do. These are the operating system's rules, not choices: iOS lets no app see the
 * screen, other apps or the camera in the background, and no phone lets an app count key presses or taps.
 */
data class Capabilities(
    /** Keeps recording with the app closed (Android: a foreground service with an ongoing notification). */
    val background: Boolean,
    /** Can take a screenshot after the person allowed it for this session (Android's screen-capture prompt). */
    val screenshots: Boolean,
    /** Can take one still with the front camera for the screenshot's corner. */
    val webcam: Boolean,
)

/** What the workspace asks a screenshot to be (`settings.screenshots` and `settings.webcam` of the heartbeat). */
data class ShotSpec(
    val maxWidth: Int,
    val quality: Int,
    val blur: Boolean,
    /** The corner of the camera still, or null: never open the camera. */
    val webcamCorner: String?,
)

/** One picture the platform took: JPEG bytes, a small JPEG for lists, and what was done to it. */
class Shot(
    val bytes: ByteArray,
    val width: Int,
    val height: Int,
    val thumb: ByteArray?,
    val blurred: Boolean,
    val webcam: Boolean,
)

/** The facts of this phone sent with the sign-in (`device` of the device API, section 3.1). */
data class PhoneFacts(
    val name: String,
    /** `android` or `ios`. */
    val platform: String,
    val appVersion: String,
    val osName: String,
    val osVersion: String,
    val locale: String,
    val timeZone: String,
)

/** What the app needs from the device. Android and iOS implement it; tests use a fake. */
interface Platform {
    val store: SecureStore
    val engine: HttpClientEngine
    val capabilities: Capabilities
    val facts: PhoneFacts

    /** The clock, in milliseconds since 1970 (UTC). */
    fun now(): Long

    /** [count] random bytes from the system's secure generator (PKCE verifier, ids). */
    fun randomBytes(count: Int): ByteArray

    /** Opens [url] in the system browser (sign-in, the person's page in the portal). */
    fun openUrl(url: String)

    /** True while the phone is in use: screen on and unlocked (Android), the app in front (iOS). */
    fun inUse(): Boolean

    /** Keeps recording alive with the app closed, with [text] in the ongoing notification; false stops it. */
    fun keepAlive(
        on: Boolean,
        text: String,
    )

    /** Asks the system's screen-capture prompt; true once the person allowed it for this session. */
    suspend fun allowScreenCapture(): Boolean

    /** Takes a screenshot (and the camera still when asked) or null when the system refuses. */
    suspend fun capture(spec: ShotSpec): Shot?

    /** Tells the person about a capture the moment it happens, with the shutter sound when [sound]. */
    fun announceCapture(sound: Boolean)
}
