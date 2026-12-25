package cloud.dashapp.sdui

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Prefix of a value that reads a state signal when the action runs: `"$signal:ticket.body"`. */
const val SIGNAL_REF = "\$signal:"

/** A value that reads the payload of the event signal that started the actions: `"$event"`, `"$event.ticketId"`. */
const val EVENT_REF = "\$event"

object Templates {
    /** Replaces signal and event references anywhere inside [element]. */
    fun resolve(
        element: JsonElement,
        store: SignalStore,
        event: JsonElement = JsonNull,
    ): JsonElement =
        when (element) {
            is JsonObject -> JsonObject(element.mapValues { resolve(it.value, store, event) })
            is JsonArray -> JsonArray(element.map { resolve(it, store, event) })
            is JsonPrimitive -> primitive(element, store, event)
        }

    private fun primitive(
        p: JsonPrimitive,
        store: SignalStore,
        event: JsonElement,
    ): JsonElement {
        if (!p.isString) return p
        val s = p.content
        return when {
            s.startsWith(SIGNAL_REF) -> store[s.removePrefix(SIGNAL_REF)]
            s == EVENT_REF -> event
            s.startsWith("$EVENT_REF.") -> path(event, s.removePrefix("$EVENT_REF."))
            else -> p
        }
    }

    private fun path(
        root: JsonElement,
        dotted: String,
    ): JsonElement =
        dotted.split('.').fold(root) { at, key ->
            (at as? JsonObject)?.get(key) ?: return JsonNull
        }

    /** The signal names a template reads, so a list can refetch when one of them changes. */
    fun signalsIn(element: JsonElement?): List<String> =
        when (element) {
            null -> emptyList()
            is JsonObject -> element.values.flatMap { signalsIn(it) }
            is JsonArray -> element.flatMap { signalsIn(it) }
            is JsonPrimitive ->
                if (element.isString && element.content.startsWith(SIGNAL_REF)) {
                    listOf(element.content.removePrefix(SIGNAL_REF))
                } else {
                    emptyList()
                }
        }.distinct()
}

object Conditions {
    fun evaluate(
        c: Condition?,
        store: SignalStore,
    ): Boolean {
        if (c == null) return true
        c.all?.let { list -> if (!list.all { evaluate(it, store) }) return false }
        c.any?.let { list -> if (list.none { evaluate(it, store) }) return false }
        c.not?.let { if (evaluate(it, store)) return false }
        val name = c.signal ?: return true
        val v = store[name]
        val want = c.value ?: JsonNull
        return when (c.op) {
            "eq" -> same(v, want)
            "ne" -> !same(v, want)
            "in" -> (want as? JsonArray)?.any { same(v, it) } ?: false
            "empty" -> v.isBlankValue()
            "notEmpty" -> !v.isBlankValue()
            "falsy" -> !v.truthy()
            else -> v.truthy()
        }
    }

    /** Signals the condition reads, so the UI can re-evaluate it only when they change. */
    fun signalsIn(c: Condition?): List<String> =
        if (c == null) {
            emptyList()
        } else {
            (listOfNotNull(c.signal) + (c.all ?: emptyList()).flatMap(::signalsIn) +
                (c.any ?: emptyList()).flatMap(::signalsIn) + signalsIn(c.not)).distinct()
        }

    /** Numbers compare by value (1 == 1.0), everything else as JSON. */
    private fun same(
        a: JsonElement,
        b: JsonElement,
    ): Boolean {
        if (a is JsonPrimitive && b is JsonPrimitive && !a.isString && !b.isString) {
            val x = a.content.toDoubleOrNull()
            val y = b.content.toDoubleOrNull()
            if (x != null && y != null) return x == y
        }
        return a == b
    }
}

/** What an API call answered. */
data class Reply(
    val status: Int,
    val body: JsonElement = JsonNull,
) {
    val ok: Boolean get() = status in 200..299

    val problem: ApiProblem
        get() =
            try {
                SduiJson.decodeFromJsonElement(ApiProblem.serializer(), body)
            } catch (_: SerializationException) {
                ApiProblem()
            } catch (_: IllegalArgumentException) {
                ApiProblem()
            }
}

/** What actions need from the app around them: the network, navigation and the platform. */
interface ActionHost {
    suspend fun call(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply

    fun navigate(route: String)

    fun back()

    fun reload()

    fun toast(
        text: String,
        tone: String,
    )

    fun openUrl(url: String)

    fun share(
        text: String,
        url: String,
    )

    fun switchOrg(org: String)

    suspend fun confirm(
        title: String,
        text: String,
        confirmLabel: String,
    ): Boolean
}

/**
 * Runs actions against a screen's signals. Network failures never escape: they become a toast (or the request's
 * `onError`), so a tap can not crash the app.
 */
class ActionRunner(
    private val store: SignalStore,
    private val bus: SignalBus,
    private val host: ActionHost,
    private val words: Phrasebook = InEnglish,
) {
    suspend fun run(
        actions: List<Action>,
        event: JsonElement = JsonNull,
    ) {
        for (a in actions) {
            if (!runOne(a, event)) return
        }
    }

    /** False stops the rest of the list (a refused confirmation). */
    private suspend fun runOne(
        a: Action,
        event: JsonElement,
    ): Boolean {
        when (a) {
            is Action.Navigate -> host.navigate(route(a.route, event))
            Action.Back -> host.back()
            Action.Reload -> host.reload()
            is Action.Request -> request(a, event)
            is Action.Emit -> bus.emit(a.signal, Templates.resolve(a.value ?: JsonNull, store, event))
            is Action.Set -> store[a.signal] = Templates.resolve(a.value ?: JsonNull, store, event)
            is Action.Toast -> host.toast(a.text, a.tone)
            is Action.OpenUrl -> host.openUrl(route(a.url, event))
            is Action.Share -> route(a.url, event).takeIf { it.isNotEmpty() }?.let { host.share(route(a.text, event), it) }
            is Action.SwitchOrg -> host.switchOrg(a.org)
            is Action.Confirm ->
                if (host.confirm(a.title, a.text, a.confirmLabel)) run(a.then, event) else return false
            is Action.Unknown -> Unit
        }
        return true
    }

    /** A route may read the answer that started the actions (`"$event.route"`: a new record's page) or a signal. */
    private fun route(
        template: String,
        event: JsonElement,
    ): String = Templates.resolve(JsonPrimitive(template), store, event).asText()

    private suspend fun request(
        a: Action.Request,
        event: JsonElement,
    ) {
        if (a.busy != null && store[a.busy].truthy()) return // already running: a double tap sends once
        a.busy?.let { store[it] = JsonPrimitive(true) }
        a.errors?.let { store[it] = JsonObject(emptyMap()) }
        val reply =
            try {
                host.call(a.method, a.url, a.body?.let { Templates.resolve(it, store, event) })
            } catch (e: CancellationException) {
                a.busy?.let { store[it] = JsonPrimitive(false) }
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                // What the library says of it is for nobody who uses the app.
                Reply(0, JsonObject(mapOf("error" to JsonPrimitive(words(Phrase.Offline)))))
            }
        a.busy?.let { store[it] = JsonPrimitive(false) }
        if (reply.ok) {
            a.into?.let { store[it] = reply.body }
            run(a.onSuccess, reply.body)
            return
        }
        val problem = reply.problem
        a.errors?.let { name -> store[name] = JsonObject(problem.fields.mapValues { JsonPrimitive(it.value) }) }
        if (a.onError.isNotEmpty()) {
            run(a.onError, reply.body)
        } else {
            host.toast(problem.error.ifEmpty { words(Phrase.of(reply.status)) }, Tone.ERROR)
        }
    }

    companion object {
        fun errorText(status: Int): String = Phrase.of(status).text
    }
}

/**
 * Pulls the server's event signals (`GET <url>?after=<cursor>`, answered within ~25 s) and emits them on [bus].
 * After a failure it waits, doubling up to [maxBackoffMs], and continues from the last cursor it saw.
 */
class SignalFeed(
    private val bus: SignalBus,
    private val fetch: suspend (cursor: String?) -> SignalBatch,
    private val minBackoffMs: Long = 1_000,
    private val maxBackoffMs: Long = 30_000,
) {
    var cursor: String? = null
        private set

    /** Runs until cancelled. Emits each batch's signals in order; [delivered] counts them for tests. */
    fun run(): Flow<Int> =
        flow {
            var backoff = minBackoffMs
            while (true) {
                val batch =
                    try {
                        fetch(cursor)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (
                        @Suppress("TooGenericExceptionCaught") e: Exception,
                    ) {
                        null
                    }
                if (batch == null) {
                    delay(backoff)
                    backoff = (backoff * 2).coerceAtMost(maxBackoffMs)
                    continue
                }
                backoff = minBackoffMs
                val first = cursor == null
                cursor = batch.cursor
                // The first answer only sets the starting point: older signals were already shown on the screen.
                if (!first) {
                    batch.items.forEach { bus.emit(it.name, it.data ?: JsonNull) }
                    emit(batch.items.size)
                }
            }
        }
}
