package cloud.dashapp.mobile

import cloud.dashapp.sdui.compose.SduiClient
import cloud.dashapp.sdui.compose.get
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

/**
 * Which language the app speaks: the one the person chose, else the [phone]'s. The choice stays on the phone, also after
 * signing out; a customer's is kept by the Customers portal too, so that their next phone knows it.
 */
class Speech(
    private val store: SecureStore,
    private val phone: () -> String,
) {
    private val decided = MutableStateFlow(store[SecureStore.LANGUAGE])

    /** What the person decided: a [Language.tag], [PHONE], or null when they were never asked. */
    val decision: StateFlow<String?> = decided.asStateFlow()

    /** The language the person chose; null for the phone's. */
    val chosen: Language? get() = Language.named(decided.value)

    val words: Words get() = Words.of(chosen ?: Language.of(phone()))

    /** What servers hear in `Accept-Language`: the phone's own language also when only the servers may speak it. */
    val tag: String get() = chosen?.tag ?: phone()

    /** The person chose [language], or with null the phone's. */
    fun choose(language: Language?) {
        store[SecureStore.LANGUAGE] = language?.tag ?: PHONE
        decided.value = store[SecureStore.LANGUAGE]
    }

    /**
     * Brings this phone and the customer's account at [org] together: who chose here tells the account, once; who never did
     * gets what they chose on another phone. Without an answer the next start tries again.
     */
    suspend fun settle(
        client: SduiClient,
        org: String,
    ) {
        val mine = decided.value
        val url = "/api/public/customers/$org/me/language"
        try {
            if (mine == null) {
                val reply = client.get(url)
                val theirs = ((reply.body as? JsonObject)?.get(KEY) as? JsonPrimitive)?.contentOrNull
                Language.named(theirs)?.takeIf { reply.ok }?.let {
                    store[SecureStore.LANGUAGE_TOLD] = it.tag
                    choose(it)
                }
            } else if (store[SecureStore.LANGUAGE_TOLD] != mine) {
                val said = client.request("PUT", url, buildJsonObject { put(KEY, chosen?.tag.orEmpty()) })
                if (said.ok) store[SecureStore.LANGUAGE_TOLD] = mine
            }
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            // offline: the app speaks the language already
        }
    }

    /** The customer signed out: the next one's account knows nothing yet. */
    fun left() {
        store[SecureStore.LANGUAGE_TOLD] = null
    }

    companion object {
        /** Decided, for whatever language the phone has. */
        const val PHONE = "phone"
        private const val KEY = "language"
    }
}
