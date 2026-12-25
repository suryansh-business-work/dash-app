package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.Screen
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.SduiClient
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.put

/** One thing that broke, as the phone keeps it and the Mobile Apps portal gets it: never what a person typed. */
@Serializable
data class Broken(
    /** The kind of error, such as `IllegalStateException`. */
    val name: String,
    val message: String,
    /** Places in the code, one per line. */
    val stack: String,
    /** The route of the screen, without ids. */
    val screen: String,
    /** It ended the app; otherwise a screen did not open. */
    val fatal: Boolean,
    val times: Int = 1,
)

/** Keeps what ended the app and which screens did not open in [store], until the next start sends it. */
class Crashes(
    private val store: SecureStore,
) {
    /** The app is about to end because of [e]. Quick, and never a second crash. */
    fun crashed(
        e: Throwable,
        route: String,
    ) {
        runCatching { keep(Broken(e::class.simpleName ?: "Error", Clean.message(e), Clean.stack(e), Clean.route(route), fatal = true)) }
    }

    /** The screen [route] did not open; [why] is this app's own words. */
    fun screenFailed(
        route: String,
        why: String,
    ) {
        runCatching { keep(Broken("ScreenFailed", why, "", Clean.route(route), fatal = false)) }
    }

    /** What [client] answers, with an eye on screens that do not open. */
    fun watching(client: SduiClient): SduiClient = Watched(client, this)

    /**
     * Hands what was kept to [post], which answers the server's status. It is forgotten once the server has it or will
     * never take it; without a connection, or when the server is busy, it waits for the next start.
     */
    suspend fun send(post: suspend (List<Broken>) -> Int) {
        val all = read()
        if (all.isEmpty()) return
        val status =
            try {
                post(all)
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                BUSY
            }
        if (status != BUSY && status < DOWN) write(read().filter { it !in all })
    }

    /** The first few different errors: they are the ones that lead to the rest. */
    private fun keep(one: Broken) {
        val all = read()
        val i = all.indexOfFirst { it.copy(times = 1) == one }
        when {
            i >= 0 -> write(all.mapIndexed { n, it -> if (n == i) it.copy(times = it.times + 1) else it })
            all.size < MOST -> write(all + one)
            // A crash says more than a screen that did not open.
            one.fatal -> write(all.filter { it.fatal }.take(MOST - 1) + one)
        }
    }

    private fun read(): List<Broken> =
        runCatching { SduiJson.decodeFromString<List<Broken>>(store[KEY].orEmpty()) }.getOrDefault(emptyList())

    private fun write(all: List<Broken>) {
        store[KEY] = if (all.isEmpty()) null else SduiJson.encodeToString(all)
    }

    companion object {
        /** Where the errors are kept. */
        const val KEY = "crashes"
        private const val MOST = 5
        private const val BUSY = 429
        private const val DOWN = 500

        /** The call to the Mobile Apps portal about [errors] of this [phone]. */
        fun report(
            errors: List<Broken>,
            device: String,
            version: String,
            phone: Platform,
        ): JsonObject =
            buildJsonObject {
                put("device", device)
                put("platform", phone.system)
                put("version", version)
                put("model", phone.model)
                put("os", phone.os)
                put("errors", SduiJson.encodeToJsonElement(errors))
            }
    }
}

/** Tells [crashes] of a screen the server could not make, or that this app cannot read. No connection is not an error. */
private class Watched(
    private val client: SduiClient,
    private val crashes: Crashes,
) : SduiClient {
    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        val reply = client.request(method, url, body)
        if (method == "GET" && SCREENS in url) {
            val route = url.substringAfter(SCREENS)
            when {
                reply.status >= SERVER -> crashes.screenFailed(route, "The server answered ${reply.status}.")
                reply.ok && !readable(reply.body) -> crashes.screenFailed(route, "This page could not be read.")
            }
        }
        return reply
    }

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply = client.upload(url, name, bytes)

    override suspend fun photo(): ByteArray? = client.photo()

    override suspend fun picture(url: String): ByteArray? = client.picture(url)

    private fun readable(body: JsonElement): Boolean =
        try {
            SduiJson.decodeFromJsonElement<Screen>(body)
            true
        } catch (_: SerializationException) {
            false
        } catch (_: IllegalArgumentException) {
            false
        }

    private companion object {
        const val SCREENS = "/screens/"
        const val SERVER = 500
    }
}

/** Takes out of an error what could be somebody's: words in quotes, addresses, tokens and numbers. */
internal object Clean {
    /** Errors whose words come from the language or a library. Others may repeat what was typed: only their kind is told. */
    private val PLAIN =
        setOf(
            "ArithmeticException",
            "ClassCastException",
            "ConcurrentModificationException",
            "IllegalStateException",
            "IndexOutOfBoundsException",
            "ArrayIndexOutOfBoundsException",
            "NullPointerException",
            "OutOfMemoryError",
            "UninitializedPropertyAccessException",
        )
    private val QUOTED = Regex("\"[^\"]*\"|'[^']*'|`[^`]*`")
    private val ADDRESS = Regex("\\S*(?:@|://)\\S*")
    private val TOKEN = Regex("[A-Za-z0-9+/=_-]{24,}")
    private val NUMBER = Regex("\\+?\\d[\\d ()-]{4,}\\d|\\d{4,}")

    /** `at some.Class.method(File.kt:12)`, and an iPhone's `at 3   App   0x1f3 kfun:some.Class#method + 12`. */
    private val PLACE = Regex("at (?:[\\w.$/<>@-]+\\([\\w .$:<>-]*\\)|\\d+ +\\S+ +0x[0-9a-fA-F]+ .*)")
    private val MORE = Regex("\\.\\.\\. \\d+ more")

    /** Only a full class name: a message of more lines could have a line that starts alike. */
    private val CAUSE = Regex("Caused by: [\\w$]+(?:\\.[\\w$]+)+(?=:|$)")
    private val WORD = Regex("[a-z][a-z-]{0,23}")

    private const val MESSAGE = 200

    /** Places kept of the error and of each of its causes, so that a long way in does not push the causes out. */
    private const val PLACES = 12
    private const val LINES = 40
    private const val LINE = 200
    private const val PARTS = 8

    fun message(e: Throwable): String {
        if (e is ApiException) return "The server answered ${e.status}."
        if (e::class.simpleName !in PLAIN) return ""
        return listOf(QUOTED to "[value]", ADDRESS to "[address]", TOKEN to "[token]", NUMBER to "#")
            .fold(e.message.orEmpty().lineSequence().first()) { text, (what, word) -> text.replace(what, word) }
            .take(MESSAGE)
    }

    /** The first places in the code [e] and its causes went through, and the kinds of the causes; no messages. */
    fun stack(e: Throwable): String {
        var places = 0
        return e
            .stackTraceToString()
            .lineSequence()
            .map { it.trim() }
            .mapNotNull { line ->
                val cause = CAUSE.matchAt(line, 0)?.value
                if (cause != null) places = 0
                cause ?: line.takeIf { (PLACE.matches(it) || MORE.matches(it)) && places++ < PLACES }
            }.take(LINES)
            .joinToString("\n") { it.take(LINE) }
    }

    /** The words of a route; ids and what was looked for go. */
    fun route(route: String): String =
        route
            .substringBefore('?')
            .removePrefix("app:")
            .split('/')
            .filter { it.isNotEmpty() }
            .take(PARTS)
            .joinToString("/") { if (WORD.matches(it)) it else ":id" }
}
