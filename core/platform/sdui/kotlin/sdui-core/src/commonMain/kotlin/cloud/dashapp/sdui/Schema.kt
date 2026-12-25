package cloud.dashapp.sdui

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull

/** The schema version this runtime renders. A screen with a higher version asks the person to update the app. */
const val SCHEMA_VERSION = 1

/** The JSON settings every SDUI document is read with: unknown keys are ignored so older apps keep working. */
val SduiJson: Json =
    Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = false
        classDiscriminator = "type"
    }

/**
 * One screen sent by the server. [state] holds the initial values of the screen's state signals; [on] maps an
 * event signal (for example `ticket.message`) to the actions that run whenever it is emitted.
 */
@Serializable
data class Screen(
    val schema: Int = SCHEMA_VERSION,
    val id: String,
    val title: String = "",
    val state: JsonObject = JsonObject(emptyMap()),
    val root: Node,
    val on: Map<String, @Serializable(with = ActionListSerializer::class) List<Action>> = emptyMap(),
    /** Seconds after which the screen loads itself again; 0 for never. */
    val refresh: Int = 0,
) {
    val supported: Boolean get() = schema <= SCHEMA_VERSION

    companion object {
        fun parse(text: String): Screen = SduiJson.decodeFromString(serializer(), text)
    }
}

/**
 * A component in the tree: its [type] picks the renderer, every other key is a property. Nodes stay untyped on
 * purpose, so the server can send components an app registers itself and an older app skips types it lacks.
 */
@Serializable(with = NodeSerializer::class)
class Node(
    val props: JsonObject,
) {
    val type: String = props.string("type") ?: throw SerializationException("A node needs a type.")
    val id: String? get() = props.string("id")

    val children: List<Node> by lazy {
        (props["children"] as? JsonArray)?.map { SduiJson.decodeFromJsonElement(NodeSerializer, it) } ?: emptyList()
    }

    val visibleWhen: Condition? by lazy { condition("visibleWhen") }

    fun string(key: String): String? = props.string(key)

    fun int(key: String): Int? = (props[key] as? JsonPrimitive)?.intOrNull

    fun double(key: String): Double? = (props[key] as? JsonPrimitive)?.doubleOrNull

    fun bool(key: String): Boolean? = (props[key] as? JsonPrimitive)?.booleanOrNull

    fun obj(key: String): JsonObject? = props[key] as? JsonObject

    fun array(key: String): JsonArray? = props[key] as? JsonArray

    fun strings(key: String): List<String> = array(key)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull } ?: emptyList()

    fun actions(key: String): List<Action> = props[key]?.let { Actions.parse(it) } ?: emptyList()

    fun condition(key: String): Condition? = props[key]?.let { SduiJson.decodeFromJsonElement(Condition.serializer(), it) }

    fun nodes(key: String): List<Node> = array(key)?.map { SduiJson.decodeFromJsonElement(NodeSerializer, it) } ?: emptyList()

    override fun equals(other: Any?): Boolean = other is Node && other.props == props

    override fun hashCode(): Int = props.hashCode()

    override fun toString(): String = "Node($type${id?.let { "#$it" } ?: ""})"
}

internal fun JsonObject.string(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

object NodeSerializer : KSerializer<Node> {
    override val descriptor: SerialDescriptor = JsonObject.serializer().descriptor

    override fun deserialize(decoder: Decoder): Node = Node(JsonObject.serializer().deserialize(decoder))

    override fun serialize(
        encoder: Encoder,
        value: Node,
    ) = JsonObject.serializer().serialize(encoder, value.props)
}

/**
 * When a node shows or a button is enabled: `{ "signal": "tickets.status", "op": "eq", "value": "open" }`, or a
 * combination with [all], [any] and [not]. Ops: `truthy` (default), `falsy`, `eq`, `ne`, `in`, `empty`, `notEmpty`.
 */
@Serializable
data class Condition(
    val signal: String? = null,
    val op: String = "truthy",
    val value: JsonElement? = null,
    val all: List<Condition>? = null,
    val any: List<Condition>? = null,
    val not: Condition? = null,
)

/** Colour intent shared by badges, banners, KPIs and buttons. */
object Tone {
    const val NEUTRAL = "neutral"
    const val ACCENT = "accent"
    const val INFO = "info"
    const val SUCCESS = "success"
    const val WARNING = "warning"
    const val ERROR = "error"
}

@Serializable
data class Badge(
    val text: String,
    val tone: String = Tone.NEUTRAL,
)

/** One row of a `list` component, as a list source answers it. */
@Serializable
data class ListItem(
    val id: String,
    val title: String,
    /** A small picture before the title; it only decorates. */
    val image: String? = null,
    val subtitle: String? = null,
    val meta: List<String> = emptyList(),
    val badge: Badge? = null,
    val progress: Double? = null,
    val trailing: String? = null,
    @Serializable(with = ActionListSerializer::class)
    val onClick: List<Action> = emptyList(),
)

/** A page of a list source: `GET <source.url>?page=&pageSize=&<params>`. */
@Serializable
data class ListPage(
    val items: List<ListItem> = emptyList(),
    val total: Int = 0,
    val page: Int = 1,
    val pageSize: Int = 20,
) {
    val hasMore: Boolean get() = page * pageSize < total

    companion object {
        fun parse(element: JsonElement): ListPage = SduiJson.decodeFromJsonElement(serializer(), element)
    }
}

/** One message of a `chat` component. [mine] is decided by the server for the signed-in person. */
@Serializable
data class ChatMessage(
    val id: String,
    val body: String,
    val authorName: String,
    val role: String,
    val mine: Boolean = false,
    val at: String,
)

@Serializable
data class ChatThread(
    val messages: List<ChatMessage> = emptyList(),
    val canSend: Boolean = true,
) {
    companion object {
        fun parse(element: JsonElement): ChatThread = SduiJson.decodeFromJsonElement(serializer(), element)
    }
}

/** One entry of the app's navigation, from the server's `nav` answer. */
@Serializable
data class NavItem(
    val id: String,
    val label: String,
    val route: String,
    val icon: String = "",
    val badge: Int? = null,
)

@Serializable
data class Nav(
    val items: List<NavItem> = emptyList(),
    val signalsUrl: String? = null,
)

/** One event signal the server pushes (`GET signals?after=`): a ticket got a message, an invoice was paid. */
@Serializable
data class ServerSignal(
    val name: String,
    val data: JsonElement? = null,
)

@Serializable
data class SignalBatch(
    val cursor: String,
    val items: List<ServerSignal> = emptyList(),
)

/** Field errors a request answered with (422 `{ error, fields }`), kept in the form's errors signal. */
@Serializable
data class ApiProblem(
    val error: String = "",
    val fields: Map<String, String> = emptyMap(),
)
