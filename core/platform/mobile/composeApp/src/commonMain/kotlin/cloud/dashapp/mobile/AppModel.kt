package cloud.dashapp.mobile

import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.SduiClient
import cloud.dashapp.sdui.compose.ThemeMode
import cloud.dashapp.sdui.compose.colorOf
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

sealed interface Phase {
    data object Starting : Phase

    /** Signed out; [message] says why when it was not the person's choice. Customers see [AppModel.customer]'s step. */
    data class SignedOut(
        val message: String? = null,
    ) : Phase

    data class Failed(
        val message: String,
    ) : Phase

    /** Somebody of the staff whose account is in no organization with this portal. */
    data class NoOrganization(
        val session: Session,
    ) : Phase

    /** The restaurants of every business, in the one app that has them ([AppModel.market]). */
    data object Market : Phase

    /** Screens of [org] are shown. Staff have their [session] (organizations to switch between); customers have none. */
    data class Ready(
        val org: String,
        val orgName: String,
        val session: Session? = null,
    ) : Phase
}

/**
 * The app's state for every kind: sign-in, the organization, the route stack and whether there is a newer version. Plain
 * logic over [Api] and the [Platform], so every rule is unit-tested; the composables only draw it.
 */
@Suppress("TooManyFunctions") // one small method per thing the person can do; splitting would scatter the state
class AppModel(
    private val platform: Platform,
    private val endpoints: Endpoints = Endpoints(platform.brand.kind),
) {
    val brand: Brand = platform.brand
    val kind: Kind = brand.kind
    private val store: SecureStore = platform.store
    private val phaseFlow = MutableStateFlow<Phase>(Phase.Starting)
    val phase: StateFlow<Phase> = phaseFlow.asStateFlow()

    private val stack = MutableStateFlow(listOf(HOME))
    val routes: StateFlow<List<String>> = stack.asStateFlow()

    private val themeFlow =
        MutableStateFlow(store[SecureStore.THEME]?.let { t -> ThemeMode.entries.firstOrNull { it.name == t } } ?: ThemeMode.System)
    val theme: StateFlow<ThemeMode> = themeFlow.asStateFlow()

    /** The themes to choose from, the default first: the business's own colour when it has one. */
    val looks: List<Look> = Look.entries.filter { it != Look.Brand || colorOf(brand.color) != null }

    private val lookFlow = MutableStateFlow(store[SecureStore.LOOK].let { id -> looks.firstOrNull { it.id == id } } ?: looks.first())
    val look: StateFlow<Look> = lookFlow.asStateFlow()

    /** The language of the app. */
    val speech = Speech(store) { platform.language }

    private val words: Words get() = speech.words

    /** The first look around, before the first sign-in. */
    val tour = Tour(store, known = store[if (kind.staff) SecureStore.TOKEN else SecureStore.SESSION] != null)

    val api = Api(platform.engine, brand, store, ::expired, endpoints, { speech.tag }, { words }, platform::photo)

    init {
        platform.speaks { words }
    }

    private val crashes = Crashes(platform.crashes).also { kept -> platform.onCrash { kept.crashed(it, route) } }

    private val reach = Reach(crashes.watching(api))

    /** True while the server cannot be reached. */
    val offline: StateFlow<Boolean> = reach.offline

    private val troubles = Troubles(reach)

    private val outbox = Outbox(Fresh(troubles), store)

    /** What a customer saw last, for when there is no connection. What the staff sees is about others: never kept. */
    private val lastSeen: LastSeen? = if (kind.staff) null else LastSeen(troubles, platform.screens)

    /** What screens talk to: a rider's app keeps the steps of a stop when there is no connection. */
    val client: SduiClient = if (kind == Kind.Rider) outbox else Fresh(lastSeen ?: troubles)

    /** What a rider's app does by itself; nothing in the other apps. */
    val riding: Riding? = if (kind == Kind.Rider) Riding(platform, api, outbox) else null

    /** The customer's sign-in steps (unused by the staff apps). */
    val customer = CustomerSignIn(api, store, brand.org.trim(), { words }, { entered(it) })

    /** The page of restaurants, in the one app with those of many businesses; nothing in the others. */
    val market: Market? =
        if (brand.market) Market(api, store, customer, show = { phaseFlow.value = it }, open = ::openCustomer) else null

    /** The page a link asked for, until somebody is signed in. */
    private var wanted: String? = null

    private val updateFlow = MutableStateFlow(Hello())

    /** Whether there is a newer version of the app, and what is new in it. */
    val update: StateFlow<Hello> = updateFlow.asStateFlow()

    val route: String get() = stack.value.last()

    /** Where ScreenHost asks for screens, once ready. */
    val screensUrl: String?
        get() = (phaseFlow.value as? Phase.Ready)?.let { endpoints.screens(it.org) }

    /** True once the first restore has finished: later loads show a spinner, not the splash. */
    var started = false
        private set

    /** Restores the saved sign-in, if any. */
    suspend fun start() {
        if (kind.staff) {
            if (store[SecureStore.TOKEN] == null) phaseFlow.value = Phase.SignedOut() else loadSession()
        } else {
            val org = store[SecureStore.ORG]
            if (store[SecureStore.SESSION] == null || org.isNullOrEmpty()) {
                lastSeen?.forget()
                phaseFlow.value = if (market == null) Phase.SignedOut() else Phase.Market
            } else {
                openCustomer(org)
            }
        }
        started = true
    }

    /**
     * Staff: signs in with an email and password (checked here first, then by the super-admin). Answers the problem
     * to show under the form, or null once signed in.
     */
    suspend fun signInWithPassword(
        email: String,
        password: String,
    ): String? {
        val address = email.trim()
        val problem =
            when {
                address.isEmpty() -> words(Word.NeedEmail)
                !EMAIL.matches(address) -> words(Word.WrongEmail)
                password.isEmpty() -> words(Word.NeedPassword)
                else -> null
            }
        if (problem != null) return problem
        val result =
            try {
                api.passwordToken(address, password)
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                return words(Word.Unreachable)
            }
        return when (result) {
            is PasswordResult.Refused -> result.message
            is PasswordResult.Granted -> {
                store[SecureStore.TOKEN] = result.token
                loadSession()
                null
            }
        }
    }

    /** Staff: the organizations, then the remembered one (or the first). */
    suspend fun loadSession() {
        phaseFlow.value = Phase.Starting
        try {
            val session = api.session()
            val saved = store[SecureStore.ORG]
            val org = theirs(session.orgs).let { all -> all.firstOrNull { it.slug == saved } ?: all.firstOrNull() }
            if (org == null) {
                phaseFlow.value = Phase.NoOrganization(session)
            } else {
                openStaff(session, org)
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: ApiException) {
            // A 401 already signed out (expired); anything else is shown.
            if (e.status != UNAUTHORIZED) phaseFlow.value = Phase.Failed(e.message ?: "")
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            phaseFlow.value = Phase.Failed(words(Word.Unreachable))
        }
    }

    /** An app made for one organization opens only that one. */
    private fun theirs(orgs: List<SessionOrg>): List<SessionOrg> = if (brand.org.isEmpty()) orgs else orgs.filter { it.slug == brand.org }

    /** A random text that tells this phone from others. */
    @OptIn(ExperimentalUuidApi::class)
    private fun device(): String = store[SecureStore.DEVICE] ?: Uuid.random().toString().also { store[SecureStore.DEVICE] = it }

    /** Tells the Mobile Apps portal what broke before this start. An app made by hand has nobody to tell. */
    suspend fun tellCrashes() {
        if (brand.code.isNotEmpty()) crashes.send { api.crashes(Crashes.report(it, device(), brand.version, platform)) }
    }

    /** The step that just failed at the server, once, when it can be reported. */
    fun trouble(): Trouble? = troubles.taken().takeIf { brand.code.isNotEmpty() }

    /** Tells DashApp of a [trouble]; answers what to say to the person. */
    suspend fun report(trouble: Trouble): String {
        val status =
            try {
                api.crashes(Crashes.report(listOf(trouble.broken(route)), device(), brand.version, platform))
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                0
            }
        return words(if (status in REPORTED) Word.Reported else Word.NotReported)
    }

    /** Says hello to the Mobile Apps portal: it counts the versions in use, and says when this one is too old. */
    suspend fun hello() {
        if (brand.code.isEmpty()) return
        try {
            api.hello(device(), platform.system)?.let { updateFlow.value = it }
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            // offline: an app that works goes on working
        }
    }

    /** The person closed the word about a newer version; it comes back at the next start. */
    fun later() {
        if (updateFlow.value.update == "offer") updateFlow.value = Hello()
    }

    /** A link of a screen: a file of the portal is fetched with the sign-in and shown, the rest opens in the browser. */
    suspend fun openLink(url: String): String? {
        if (listOf("https://", "http://", "tel:").any(url::startsWith)) {
            platform.openUrl(url)
            return null
        }
        val file =
            try {
                api.file(url)
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                null
            }
        file?.let { platform.openFile(it.first, it.second) }
        return if (file == null) words(Word.FileFailed) else null
    }

    /** Hands a page to the phone's share sheet: a full `https` address, or a path of the portal's website. */
    fun share(
        text: String,
        url: String,
    ) {
        val page = endpoints.resolve(url)
        if (page.startsWith("https://")) platform.share(text, page)
    }

    private fun openStaff(
        session: Session,
        org: SessionOrg,
    ) {
        store[SecureStore.ORG] = org.slug
        stack.value = listOf(HOME)
        phaseFlow.value = Phase.Ready(org.slug, org.name, session)
        openWanted()
    }

    private fun openCustomer(
        org: String,
        route: String? = null,
    ) {
        stack.value = listOfNotNull(HOME, route)
        phaseFlow.value = Phase.Ready(org, brand.name)
        openWanted()
    }

    /** The phone opened the app with the link [url]. Its page opens now, or once somebody has signed in; never without. */
    fun linkOpened(url: String) {
        wanted = Links.route(url, brand) ?: return
        openWanted()
    }

    private fun openWanted() {
        val route = wanted
        if (route == null || phaseFlow.value !is Phase.Ready) return
        wanted = null
        navigate(route)
    }

    /** Somebody signed in with a code: what is kept may be another person's, or of another business. */
    private fun entered(org: String) {
        lastSeen?.forget()
        market?.signedIn(org) ?: openCustomer(org)
    }

    /** True when a restaurant is open behind the page of restaurants. */
    val hasRestaurant: Boolean get() = market != null && store[SecureStore.SESSION] != null

    /** Back to the page of restaurants, if the app has one; the sign-in here stays. */
    fun openMarket(): Boolean {
        if (market != null) phaseFlow.value = Phase.Market
        return market != null
    }

    /** From the page of restaurants back into the one that was open, if any. */
    fun leaveMarket(): Boolean {
        val org = store[SecureStore.ORG]?.takeIf { store[SecureStore.SESSION] != null } ?: return false
        phaseFlow.value = Phase.Ready(org, brand.name)
        return true
    }

    /** Staff: switches to another of their organizations; unknown slugs (and customers) are ignored. */
    fun selectOrg(slug: String) {
        val ready = phaseFlow.value as? Phase.Ready ?: return
        val session = ready.session ?: return
        val org = session.orgs.firstOrNull { it.slug == slug && slug != ready.org }
        if (org != null) openStaff(session, org)
    }

    /** A tab replaces the stack; any other route is pushed. */
    fun navigate(route: String) {
        val r = route.trim('/').ifEmpty { HOME }
        stack.value =
            when {
                kind.tabs.any { it.route == r } -> listOf(r)
                stack.value.last() == r -> stack.value
                else -> stack.value + r
            }
    }

    /** False when there is nowhere to go back to (the platform may close the app). */
    fun back(): Boolean =
        when (phaseFlow.value) {
            Phase.Market -> leaveMarket()
            is Phase.SignedOut -> !kind.staff && (customer.back() || openMarket())
            else -> (stack.value.size > 1).also { if (it) stack.value = stack.value.dropLast(1) }
        }

    fun setTheme(mode: ThemeMode) {
        themeFlow.value = mode
        store[SecureStore.THEME] = mode.name
    }

    fun setLook(look: Look) {
        if (look !in looks) return
        lookFlow.value = look
        store[SecureStore.LOOK] = look.id
    }

    /** The name of [look] on the settings page. */
    fun nameOf(look: Look): String = Word.of(look)?.let { words(it, brand.name) } ?: look.label

    /** The app's own settings page goes on the stack like a screen, so back closes it. */
    fun openSettings() = navigate(SETTINGS)

    /** The person's choice: a customer's session also ends on the server. */
    suspend fun signOut() {
        val ready = phaseFlow.value as? Phase.Ready
        if (!kind.staff && ready != null) {
            try {
                market?.signOut() ?: api.logout(ready.org)
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                // offline: the session is forgotten here and runs out on the server
            }
        }
        clear(null)
    }

    private fun clear(message: String?) {
        if (kind.staff) {
            store[SecureStore.TOKEN] = null
            store[SecureStore.ORG] = null
        } else {
            lastSeen?.forget()
            speech.left()
            customer.signedOut(message)
        }
        stack.value = listOf(HOME)
        phaseFlow.value = if (market != null && message == null) Phase.Market else Phase.SignedOut(message)
    }

    /** A 401: the token or session ended. On the page of restaurants it was for one that is not open any more. */
    private fun expired() {
        val phase = phaseFlow.value
        if (phase is Phase.SignedOut || phase is Phase.Market) return
        clear(words(Word.SignInEnded))
        if (phase is Phase.Ready) market?.ended(phase.org, words(Word.SignInEnded))
    }

    companion object {
        const val HOME = "home"

        /** A customer's help: questions, their tickets and a call back. A screen of the Support portal. */
        const val HELP = "help"

        /** The one page that is not a server's; the colon keeps it apart from a server's routes. */
        const val SETTINGS = "app:settings"
        private const val UNAUTHORIZED = 401
        private val REPORTED = 200..299
        private val EMAIL = Regex("^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$")
    }
}
