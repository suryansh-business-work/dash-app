package cloud.dashapp.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.LocalDashPalette
import cloud.dashapp.sdui.compose.SduiClient
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** Whether a request is for a screen: the part of every screen's address before its route. */
internal fun isScreen(
    method: String,
    url: String,
): Boolean = method.equals("GET", ignoreCase = true) && "/screens/" in url

/** Notes whether the last request of the screens got an answer, whatever it was. */
class Reach(
    private val client: SduiClient,
) : SduiClient by client {
    private val away = MutableStateFlow(false)

    /** True from a request that got no answer until one that did. */
    val offline: StateFlow<Boolean> = away.asStateFlow()

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply = noted { client.request(method, url, body) }

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply = noted { client.upload(url, name, bytes) }

    private suspend fun noted(call: suspend () -> Reply): Reply =
        try {
            call().also { away.value = false }
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught") e: Exception,
        ) {
            away.value = true
            throw e
        }
}

/** Where a kept screen is: its address, and the number of its place in the store. */
@Serializable
internal data class KeptScreen(
    val url: String,
    val place: Int,
)

/**
 * Keeps the last [MOST] screens a customer saw in [store], and shows them again when the server cannot be reached: a
 * ticket or an order opens without a network. Only what a `GET` of a screen answered, never a write or a list. They are
 * one person's: [forget] them when that person signs out or another signs in.
 */
class LastSeen(
    private val client: SduiClient,
    private val store: SecureStore,
) : SduiClient by client {
    /** Counts up when all is forgotten: what was asked for before that is not kept any more. */
    private var turn = 0

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        if (!isScreen(method, url)) return client.request(method, url, body)
        val asked = turn
        val reply =
            try {
                client.request(method, url, body)
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught") e: Exception,
            ) {
                return shown(url) ?: throw e
            }
        // A full phone keeps nothing, and shows the screen all the same.
        if (asked == turn) runCatching { keep(url, reply) }
        return reply
    }

    fun forget() {
        turn++
        runCatching {
            repeat(MOST) { store[KEY + it] = null }
            store[KEY] = null
        }
    }

    private fun shown(url: String): Reply? =
        runCatching {
            val one = list().first { it.url == url }
            Reply(OK, SduiJson.parseToJsonElement(store[KEY + one.place].orEmpty()))
        }.getOrNull()

    private fun keep(
        url: String,
        reply: Reply,
    ) {
        val text = reply.body.toString()
        when {
            reply.ok && text.length <= LONGEST -> put(url, text)
            // Too big to keep, or gone or closed for this person: the old one is not true any more.
            reply.ok || reply.status in GONE -> drop(url)
        }
    }

    private fun put(
        url: String,
        text: String,
    ) {
        val all = list()
        val others = all.filter { it.url != url }.takeLast(MOST - 1)
        val mine = all.firstOrNull { it.url == url }?.place ?: (0 until MOST).first { n -> others.none { it.place == n } }
        if (store[KEY + mine] != text) store[KEY + mine] = text
        save(all, others + KeptScreen(url, mine))
    }

    private fun drop(url: String) {
        val all = list()
        all.firstOrNull { it.url == url }?.let { store[KEY + it.place] = null }
        save(all, all.filter { it.url != url })
    }

    /** What is kept, the longest unused one first. */
    private fun list(): List<KeptScreen> =
        store[KEY]?.let { runCatching { SduiJson.decodeFromString<List<KeptScreen>>(it) }.getOrNull() }.orEmpty()

    private fun save(
        was: List<KeptScreen>,
        now: List<KeptScreen>,
    ) {
        if (was != now) store[KEY] = SduiJson.encodeToString(now)
    }

    companion object {
        const val MOST = 12

        /** Letters of one screen. */
        const val LONGEST = 60_000
        private const val KEY = "seen"
        private const val OK = 200
        private val GONE = listOf(401, 403, 404, 410)
    }
}

/** Says that what is shown may be old, until the server answers again. */
@Composable
internal fun OfflineBar(model: AppModel) {
    val offline by model.offline.collectAsState()
    if (!offline) return
    Text(
        "You seem to be offline. This may not be the latest.",
        Modifier
            .fillMaxWidth()
            .background(LocalDashPalette.current.raised)
            .padding(horizontal = 16.dp, vertical = 8.dp)
            .testTag("offline")
            .semantics { liveRegion = LiveRegionMode.Polite },
        color = LocalDashPalette.current.text,
        style = MaterialTheme.typography.bodySmall,
    )
}
