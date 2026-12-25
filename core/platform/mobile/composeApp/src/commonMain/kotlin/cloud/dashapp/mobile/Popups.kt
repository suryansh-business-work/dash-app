package cloud.dashapp.mobile

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.Pictures
import cloud.dashapp.sdui.compose.SduiClient
import cloud.dashapp.sdui.compose.get
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

/** A pop-up as the Marketing portal sends it. */
@Serializable
data class Popup(
    val id: String,
    val title: String? = null,
    val body: String? = null,
    /** Its picture: a path at the Marketing portal. */
    val image: String? = null,
    val ctaLabel: String? = null,
    val ctaUrl: String? = null,
    val linkUrl: String? = null,
) {
    /** Where its button leads. */
    val target: String get() = ctaUrl.orEmpty().ifEmpty { linkUrl.orEmpty() }
}

/**
 * The pop-up the business shows in its customers' app. The Marketing portal says which one is on, and never the same again
 * once it was closed. It knows a customer by a text the Customers portal makes for this, the same on all their phones, so
 * closing it on one counts on all.
 */
class Popups(
    private val client: SduiClient,
    private val system: String,
    private val marketing: String = Config.MARKETING_URL,
) {
    private val showing = MutableStateFlow<Popup?>(null)
    val popup: StateFlow<Popup?> = showing.asStateFlow()
    private var visitor = ""

    /** Asks once, when the app opens. Without an answer there is no pop-up. */
    suspend fun look(org: String) {
        val who = text(asked { client.get("/api/public/customers/$org/me/visitor") }, "visitor")
        if (who.isEmpty()) return
        visitor = who
        val said = asked { client.get("$marketing/api/p/$org/popups?platform=$system&visitor=$who") }
        val one = (said?.body as? JsonObject)?.get("popup") as? JsonObject ?: return
        val popup = runCatching { SduiJson.decodeFromJsonElement<Popup>(one) }.getOrNull() ?: return
        showing.value = popup
        tell(org, popup.id, "view")
    }

    /** Closed: it does not come back. */
    suspend fun close(org: String) = over(org, "close")

    /** Its button was pressed, which closes it too. */
    suspend fun press(org: String) = over(org, "click", "close")

    /** It goes at once; Marketing hears of it when it can. */
    private suspend fun over(
        org: String,
        vararg what: String,
    ) {
        val id = showing.value?.id ?: return
        showing.value = null
        what.forEach { tell(org, id, it) }
    }

    /** The address of [popup]'s picture, if it has one. */
    fun picture(popup: Popup): String? = popup.image?.takeIf { it.startsWith("/api/") }?.let { marketing + it }

    private suspend fun tell(
        org: String,
        id: String,
        what: String,
    ) {
        val body =
            buildJsonObject {
                put("visitor", visitor)
                put("kind", what)
                put("platform", system)
            }
        asked { client.request("POST", "$marketing/api/p/$org/popups/$id/events", body) }
    }

    private suspend fun asked(call: suspend () -> Reply): Reply? =
        try {
            call().takeIf { it.ok }
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            null // offline: the next start asks again
        }

    private fun text(
        reply: Reply?,
        key: String,
    ): String = ((reply?.body as? JsonObject)?.get(key) as? JsonPrimitive)?.contentOrNull.orEmpty()
}

private val PICTURE = 240.dp

/** The pop-up over the app, until the customer closes it or presses its button. */
@Composable
internal fun PopupCard(
    popups: Popups,
    org: String,
    pictures: Pictures,
    onOpen: (String) -> Unit,
) {
    LaunchedEffect(popups, org) { popups.look(org) }
    val popup by popups.popup.collectAsState()
    val launcher = rememberCoroutineScope()
    val shown = popup ?: return
    val words = LocalWords.current
    val url = popups.picture(shown)
    var picture by remember(url) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(url) { picture = url?.let { pictures.load(it) } }
    val close: () -> Unit = { launcher.launch { popups.close(org) } }
    AlertDialog(
        onDismissRequest = close,
        modifier = Modifier.testTag("popup"),
        title = { Text(shown.title.orEmpty()) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                // It decorates: the title and the text say what the pop-up is about.
                picture?.let { Image(it, null, Modifier.fillMaxWidth().heightIn(max = PICTURE), contentScale = ContentScale.Fit) }
                Text(shown.body.orEmpty())
            }
        },
        confirmButton = {
            if (shown.target.isNotEmpty()) {
                TextButton(
                    onClick = {
                        launcher.launch { popups.press(org) }
                        onOpen(shown.target)
                    },
                    modifier = Modifier.testTag("popup:open"),
                ) { Text(shown.ctaLabel.orEmpty().ifEmpty { words(Word.Open) }) }
            }
        },
        dismissButton = { TextButton(onClick = close, modifier = Modifier.testTag("popup:close")) { Text(words(Word.Close)) } },
    )
}
