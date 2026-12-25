package cloud.dashapp.mobile

import cloud.dashapp.sdui.SduiJson
import io.ktor.http.encodeURLParameter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement

/** A restaurant of any business that chose to be found (`GET /api/public/dine-market`). */
@Serializable
data class Restaurant(
    val id: String,
    /** The business it belongs to: its customers are signed in there. */
    val org: String,
    val name: String,
    val city: String = "",
    val address: String = "",
    val cuisines: List<String> = emptyList(),
    val open: Boolean = false,
    /** The usual bill for two, as it is written; null when nobody said. */
    val forTwoText: String? = null,
    /** The id of its photo, or empty. */
    val photo: String = "",
) {
    val picture: String? get() = photo.takeIf { it.isNotEmpty() }?.let { "/api/public/dine/$org/photo/$it" }

    /** What is said under its name: what it cooks, where it is, and what it costs. */
    val about: List<String>
        get() {
            val place = listOf(address, city).filter { it.isNotEmpty() }.joinToString(", ")
            return listOf(cuisines.joinToString(", "), place, forTwoText?.let { "$it for two" }.orEmpty()).filter { it.isNotEmpty() }
        }
}

/** The page of restaurants: what is looked for, and what was found. Nothing was found yet while [found] is null. */
data class Shelf(
    val query: String = "",
    val city: String = "",
    val found: List<Restaurant>? = null,
    val problem: String? = null,
    /** The restaurant that is being opened. */
    val opening: String? = null,
)

/**
 * The one app with the restaurants of many businesses: food, built for no business. A guest is a customer of each business
 * they order from, so there is one session for each, kept in the [SecureStore]: going back to an earlier restaurant asks
 * nobody. The first time at another one the server makes the session from one they have ([Api.hop]); it asks for a code
 * where they are a customer already. [show] and [open] move the app: to a page, and into a business.
 */
class Market(
    private val api: Api,
    private val store: SecureStore,
    private val signIn: CustomerSignIn,
    private val show: (Phase) -> Unit,
    private val open: (org: String, route: String?) -> Unit,
) {
    private val shelfFlow = MutableStateFlow(Shelf(city = store[CITY].orEmpty()))
    val shelf: StateFlow<Shelf> = shelfFlow.asStateFlow()

    /** The restaurant that opens once its guest is signed in. */
    private var chosen: Restaurant? = null

    /** The sessions of this phone, by business. */
    private fun kept(): Map<String, String> {
        val saved = store[SESSIONS]?.let { runCatching { SduiJson.decodeFromString<Map<String, String>>(it) }.getOrNull() }.orEmpty()
        val (org, session) = store[SecureStore.ORG] to store[SecureStore.SESSION]
        return if (org.isNullOrEmpty() || session.isNullOrEmpty()) saved else saved + (org to session)
    }

    private fun keep(sessions: Map<String, String>) {
        store[SESSIONS] = sessions.takeIf { it.isNotEmpty() }?.let { SduiJson.encodeToString(it) }
    }

    suspend fun look(
        query: String,
        city: String,
    ) {
        store[CITY] = city.trim().takeIf { it.isNotEmpty() }
        val asked = "/api/public/dine-market?q=${query.trim().encodeURLParameter()}&city=${city.trim().encodeURLParameter()}"
        val reply = reached { api.request("GET", asked, null) }
        val all = reply?.takeIf { it.ok }?.let { (it.body as? JsonObject)?.get("restaurants") }
        val problem =
            when {
                reply == null -> CustomerSignIn.UNREACHABLE
                all == null -> Api.problem(reply).message
                else -> null
            }
        val found = all?.let { SduiJson.decodeFromJsonElement<List<Restaurant>>(it) }
        shelfFlow.update { it.copy(query = query, city = city, found = found ?: it.found, problem = problem) }
    }

    /** Opens the menu of [restaurant], signing its guest in when they are not. */
    suspend fun choose(restaurant: Restaurant) {
        if (shelfFlow.value.opening != null) return
        chosen = restaurant
        shelfFlow.update { it.copy(opening = restaurant.id, problem = null) }
        try {
            enter(restaurant.org)
        } finally {
            shelfFlow.update { it.copy(opening = null) }
        }
    }

    private suspend fun enter(org: String) {
        kept()[org]?.let { return go(org, it) }
        for ((from, session) in kept()) {
            when (val r = reached { api.hop(org, from, session) } ?: NOBODY) {
                is CallResult.Done -> return go(org, r.value)
                is CallResult.Problem ->
                    when {
                        // That sign-in ended: the next one may do.
                        r.status == UNAUTHORIZED -> forget(from)
                        r.field == "code" -> return ask(org)
                        else -> return shelfFlow.update { it.copy(problem = r.message) }
                    }
            }
        }
        ask(org)
    }

    /** A code of [org] is needed; it goes out at once when the phone's number is known. */
    private suspend fun ask(org: String) {
        val phone = store[PHONE].orEmpty()
        keep(kept())
        signIn.at(org)
        show(Phase.SignedOut())
        if (phone.isNotEmpty()) signIn.requestCode(org, phone)
    }

    private fun go(
        org: String,
        session: String,
    ) {
        // The session that was open stays, too.
        keep(kept() + (org to session))
        store[SecureStore.ORG] = org
        store[SecureStore.SESSION] = session
        open(org, chosen?.takeIf { it.org == org }?.let { "menu/${it.id}" })
    }

    /** The sign-in steps are done: [signIn] has kept the session. */
    fun signedIn(org: String) {
        store[PHONE] = signIn.phone
        go(org, store[SecureStore.SESSION].orEmpty())
    }

    /** The person asked for a business by its code instead of finding it. */
    fun byCode() {
        chosen = null
        keep(kept())
        signIn.at(null)
        show(Phase.SignedOut())
    }

    /** The sign-in at [org] ended by itself, as [message] says: the next one there takes a code. */
    fun ended(
        org: String,
        message: String,
    ) {
        forget(org)
        signIn.at(org, message)
    }

    private fun forget(org: String) {
        keep(kept() - org)
        if (store[SecureStore.ORG] == org) store[SecureStore.SESSION] = null
    }

    /** Signs out of every business, here first and then on their servers. */
    suspend fun signOut() {
        val all = kept()
        listOf(SESSIONS, PHONE, SecureStore.SESSION).forEach { store[it] = null }
        all.forEach { (org, session) -> api.logout(org, session) }
    }

    /** What [call] gives, or null when nobody answered. */
    private suspend fun <T : Any> reached(call: suspend () -> T): T? =
        try {
            call()
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            null
        }

    companion object {
        /** What the app says it is, so that Dine knows where an order came from. */
        const val APP = "food-market"
        private const val SESSIONS = "customer.sessions"

        /** The number the last code went to, so that the next one goes out without typing it. */
        private const val PHONE = "customer.phone"
        private const val CITY = "market.city"
        private const val UNAUTHORIZED = 401
        private val NOBODY = CallResult.Problem(0, "", CustomerSignIn.UNREACHABLE)
    }
}
