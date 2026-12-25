package cloud.dashapp.sdui

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * What a tap, a submit or an event signal does. Actions run in order; a `request` runs its `onSuccess` or
 * `onError` list afterwards. An action type this app does not know is skipped (see [Actions.parse]).
 */
@Serializable
sealed interface Action {
    /** Opens another screen of the app: `project/42`, `support`. */
    @Serializable
    @SerialName("navigate")
    data class Navigate(
        val route: String,
    ) : Action

    @Serializable
    @SerialName("back")
    data object Back : Action

    /** Fetches the current screen again. */
    @Serializable
    @SerialName("reload")
    data object Reload : Action

    /**
     * Calls the portal's API. [body] may hold `"$signal:<name>"` references, read when the action runs. While it
     * runs, the [busy] signal is true; a 422 answer puts its field errors in the [errors] signal; [into] keeps the
     * answer.
     */
    @Serializable
    @SerialName("request")
    data class Request(
        val method: String = "POST",
        val url: String,
        val body: JsonElement? = null,
        val busy: String? = null,
        val errors: String? = null,
        val into: String? = null,
        @Serializable(with = ActionListSerializer::class)
        val onSuccess: List<Action> = emptyList(),
        @Serializable(with = ActionListSerializer::class)
        val onError: List<Action> = emptyList(),
    ) : Action

    /** Sends an event signal to every listener (`ticket.sent`), with an optional payload. */
    @Serializable
    @SerialName("emit")
    data class Emit(
        val signal: String,
        val value: JsonElement? = null,
    ) : Action

    /** Writes a state signal (`projects.status` = `"completed"`). */
    @Serializable
    @SerialName("set")
    data class Set(
        val signal: String,
        val value: JsonElement? = null,
    ) : Action

    @Serializable
    @SerialName("toast")
    data class Toast(
        val text: String,
        val tone: String = Tone.NEUTRAL,
    ) : Action

    @Serializable
    @SerialName("openUrl")
    data class OpenUrl(
        val url: String,
    ) : Action

    /** Hands [text] and a page anybody may open to the phone's share sheet. [url] is `https`, or a path of the portal's website. */
    @Serializable
    @SerialName("share")
    data class Share(
        val text: String,
        val url: String,
    ) : Action

    /** Switches the whole app to another organization the person belongs to. */
    @Serializable
    @SerialName("switchOrg")
    data class SwitchOrg(
        val org: String,
    ) : Action

    /** Asks first; runs [then] only when the person agrees. */
    @Serializable
    @SerialName("confirm")
    data class Confirm(
        val title: String,
        val text: String = "",
        val confirmLabel: String = "Confirm",
        @Serializable(with = ActionListSerializer::class)
        val then: List<Action> = emptyList(),
    ) : Action

    /** An action type from a newer server: skipped. */
    data class Unknown(
        val type: String,
    ) : Action
}

object Actions {
    /** Reads one action or a list of them, keeping the ones this app knows and marking the rest [Action.Unknown]. */
    fun parse(element: JsonElement): List<Action> =
        when (element) {
            is JsonArray -> element.map(::one)
            is JsonObject -> listOf(one(element))
            else -> emptyList()
        }

    private fun one(element: JsonElement): Action =
        try {
            SduiJson.decodeFromJsonElement(Action.serializer(), element)
        } catch (e: SerializationException) {
            val type = ((element as? JsonObject)?.get("type") as? JsonPrimitive)?.content ?: ""
            Action.Unknown(type.ifEmpty { e.message ?: "invalid" })
        } catch (e: IllegalArgumentException) {
            Action.Unknown(e.message ?: "invalid")
        }

    fun encode(actions: List<Action>): JsonArray =
        JsonArray(
            actions.filterNot { it is Action.Unknown }.map { SduiJson.encodeToJsonElement(Action.serializer(), it) },
        )
}

/** A `List<Action>` that skips unknown action types instead of failing the whole screen. */
object ActionListSerializer : KSerializer<List<Action>> {
    override val descriptor: SerialDescriptor = JsonArray.serializer().descriptor

    override fun deserialize(decoder: Decoder): List<Action> = Actions.parse(JsonArray.serializer().deserialize(decoder))

    override fun serialize(
        encoder: Encoder,
        value: List<Action>,
    ) = JsonArray.serializer().serialize(encoder, Actions.encode(value))
}
