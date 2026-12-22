package cloud.dashapp.laundry

/** A tab of the bottom bar: an SDUI route of the app's screens. */
data class Tab(
    val route: String,
    val label: String,
    val glyph: String,
)

/**
 * Which of the three apps this build is. Android sets it with the product flavour (`BuildConfig.FLAVOR`), iOS with
 * the `LAUNDRY_FLAVOUR` build setting (Info.plist key `LaundryFlavour`).
 */
enum class Flavour(
    val id: String,
    val title: String,
) {
    Customer("customer", "Laundry"),
    Worker("worker", "Laundry Worker"),
    Rider("rider", "Laundry Rider"),
    ;

    /** Workers and riders sign in with their DashApp account; customers with a code sent to their phone or email. */
    val staff: Boolean get() = this != Customer

    /** The bottom bar. Every route is a screen the server sends; `home` is the first after sign-in. */
    val tabs: List<Tab>
        get() =
            when (this) {
                Customer -> listOf(Tab("home", "Orders", "▤"), Tab("pickup", "Pickup", "⇪"), Tab("profile", "Profile", "☺"))
                Worker -> listOf(Tab("home", "Today", "▦"), Tab("scan", "Scan", "▣"), Tab("earnings", "Earnings", "₹"))
                Rider -> listOf(Tab("home", "Today", "▦"), Tab("trip", "Trip", "➜"), Tab("earnings", "Earnings", "₹"))
            }

    companion object {
        /** The flavour named [id]; anything unknown is the customer app, which needs no staff account. */
        fun of(id: String?): Flavour = entries.firstOrNull { it.id == id?.trim()?.lowercase() } ?: Customer
    }
}

/** Where the apps talk to. */
object Config {
    /** The laundry portal: the team API, the customer API and every SDUI screen. */
    const val BASE_URL = "https://laundry.dashapp.cloud"

    /** The super-admin, which owns DashApp accounts: staff trade an email and password for a token here. */
    const val AUTH_URL = "https://app.dashapp.cloud"
}

/** Small values kept by the platform: Android Keystore-encrypted preferences, the iOS Keychain. */
interface SecureStore {
    operator fun get(key: String): String?

    operator fun set(
        key: String,
        value: String?,
    )

    companion object {
        /** A worker's or rider's DashApp token (`Authorization: Bearer`). */
        const val TOKEN = "token"

        /** A customer's session key (`x-laundry-session`). */
        const val SESSION = "laundry.session"

        /** The organization: chosen by staff in the switcher, or the laundry a customer signed in to. */
        const val ORG = "org"
        const val THEME = "theme"
    }
}

/** A store in memory, for tests and previews. */
class MemoryStore(
    initial: Map<String, String> = emptyMap(),
) : SecureStore {
    private val values = initial.toMutableMap()

    override fun get(key: String): String? = values[key]

    override fun set(
        key: String,
        value: String?,
    ) {
        if (value == null) values.remove(key) else values[key] = value
    }
}
