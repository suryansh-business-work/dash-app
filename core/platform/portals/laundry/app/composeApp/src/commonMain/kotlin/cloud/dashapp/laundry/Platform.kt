package cloud.dashapp.laundry

import io.ktor.client.engine.HttpClientEngine

/** What the app needs from the device. */
interface Platform {
    /** Which of the three apps this build is. */
    val flavour: Flavour

    /**
     * The laundry (organization slug) a customer build is made for: Android `-PLAUNDRY_ORG`, iOS the `LAUNDRY_ORG`
     * build setting. Empty: the customer types their laundry's code. The staff apps ignore it.
     */
    val laundry: String
    val store: SecureStore
    val engine: HttpClientEngine

    /** Opens [url] in the system browser (links in screens). */
    fun openUrl(url: String)
}
