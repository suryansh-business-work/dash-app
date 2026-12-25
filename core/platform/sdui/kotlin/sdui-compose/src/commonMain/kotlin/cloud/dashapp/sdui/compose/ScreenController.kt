package cloud.dashapp.sdui.compose

import cloud.dashapp.sdui.Action
import cloud.dashapp.sdui.ActionHost
import cloud.dashapp.sdui.ActionRunner
import cloud.dashapp.sdui.InEnglish
import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.Phrasebook
import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.Screen
import cloud.dashapp.sdui.SignalBus
import cloud.dashapp.sdui.SignalEvent
import cloud.dashapp.sdui.SignalStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull

/** What the app around the screens does: navigation, links, toasts and switching organization. */
interface ScreenEnvironment {
    fun navigate(route: String)

    fun back()

    fun openUrl(url: String)

    /** Opens the phone's share sheet for [url], as the server wrote it: `https`, or a path of the portal's website. */
    fun share(
        text: String,
        url: String,
    ) = Unit

    fun switchOrg(org: String)

    fun toast(
        text: String,
        tone: String,
    )
}

sealed interface ScreenState {
    data object Loading : ScreenState

    data class Ready(
        val screen: Screen,
        val store: SignalStore,
        val runner: ActionRunner,
    ) : ScreenState

    data class Failed(
        val status: Int,
        val message: String,
    ) : ScreenState
}

/** A question a `confirm` action is waiting on. */
data class PendingConfirm(
    val title: String,
    val text: String,
    val confirmLabel: String,
    val answer: CompletableDeferred<Boolean>,
)

/**
 * Loads `GET <screensUrl>/<route>` and keeps its state signals. Reloading the same route keeps what the person typed
 * and chose; another route starts from the server's state. Event signals on [bus] run the screen's `on` handlers.
 */
class ScreenController(
    private val client: SduiClient,
    private val screensUrl: String,
    val bus: SignalBus,
    private val env: ScreenEnvironment,
    private val scope: CoroutineScope,
    private val words: Phrasebook = InEnglish,
) : ActionHost {
    private val state = MutableStateFlow<ScreenState>(ScreenState.Loading)
    val screen: StateFlow<ScreenState> = state.asStateFlow()

    private val asking = MutableStateFlow<PendingConfirm?>(null)
    val confirming: StateFlow<PendingConfirm?> = asking.asStateFlow()

    var route: String = ""
        private set

    suspend fun open(route: String) {
        val same = route == this.route
        this.route = route
        val kept = (state.value as? ScreenState.Ready)?.takeIf { same }
        if (kept == null) state.value = ScreenState.Loading
        val reply =
            try {
                client.get("${screensUrl.trimEnd('/')}/${route.trimStart('/')}")
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught") e: Exception,
            ) {
                Reply(0)
            }
        if (route != this.route) return // the person moved on while this loaded
        if (!reply.ok) {
            if (kept == null) {
                state.value =
                    ScreenState.Failed(reply.status, reply.problem.error.ifEmpty { words(Phrase.of(reply.status)) })
            }
            return
        }
        val parsed = parse(reply.body)
        state.value =
            when {
                parsed == null -> ScreenState.Failed(reply.status, words(Phrase.PageUnreadable))
                !parsed.supported -> ScreenState.Failed(UPGRADE, words(Phrase.UpdateToOpen))
                kept != null -> {
                    parsed.state.forEach { (k, v) -> if (k !in kept.store.names()) kept.store[k] = v }
                    kept.copy(screen = parsed)
                }
                else -> {
                    val store = SignalStore(parsed.state)
                    ScreenState.Ready(parsed, store, ActionRunner(store, bus, this, words))
                }
            }
    }

    suspend fun reloadNow() = open(route)

    /** Runs the `on` handlers of the current screen that match [event] (exact name, `x.*` family or `*`). */
    suspend fun onSignal(event: SignalEvent) {
        val ready = state.value as? ScreenState.Ready ?: return
        ready.screen.on
            .filterKeys { SignalBus.matches(it, event.name) }
            .values
            .forEach { ready.runner.run(it, event.payload) }
    }

    fun run(
        actions: List<Action>,
        event: JsonElement = JsonNull,
    ) {
        val ready = state.value as? ScreenState.Ready ?: return
        if (actions.isNotEmpty()) scope.launch { ready.runner.run(actions, event) }
    }

    fun answer(yes: Boolean) {
        asking.value?.answer?.complete(yes)
        asking.value = null
    }

    override suspend fun call(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply = client.request(method, url, body)

    override fun navigate(route: String) = env.navigate(route)

    override fun back() = env.back()

    override fun reload() {
        scope.launch { reloadNow() }
    }

    override fun toast(
        text: String,
        tone: String,
    ) = env.toast(text, tone)

    override fun openUrl(url: String) = env.openUrl(url)

    override fun share(
        text: String,
        url: String,
    ) = env.share(text, url)

    override fun switchOrg(org: String) = env.switchOrg(org)

    override suspend fun confirm(
        title: String,
        text: String,
        confirmLabel: String,
    ): Boolean {
        val pending = PendingConfirm(title, text, confirmLabel, CompletableDeferred())
        asking.value = pending
        return pending.answer.await()
    }

    private fun parse(body: JsonElement): Screen? =
        try {
            cloud.dashapp.sdui.SduiJson
                .decodeFromJsonElement(Screen.serializer(), body)
        } catch (_: SerializationException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }

    companion object {
        /** Status of a screen whose schema is newer than this app. */
        const val UPGRADE = 426
    }
}
