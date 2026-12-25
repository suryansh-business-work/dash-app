package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.compose.SduiClient
import kotlinx.serialization.json.JsonElement

/** A step the server broke down on: no fault of the person, and nothing they can mend. */
data class Trouble(
    val method: String,
    /** The path, without ids and what was looked for. */
    val path: String,
    val status: Int,
) {
    /** What DashApp is told: which step it was, never what was in it. */
    fun broken(route: String): Broken = Broken(KIND, "The server answered $status to $method $path.", "", Clean.route(route), fatal = false)

    companion object {
        /** The Mobile Apps portal says by this name that somebody reported a step. */
        const val KIND = "ActionFailed"
        const val FIRST_FAULT = 500
    }
}

/** Remembers whether the last step of the person failed at the server, so that they can report it. */
class Troubles(
    private val client: SduiClient,
) : SduiClient by client {
    private var last: Trouble? = null

    /** What failed, once: a later message is about something else. */
    fun taken(): Trouble? = last.also { last = null }

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        if (method.equals("GET", ignoreCase = true)) return client.request(method, url, body)
        return noted(method, url) { client.request(method, url, body) }
    }

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply = noted("POST", url) { client.upload(url, name, bytes) }

    private suspend fun noted(
        method: String,
        url: String,
        call: suspend () -> Reply,
    ): Reply {
        last = null
        val reply = call()
        if (reply.status >= Trouble.FIRST_FAULT) last = Trouble(method.uppercase(), Clean.route(url.substringAfter("/api/")), reply.status)
        return reply
    }
}
