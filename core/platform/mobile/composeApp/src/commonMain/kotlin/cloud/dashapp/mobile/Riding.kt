package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.SduiClient
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlin.io.encoding.Base64
import kotlin.random.Random

/** Something a rider did without a connection. */
@Serializable
data class Waiting(
    /** The method, or a picture's file name. */
    val method: String,
    val url: String,
    val body: JsonElement? = null,
    /** A picture's mark: its bytes wait in the store under it, and a later [body] names the picture by it. */
    val picture: String = "",
)

/**
 * Keeps what a rider does at a stop when there is no connection, and sends it in the same order later. The Fleet portal
 * takes the same step twice without harm, so a step whose answer got lost is sent again. Everything else passes through.
 */
class Outbox(
    private val client: SduiClient,
    private val store: SecureStore,
) : SduiClient {
    private val one = Mutex()

    /** The files of pictures that waited, by their marks: a step on the screen may still name them so. */
    private val arrived = mutableMapOf<String, JsonElement>()

    private fun read(): List<Waiting> =
        store[SecureStore.QUEUE]?.let { runCatching { SduiJson.decodeFromString<List<Waiting>>(it) }.getOrNull() }.orEmpty()

    private fun write(all: List<Waiting>) {
        store[SecureStore.QUEUE] = if (all.isEmpty()) null else SduiJson.encodeToString(all)
    }

    /** How much is still to be sent. */
    val size: Int get() = read().size

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        val keeps = !method.equals("GET", ignoreCase = true) && STEP in url
        if (!keeps) return client.request(method, url, body)
        return one.withLock {
            sendAll()
            // What happened first goes first.
            val now = body?.let { b -> arrived.entries.fold(b) { step, (mark, file) -> filled(step, mark, file) } }
            val reply = if (read().isEmpty()) attempt { client.request(method, url, now) } else null
            if (reply == null) write(read() + Waiting(method, url, now))
            reply ?: Reply(KEPT, buildJsonObject { put("waiting", true) })
        }
    }

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply =
        one.withLock {
            sendAll()
            (if (read().isEmpty()) attempt { client.upload(url, name, bytes) } else null)
                ?: later(url, name, bytes)
                ?: error("The picture could not be kept.")
        }

    /** Keeps a picture for later; its mark stands in for the file. Null when the phone has no room for it. */
    private fun later(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply? {
        val mark = PICTURE + Random.nextLong().toULong().toString(HEX)
        val text = Base64.encode(bytes)
        store[mark] = text
        if (store[mark] != text) return null
        write(read() + Waiting(name, url, picture = mark))
        return Reply(KEPT, buildJsonObject { put(MARK, mark) })
    }

    /** Sends one that waited; null when there is no connection. A picture that arrived takes its mark's place. */
    private suspend fun send(w: Waiting): Reply? {
        if (w.picture.isEmpty()) return attempt { client.request(w.method, w.url, w.body) }
        val bytes = store[w.picture]?.let { runCatching { Base64.decode(it) }.getOrNull() } ?: return Reply(LOST)
        return attempt { client.upload(w.url, w.method, bytes) }
    }

    private fun settled(
        first: Waiting,
        reply: Reply,
    ) {
        val rest = read().drop(1)
        if (first.picture.isEmpty()) return write(rest)
        val file = if (reply.ok) reply.body ?: JsonNull else JsonNull
        arrived[first.picture] = file
        write(rest.map { w -> w.copy(body = w.body?.let { filled(it, first.picture, file) }) })
        store[first.picture] = null
    }

    private fun filled(
        body: JsonElement,
        mark: String,
        file: JsonElement,
    ): JsonElement =
        when {
            body is JsonObject && (body[MARK] as? JsonPrimitive)?.contentOrNull == mark -> file
            body is JsonObject -> JsonObject(body.mapValues { filled(it.value, mark, file) })
            body is JsonArray -> JsonArray(body.map { filled(it, mark, file) })
            else -> body
        }

    override suspend fun picture(url: String): ByteArray? = client.picture(url)

    override suspend fun photo(): ByteArray? = client.photo()

    /** Sends what waits, as far as the connection lets it. */
    suspend fun flush() = one.withLock { sendAll() }

    private suspend fun sendAll() {
        while (true) {
            val first = read().firstOrNull() ?: return
            val reply = send(first) ?: return
            // Signed out, or the server is down: later. Any other answer is final, a refusal too.
            if (reply.status == SIGNED_OUT || reply.status >= DOWN) return
            settled(first, reply)
        }
    }

    private suspend fun attempt(block: suspend () -> Reply): Reply? =
        try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            null
        }

    private companion object {
        /** The steps at a stop: arriving, delivering, failing. */
        const val STEP = "/fleet/ride/stops/"
        const val KEPT = 202
        const val SIGNED_OUT = 401
        const val DOWN = 500
        const val LOST = 410
        const val HEX = 16
        const val PICTURE = "queue.picture."
        const val MARK = "waiting"
    }
}

/** What a rider's app does by itself while it is open: sends what waits, and on duty where the rider is. */
class Riding(
    private val platform: Platform,
    private val api: SduiClient,
    private val outbox: Outbox,
) {
    /** Once around; false when the rider is off duty or nothing could be reached. */
    suspend fun round(org: String): Boolean =
        try {
            outbox.flush()
            val day = api.request("GET", "/api/o/$org/fleet/ride", null)
            val rider = (day.body as? JsonObject)?.get("rider") as? JsonObject
            val on = (rider?.get("duty") as? JsonPrimitive)?.contentOrNull == "on"
            val place = if (on) platform.locate() else null
            place?.let {
                val here =
                    buildJsonObject {
                        put("lat", it.lat)
                        put("lng", it.lng)
                    }
                api.request("POST", "/api/o/$org/fleet/ride/place", here).ok
            } ?: false
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            false
        }

    companion object {
        const val EVERY_MS = 30_000L
    }
}
