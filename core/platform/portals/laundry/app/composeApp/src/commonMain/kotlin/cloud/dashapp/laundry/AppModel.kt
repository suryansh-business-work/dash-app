package cloud.dashapp.laundry

import cloud.dashapp.sdui.compose.ThemeMode
import io.ktor.client.engine.HttpClientEngine
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

sealed interface Phase {
    data object Starting : Phase

    /** Signed out; [message] says why when it was not the person's choice. Customers see [AppModel.customer]'s step. */
    data class SignedOut(
        val message: String? = null,
    ) : Phase

    data class Failed(
        val message: String,
    ) : Phase

    /** A worker or rider whose account is in no organization with the laundry portal. */
    data class NoOrganization(
        val session: Session,
    ) : Phase

    /** Screens of [org] are shown. Staff have their [session] (organizations to switch between); customers have none. */
    data class Ready(
        val org: String,
        val orgName: String,
        val session: Session? = null,
    ) : Phase
}

/**
 * The app's state for all three flavours: sign-in, the organization and the route stack. Plain logic over
 * [LaundryApi] and a [SecureStore], so every rule is unit-tested; the composables only draw it.
 */
@Suppress("TooManyFunctions") // one small method per thing the person can do; splitting would scatter the state
class AppModel(
    val flavour: Flavour,
    private val store: SecureStore,
    engine: HttpClientEngine,
    defaultOrg: String = "",
    base: String = Config.BASE_URL,
    authBase: String = Config.AUTH_URL,
) {
    private val phaseFlow = MutableStateFlow<Phase>(Phase.Starting)
    val phase: StateFlow<Phase> = phaseFlow.asStateFlow()

    private val stack = MutableStateFlow(listOf(HOME))
    val routes: StateFlow<List<String>> = stack.asStateFlow()

    private val themeFlow =
        MutableStateFlow(store[SecureStore.THEME]?.let { t -> ThemeMode.entries.firstOrNull { it.name == t } } ?: ThemeMode.System)
    val theme: StateFlow<ThemeMode> = themeFlow.asStateFlow()

    val api = LaundryApi(engine, flavour, store, onUnauthorized = ::expired, base = base, authBase = authBase)

    /** The customer's sign-in steps (unused by the staff apps). */
    val customer = CustomerSignIn(api, store, defaultOrg.trim(), onSignedIn = { openCustomer(it) })

    val route: String get() = stack.value.last()

    /** Where ScreenHost asks for screens, once ready. */
    val screensUrl: String?
        get() = (phaseFlow.value as? Phase.Ready)?.let { Endpoints.screens(flavour, it.org) }

    /** True once the first restore has finished: later loads show a spinner, not the splash. */
    var started = false
        private set

    /** Restores the saved sign-in, if any. */
    suspend fun start() {
        if (flavour.staff) {
            if (store[SecureStore.TOKEN] == null) phaseFlow.value = Phase.SignedOut() else loadSession()
        } else {
            val org = store[SecureStore.ORG]
            if (store[SecureStore.SESSION] == null || org.isNullOrEmpty()) {
                phaseFlow.value = Phase.SignedOut()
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
                address.isEmpty() -> "Enter your email address."
                !EMAIL.matches(address) -> "Enter a valid email address, like name@company.com."
                password.isEmpty() -> "Enter your password."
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
                return "DashApp could not be reached. Check your connection and try again."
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
            val org = session.orgs.firstOrNull { it.slug == saved } ?: session.orgs.firstOrNull()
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
            phaseFlow.value = Phase.Failed("The laundry could not be reached. Check your connection and try again.")
        }
    }

    private fun openStaff(
        session: Session,
        org: SessionOrg,
    ) {
        store[SecureStore.ORG] = org.slug
        stack.value = listOf(HOME)
        phaseFlow.value = Phase.Ready(org.slug, org.name, session)
    }

    private fun openCustomer(org: String) {
        stack.value = listOf(HOME)
        phaseFlow.value = Phase.Ready(org, flavour.title)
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
                flavour.tabs.any { it.route == r } -> listOf(r)
                stack.value.last() == r -> stack.value
                else -> stack.value + r
            }
    }

    /** False when there is nowhere to go back to (the platform may close the app). */
    fun back(): Boolean {
        if (phaseFlow.value is Phase.SignedOut) return !flavour.staff && customer.back()
        if (stack.value.size <= 1) return false
        stack.value = stack.value.dropLast(1)
        return true
    }

    fun setTheme(mode: ThemeMode) {
        themeFlow.value = mode
        store[SecureStore.THEME] = mode.name
    }

    /** The person's choice: a customer's session also ends on the server. */
    suspend fun signOut() {
        val ready = phaseFlow.value as? Phase.Ready
        if (!flavour.staff && ready != null) {
            try {
                api.logout(ready.org)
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
        if (flavour.staff) {
            store[SecureStore.TOKEN] = null
            store[SecureStore.ORG] = null
        } else {
            customer.signedOut(message)
        }
        stack.value = listOf(HOME)
        phaseFlow.value = Phase.SignedOut(message)
    }

    /** A 401: the token or session ended. */
    private fun expired() {
        if (phaseFlow.value !is Phase.SignedOut) clear(ENDED)
    }

    companion object {
        const val HOME = "home"
        const val ENDED = "Your sign-in has ended. Sign in again."
        private const val UNAUTHORIZED = 401
        private val EMAIL = Regex("^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$")
    }
}
