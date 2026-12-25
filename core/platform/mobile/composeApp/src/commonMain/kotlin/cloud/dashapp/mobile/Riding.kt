package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.SduiClient
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

/** Something a rider did without a connection. */
@Serializable
data class Waiting(
    val method: String,
    val url: String,
    val body: JsonElement? = null,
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
            val reply = if (read().isEmpty()) attempt { client.request(method, url, body) } else null
            if (reply == null) write(read() + Waiting(method, url, body))
            reply ?: Reply(KEPT, buildJsonObject { put("waiting", true) })
        }
    }

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply = client.upload(url, name, bytes)

    override suspend fun photo(): ByteArray? = client.photo()

    /** Sends what waits, as far as the connection lets it. */
    suspend fun flush() = one.withLock { sendAll() }

    private suspend fun sendAll() {
        while (true) {
            val first = read().firstOrNull() ?: return
            val reply = attempt { client.request(first.method, first.url, first.body) } ?: return
            // Signed out, or the server is down: later. Any other answer is final, a refusal too.
            if (reply.status == SIGNED_OUT || reply.status >= DOWN) return
            write(read().drop(1))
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
