package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.compose.SduiClient
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull

/**
 * Screens that keep up by themselves: `ScreenHost` loads a screen with `refresh` again that often, without a spinner and
 * without moving what is shown. The server says so for a screen it knows to change; here every other screen gets [SECONDS],
 * but for those where somebody types or chooses.
 */
class Fresh(
    private val client: SduiClient,
) : SduiClient by client {
    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        val reply = client.request(method, url, body)
        return if (reply.ok && isScreen(method, url)) reply.copy(body = kept(reply.body)) else reply
    }

    companion object {
        const val SECONDS = 30

        /** [screen] as it loads itself again. */
        fun kept(screen: JsonElement): JsonElement {
            if (screen !is JsonObject) return screen
            val own = (screen["refresh"] as? JsonPrimitive)?.intOrNull ?: 0
            return if (own > 0 || asks(screen["root"])) screen else JsonObject(screen + ("refresh" to JsonPrimitive(SECONDS)))
        }

        /** Whether somebody fills in something here: a field writes to the signal of its `bind`, as tabs do too. */
        private fun asks(part: JsonElement?): Boolean =
            when (part) {
                is JsonArray -> part.any { asks(it) }
                is JsonObject -> {
                    val type = (part["type"] as? JsonPrimitive)?.contentOrNull
                    type == "capture" || ("bind" in part && type != "tabs") || part.values.any { asks(it) }
                }
                else -> false
            }
    }
}
