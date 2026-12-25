package cloud.dashapp.mobile

import io.ktor.client.engine.HttpClientEngine

/** Where the phone is. */
data class Place(
    val lat: Double,
    val lng: Double,
    /** In metres. */
    val accuracy: Double,
)

/** What the app needs from the device. */
interface Platform {
    /** Which app this build is. */
    val brand: Brand

    /** `android` or `ios`, as the Mobile Apps portal calls them. */
    val system: String

    /** The phone's language, such as `hi-IN`. */
    val language: String
    val store: SecureStore
    val engine: HttpClientEngine

    /** The phone's model and system, such as `Pixel 8` and `Android 15`: told when something broke. */
    val model: String get() = ""
    val os: String get() = ""

    /** Where [Crashes] are kept: a store that has written when it returns, also while the app is ending. */
    val crashes: SecureStore get() = store

    /** Where the last seen screens of a customer are kept ([LastSeen]): the app's own storage, which no other app reads. */
    val screens: SecureStore get() = store

    /** Calls [told] with an error nobody caught, just before it ends the app. */
    fun onCrash(told: (Throwable) -> Unit) = Unit

    /** Gives the platform the [words] of the app, for the little it says by itself. */
    fun speaks(words: () -> Words) = Unit

    /** Opens the phone's share sheet for a [text] and the address [url]. */
    fun share(
        text: String,
        url: String,
    )

    /** Opens [url] in the system browser (links in screens). */
    fun openUrl(url: String)

    /** Shows a file the app fetched with its own sign-in, such as a payslip. */
    fun openFile(
        name: String,
        bytes: ByteArray,
    )

    /** Where the phone is, asking for the permission the first time; null when the person or the phone says no. */
    suspend fun locate(): Place?

    /** A JPEG from the camera, small enough to send on a slow network; null when the person took none. */
    suspend fun photo(): ByteArray?
}
