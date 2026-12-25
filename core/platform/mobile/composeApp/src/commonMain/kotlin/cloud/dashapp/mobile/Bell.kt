package cloud.dashapp.mobile

import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import cloud.dashapp.sdui.SignalBus
import cloud.dashapp.sdui.compose.SduiClient
import cloud.dashapp.sdui.compose.get
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.intOrNull

/** How many messages of the business a customer has not read: the number on the bell. The messages are the [ROUTE] screen. */
class Inbox(
    private val client: SduiClient,
) {
    private val count = MutableStateFlow(0)
    val unread: StateFlow<Int> = count.asStateFlow()

    /** Asks the Customers portal; without an answer the number stays as it was. */
    suspend fun look(org: String) {
        val reply =
            try {
                client.get("/api/public/customers/$org/me/inbox/count")
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                return // offline
            }
        if (!reply.ok) return
        ((reply.body as? JsonObject)?.get("unread") as? JsonPrimitive)?.intOrNull?.let { count.value = it }
    }

    companion object {
        const val ROUTE = "inbox"

        /** The event signal the server's screen emits when messages were read. */
        const val READ = "inbox.read"
        const val EVERY_MS = 60_000L
        private const val MOST = 99

        /** The number as the bell has room for it. */
        fun label(unread: Int): String = if (unread > MOST) "$MOST+" else unread.toString()
    }
}

/** Looks for new messages at every page, every minute, and when some were read. */
@Composable
internal fun InboxRounds(
    inbox: Inbox,
    org: String,
    route: String,
    bus: SignalBus,
) {
    LaunchedEffect(inbox, org, route) {
        while (true) {
            inbox.look(org)
            delay(Inbox.EVERY_MS)
        }
    }
    LaunchedEffect(inbox, org, bus) { bus.on(Inbox.READ).collect { inbox.look(org) } }
}

/** The way to the messages, with how many are new. */
@Composable
internal fun Bell(
    inbox: Inbox,
    onOpen: () -> Unit,
) {
    val unread by inbox.unread.collectAsState()
    val words = LocalWords.current
    val said = if (unread > 0) words(Word.NewMessages, unread) else words(Word.Messages)
    TextButton(onClick = onOpen, modifier = Modifier.testTag("bell").semantics { contentDescription = said }) {
        BadgedBox(badge = { if (unread > 0) Badge(Modifier.testTag("bell:count")) { Text(Inbox.label(unread)) } }) { Text("🔔") }
    }
}
