package cloud.dashapp.sdui.compose

import cloud.dashapp.sdui.ChatThread
import cloud.dashapp.sdui.ListItem
import cloud.dashapp.sdui.ListPage
import cloud.dashapp.sdui.InEnglish
import cloud.dashapp.sdui.Node
import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.Phrasebook
import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SignalStore
import cloud.dashapp.sdui.Templates
import cloud.dashapp.sdui.asText
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlin.math.abs
import kotlin.math.roundToLong

/** The network as the renderer needs it. Relative URLs (`/api/...`) are the app's to complete and authenticate. */
fun interface SduiClient {
    suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply

    /** Sends one file as the part `file` of a form, for the `capture` component. An app without files answers "not here". */
    suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply = Reply(NOT_HERE)

    /** A photo from the phone's camera, as a JPEG; null when the person took none. */
    suspend fun photo(): ByteArray? = null

    /** The bytes of a picture for the `image` component; null when it does not come. The sign-in goes to the app's own hosts only. */
    suspend fun picture(url: String): ByteArray? = null

    private companion object {
        const val NOT_HERE = 501
    }
}

suspend fun SduiClient.get(url: String): Reply = request("GET", url, null)

object Urls {
    private const val UNRESERVED = "-_.~"

    /** Percent-encodes a query value (UTF-8). */
    fun encode(value: String): String =
        buildString {
            value.encodeToByteArray().forEach { b ->
                val c = b.toInt().toChar()
                if (b >= 0 && (c.isLetterOrDigit() || c in UNRESERVED)) {
                    append(c)
                } else {
                    append('%')
                    append(HEX[(b.toInt() shr 4) and 0xF])
                    append(HEX[b.toInt() and 0xF])
                }
            }
        }

    /** [url] with the query pairs whose value is not empty, in order. */
    fun withQuery(
        url: String,
        pairs: List<Pair<String, String>>,
    ): String {
        val kept = pairs.filter { it.second.isNotEmpty() }
        if (kept.isEmpty()) return url
        val sep = if ('?' in url) '&' else '?'
        return url + sep + kept.joinToString("&") { (k, v) -> "${encode(k)}=${encode(v)}" }
    }

    private const val HEX = "0123456789ABCDEF"
}

object Formats {
    /** A chart value in `format`: number (grouped), currency (₹ for INR, with [currency] code otherwise) or percent (fraction). */
    fun value(
        v: Double,
        format: String?,
        currency: String? = null,
    ): String =
        when (format) {
            "percent" -> "${trim(v * PERCENT)}%"
            "currency" -> (if (currency == null || currency == "INR") "₹" else "$currency ") + grouped(v)
            else -> grouped(v)
        }

    /** Short axis labels: 1.2K, 3.4L (lakh), 2.1Cr (crore) for INR; K and M otherwise. */
    fun short(
        v: Double,
        currency: String? = null,
    ): String {
        val a = abs(v)
        val indian = currency == null || currency == "INR"
        return when {
            indian && a >= CRORE -> "${trim(v / CRORE)}Cr"
            indian && a >= LAKH -> "${trim(v / LAKH)}L"
            !indian && a >= MILLION -> "${trim(v / MILLION)}M"
            a >= THOUSAND -> "${trim(v / THOUSAND)}K"
            else -> trim(v)
        }
    }

    /** Thousands separators, no decimals. */
    fun grouped(v: Double): String {
        val n = v.roundToLong()
        val digits = abs(n).toString().reversed().chunked(3).joinToString(",").reversed()
        return if (n < 0) "-$digits" else digits
    }

    /** One decimal at most, none when whole. */
    fun trim(v: Double): String {
        val tenths = (v * 10).roundToLong()
        val sign = if (tenths < 0) "-" else ""
        val a = abs(tenths)
        return if (a % 10 == 0L) "$sign${a / 10}" else "$sign${a / 10}.${a % 10}"
    }

    private const val PERCENT = 100.0
    private const val THOUSAND = 1_000.0
    private const val LAKH = 100_000.0
    private const val MILLION = 1_000_000.0
    private const val CRORE = 10_000_000.0
}

/** What a list component shows. */
data class ListView(
    val items: List<ListItem> = emptyList(),
    val total: Int = 0,
    val page: Int = 0,
    val loading: Boolean = false,
    val error: String? = null,
) {
    val hasMore: Boolean get() = items.size < total
}

/**
 * Pages of a `list` component's source: `GET <source.url>?page=&pageSize=&<params>`, params read from signals.
 * Plain logic, so the paging rules are unit-tested without UI.
 */
class ListLoader(
    node: Node,
    private val store: SignalStore,
    private val client: SduiClient,
    private val words: Phrasebook = InEnglish,
) {
    private val source: JsonObject = node.obj("source") ?: JsonObject(emptyMap())
    val url: String = source["url"]?.asText().orEmpty()
    private val params: JsonObject = source["params"] as? JsonObject ?: JsonObject(emptyMap())
    val pageSize: Int = node.int("pageSize") ?: DEFAULT_PAGE_SIZE
    val refreshOn: List<String> = node.strings("refreshOn")

    /** The signals whose change refetches the list: its params, search and filters. */
    val watched: List<String> =
        (
            Templates.signalsIn(params) +
                listOfNotNull(node.obj("search")?.get("bind")?.asText()) +
                (node.array("filters") ?: emptyList()).mapNotNull { (it as? JsonObject)?.get("bind")?.asText() }
        ).filter { it.isNotEmpty() }.distinct()

    private val state = MutableStateFlow(ListView())
    val view: StateFlow<ListView> = state.asStateFlow()

    fun pageUrl(page: Int): String {
        val resolved = Templates.resolve(params, store) as JsonObject
        val pairs =
            listOf("page" to page.toString(), "pageSize" to pageSize.toString()) +
                resolved.map { (k, v) -> k to v.asText() }
        return Urls.withQuery(url, pairs)
    }

    /** First page again ([more] false) or the next page appended. */
    suspend fun load(more: Boolean = false) {
        val current = state.value
        val page = if (more) current.page + 1 else 1
        state.value = current.copy(loading = true, error = null)
        val reply =
            try {
                client.get(pageUrl(page))
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught") e: Exception,
            ) {
                Reply(0, JsonPrimitive(e.message ?: ""))
            }
        state.value =
            if (reply.ok) {
                parse(reply.body)?.let { p ->
                    ListView(items = if (more) current.items + p.items else p.items, total = p.total, page = page)
                } ?: current.copy(loading = false, error = words(Phrase.ListUnreadable))
            } else {
                current.copy(loading = false, error = reply.problem.error.ifEmpty { words(Phrase.ListNotLoaded) })
            }
    }

    private fun parse(body: JsonElement): ListPage? =
        try {
            ListPage.parse(body)
        } catch (_: SerializationException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }

    companion object {
        const val DEFAULT_PAGE_SIZE = 25
    }
}

/** A chat component's thread. */
class ChatLoader(
    node: Node,
    private val client: SduiClient,
) {
    val url: String = node.obj("source")?.get("url")?.asText().orEmpty()
    val refreshOn: List<String> = node.strings("refreshOn")
    private val send: JsonObject? = node.obj("send")
    val sendUrl: String? = send?.get("url")?.asText()
    val bind: String? = send?.get("bind")?.asText()
    val busy: String? = send?.get("busy")?.asText()

    private val state = MutableStateFlow<ChatThread?>(null)
    val thread: StateFlow<ChatThread?> = state.asStateFlow()

    /** Reloads the thread; a failed load keeps what was shown. */
    suspend fun load() {
        val reply =
            try {
                client.get(url)
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught") e: Exception,
            ) {
                null
            }
        if (reply?.ok == true) {
            try {
                state.value = ChatThread.parse(reply.body)
            } catch (_: SerializationException) {
                // keep the last thread
            } catch (_: IllegalArgumentException) {
                // keep the last thread
            }
        }
    }
}
