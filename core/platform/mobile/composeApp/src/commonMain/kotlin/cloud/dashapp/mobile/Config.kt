package cloud.dashapp.mobile

/** A tab of the bottom bar: an SDUI route of the app's screens. */
data class Tab(
    val route: String,
    val label: Word,
    val glyph: String,
)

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
    val lead: Word,
    val tabs: List<Tab>,
) {
    Salon(
        "salon",
        "salon",
        "salon",
        false,
        Word.ForSalon,
        listOf(HOME, Tab("book", Word.Book, "✎"), Tab("visits", Word.Visits, "▤"), PROFILE),
    ),
    SalonTeam(
        "salon-team",
        "salon",
        "salon",
        true,
        Word.ForSalonTeam,
        listOf(TODAY, Tab("clients", Word.Clients, "☺"), Tab("earnings", Word.Earnings, "₹")),
    ),
    Food(
        "food",
        "dine",
        "dine",
        false,
        Word.ForFood,
        listOf(Tab("home", Word.Menu, "▦"), Tab("cart", Word.Cart, "⛒"), Tab("orders", Word.Orders, "▤"), PROFILE),
    ),
    FoodTeam(
        "food-team",
        "dine",
        "dine",
        true,
        Word.ForFoodTeam,
        listOf(TODAY, Tab("kitchen", Word.Kitchen, "♨"), Tab("tables", Word.Tables, "▣"), Tab("menu", Word.Menu, "▤")),
    ),
    Laundry(
        "laundry",
        "laundry",
        "laundry",
        false,
        Word.ForLaundry,
        listOf(Tab("home", Word.Orders, "▤"), Tab("pickup", Word.Pickup, "⇪"), Tab("plans", Word.Plans, "★"), PROFILE),
    ),
    LaundryTeam(
        "laundry-team",
        "laundry",
        "laundry",
        true,
        Word.ForLaundryTeam,
        listOf(TODAY, Tab("scan", Word.Scan, "▣"), Tab("trip", Word.Trip, "➜"), Tab("earnings", Word.Earnings, "₹")),
    ),
    Rider(
        "rider",
        "fleet",
        "fleet",
        true,
        Word.ForRider,
        listOf(TODAY, Tab("jobs", Word.Jobs, "➜"), Tab("earnings", Word.Earnings, "₹")),
    ),
    RealEstate(
        "realestate",
        "realstate",
        "realstate",
        false,
        Word.ForRealEstate,
        listOf(HOME, Tab("visits", Word.Visits, "⚑"), Tab("documents", Word.Documents, "▤"), PROFILE),
    ),
    Shop(
        "shop",
        "ecomm",
        "shop",
        false,
        Word.ForShop,
        listOf(HOME, Tab("cart", Word.Cart, "⛒"), Tab("orders", Word.Orders, "▤"), PROFILE),
    ),
    Bookings(
        "bookings",
        "bookings",
        "bookings",
        false,
        Word.ForBookings,
        listOf(HOME, Tab("mine", Word.Bookings, "▤"), PROFILE),
    ),
    Employee(
        "employee",
        "employee",
        "employee",
        true,
        Word.ForEmployee,
        listOf(HOME, Tab("attendance", Word.Attendance, "◷"), Tab("leave", Word.Leave, "☀"), Tab("pay", Word.Pay, "₹")),
    ),
    Crm(
        "crm",
        "crm",
        "crm",
        true,
        Word.ForCrm,
        listOf(TODAY, Tab("leads", Word.Leads, "☺"), Tab("calendar", Word.Calendar, "◷"), Tab("more", Word.More, "≡")),
    ),
    ;

    /** The portal: its API and every screen. */
    val base: String get() = "https://$host.dashapp.cloud"

    companion object {
        /** The kind named [id]; a build always names a known one. */
        fun of(id: String?): Kind = entries.firstOrNull { it.id == id?.trim()?.lowercase() } ?: Shop
    }
}

private val HOME = Tab("home", Word.Home, "⌂")
private val TODAY = Tab("home", Word.Today, "▦")
private val PROFILE = Tab("profile", Word.Profile, "☺")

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

        /** The language the person chose ([Speech]); nothing until then. */
        const val LANGUAGE = "language"

        /** What the customer's account knows of it. */
        const val LANGUAGE_TOLD = "language.told"

        /** There once the [Tour] was seen. */
        const val TOUR = "tour"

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
