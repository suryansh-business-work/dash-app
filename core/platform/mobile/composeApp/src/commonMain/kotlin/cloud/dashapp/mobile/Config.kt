package cloud.dashapp.mobile

/** A tab of the bottom bar: an SDUI route of the app's screens. */
data class Tab(
    val route: String,
    val label: String,
    val glyph: String,
    /** The label for a phone set to Hindi, in the apps whose screens are in Hindi too. */
    val hindi: String = "",
) {
    fun label(language: String): String = if (hindi.isNotEmpty() && language.startsWith("hi")) hindi else label
}

/**
 * What an app is for. The same code makes all of them; the build says which one it is ([Brand]). Every page is a screen
 * of the portal at [host], so a kind only needs its tabs here. The few screens another portal has are in [Endpoints].
 */
enum class Kind(
    val id: String,
    /** The portal's host: `<host>.dashapp.cloud`. */
    val host: String,
    /** The portal's name in its API's paths. */
    val api: String,
    /** Staff sign in with their DashApp account; customers with a code sent to their phone. */
    val staff: Boolean,
    /** What the app is for, on the sign-in page. */
    val lead: String,
    val tabs: List<Tab>,
) {
    Salon(
        "salon",
        "salon",
        "salon",
        false,
        "Book your visit, and see your packages and membership.",
        listOf(HOME, Tab("book", "Book", "✎"), Tab("visits", "Visits", "▤"), PROFILE),
    ),
    SalonTeam(
        "salon-team",
        "salon",
        "salon",
        true,
        "Your appointments, clients and commission.",
        listOf(TODAY, Tab("clients", "Clients", "☺"), Tab("earnings", "Earnings", "₹")),
    ),
    Food(
        "food",
        "dine",
        "dine",
        false,
        "Order food, book a table and follow your delivery.",
        listOf(Tab("home", "Menu", "▦"), Tab("cart", "Cart", "⛒"), Tab("orders", "Orders", "▤"), PROFILE),
    ),
    FoodTeam(
        "food-team",
        "dine",
        "dine",
        true,
        "Orders, kitchen and tables of your restaurant.",
        listOf(TODAY, Tab("kitchen", "Kitchen", "♨"), Tab("tables", "Tables", "▣"), Tab("menu", "Menu", "▤")),
    ),
    Laundry(
        "laundry",
        "laundry",
        "laundry",
        false,
        "Book pickups, follow your clothes and see your plan.",
        listOf(Tab("home", "Orders", "▤"), Tab("pickup", "Pickup", "⇪"), Tab("plans", "Plans", "★"), PROFILE),
    ),
    LaundryTeam(
        "laundry-team",
        "laundry",
        "laundry",
        true,
        "Scan garments, see your queue and your earnings.",
        listOf(TODAY, Tab("scan", "Scan", "▣"), Tab("trip", "Trip", "➜"), Tab("earnings", "Earnings", "₹")),
    ),
    Rider(
        "rider",
        "fleet",
        "fleet",
        true,
        "Your jobs, the cash you carry and your earnings.",
        listOf(TODAY.copy(hindi = "आज"), Tab("jobs", "Jobs", "➜", "काम"), Tab("earnings", "Earnings", "₹", "कमाई")),
    ),
    RealEstate(
        "realestate",
        "realstate",
        "realstate",
        false,
        "Your home: visits, payments and documents.",
        listOf(HOME, Tab("visits", "Visits", "⚑"), Tab("documents", "Documents", "▤"), PROFILE),
    ),
    Shop(
        "shop",
        "ecomm",
        "shop",
        false,
        "Shop, pay and follow your orders.",
        listOf(HOME, Tab("cart", "Cart", "⛒"), Tab("orders", "Orders", "▤"), PROFILE),
    ),
    Bookings(
        "bookings",
        "bookings",
        "bookings",
        false,
        "Find a time, book it and see what is next.",
        listOf(HOME, Tab("mine", "Bookings", "▤"), PROFILE),
    ),
    Employee(
        "employee",
        "employee",
        "employee",
        true,
        "Attendance, leave and payslips.",
        listOf(HOME, Tab("attendance", "Attendance", "◷"), Tab("leave", "Leave", "☀"), Tab("pay", "Pay", "₹")),
    ),
    Crm(
        "crm",
        "crm",
        "crm",
        true,
        "Your leads, calls, meetings and follow-ups.",
        listOf(TODAY, Tab("leads", "Leads", "☺"), Tab("calendar", "Calendar", "◷"), Tab("more", "More", "≡")),
    ),
    ;

    /** The portal: its API and every screen. */
    val base: String get() = "https://$host.dashapp.cloud"

    companion object {
        /** The kind named [id]; a build always names a known one. */
        fun of(id: String?): Kind = entries.firstOrNull { it.id == id?.trim()?.lowercase() } ?: Shop
    }
}

private val HOME = Tab("home", "Home", "⌂")
private val TODAY = Tab("home", "Today", "▦")
private val PROFILE = Tab("profile", "Profile", "☺")

/**
 * What makes this build an app of its own: Android has it from Gradle properties (`BuildConfig`), iOS from build
 * settings (Info.plist). The Mobile Apps portal fills it in.
 */
data class Brand(
    val kind: Kind,
    /** The name under the icon. */
    val name: String,
    /** The organization's slug. Empty: customers type it, staff choose among theirs. */
    val org: String = "",
    /** The app's code at the Mobile Apps portal; empty for a build made by hand, which never says hello. */
    val code: String = "",
    /** Such as `#aa3300`; empty for DashApp's own colours. */
    val color: String = "",
    val version: String = "1.0.0",
    /** The links that only this app opens start with it: `<scheme>://orders`. */
    val scheme: String = "dashapp",
    /** The business's own address whose `/app/…` links open the app; empty for none. */
    val linkHost: String = "",
) {
    /** The one app with the restaurants of many businesses ([Market]). */
    val market: Boolean get() = kind == Kind.Food && org.isBlank()
}

/** Where every app talks to, besides its own portal. */
object Config {
    /** The super-admin, which owns DashApp accounts: staff trade an email and password for a token here. */
    const val AUTH_URL = "https://app.dashapp.cloud"

    /** Signs customers in for every app of an organization, and has their profile. */
    const val CUSTOMERS_URL = "https://customers.dashapp.cloud"

    /** Answers customers of every app: the `help` screens. */
    const val SUPPORT_URL = "https://support.dashapp.cloud"

    /** The meeting note taker, whose screens the CRM app shows too. */
    const val AI_URL = "https://ai.dashapp.cloud"

    /** Has the pop-ups a business shows in its app. */
    const val MARKETING_URL = "https://marketing.dashapp.cloud"

    /** Knows the versions of the apps. */
    const val MOBILE_URL = "https://mobile.dashapp.cloud"
}

/** Small values kept by the platform: Android Keystore-encrypted preferences, the iOS Keychain. */
interface SecureStore {
    operator fun get(key: String): String?

    operator fun set(
        key: String,
        value: String?,
    )

    companion object {
        /** Staff's DashApp token (`Authorization: Bearer`). */
        const val TOKEN = "token"

        /** A customer's session key (`x-customer-session`). */
        const val SESSION = "customer.session"

        /** The organization: chosen by staff in the switcher, or the one a customer signed in to. */
        const val ORG = "org"
        const val THEME = "theme"

        /** The colours the person chose; nothing until then. */
        const val LOOK = "look"

        /** A random text that tells this phone from others when it says hello. */
        const val DEVICE = "device"

        /** What a rider did without a connection, still to be sent. */
        const val QUEUE = "queue"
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
