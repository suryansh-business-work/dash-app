package cloud.dashapp.sdui.compose

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.InEnglish
import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.Phrasebook
import cloud.dashapp.sdui.SignalBus
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val SHORTEST_SECONDS = 5
private const val MILLIS = 1_000L

/**
 * One server-driven screen: `GET <screensUrl>/<route>`, rendered with [registry]. The screen's `on` handlers run
 * when [bus] carries a matching event signal (the app feeds it from the server's long poll). A screen
 * with `refresh` loads itself again that often, and a failure then leaves what is shown.
 */
@Composable
fun ScreenHost(
    route: String,
    screensUrl: String,
    client: SduiClient,
    bus: SignalBus,
    env: ScreenEnvironment,
    modifier: Modifier = Modifier,
    registry: Map<String, NodeRenderer> = Components.defaults,
    onUnknown: (String) -> Unit = {},
    words: Phrasebook = InEnglish,
) {
    val launcher = rememberCoroutineScope()
    val controller = remember(screensUrl, client, bus, words) { ScreenController(client, screensUrl, bus, env, launcher, words) }
    // Kept from screen to screen, but never longer than the sign-in or the organization they belong to.
    val pictures = remember(screensUrl, client) { Pictures(client) }
    val state by controller.screen.collectAsState()
    val asking by controller.confirming.collectAsState()
    LaunchedEffect(controller, route) { controller.open(route) }
    LaunchedEffect(controller) { bus.all.collect { controller.onSignal(it) } }
    val every = (state as? ScreenState.Ready)?.screen?.refresh ?: 0
    LaunchedEffect(controller, route, every) {
        while (every > 0) {
            delay(every.coerceAtLeast(SHORTEST_SECONDS) * MILLIS)
            controller.reloadNow()
        }
    }

    Box(modifier.fillMaxSize().testTag("screen:$route")) {
        when (val s = state) {
            ScreenState.Loading -> CircularProgressIndicator(Modifier.align(Alignment.Center).testTag("loading"))
            is ScreenState.Failed ->
                Column(
                    Modifier.align(Alignment.Center).padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text(s.message, style = MaterialTheme.typography.bodyLarge)
                    OutlinedButton(onClick = { launcher.launch { controller.reloadNow() } }) { Text(words(Phrase.TryAgain)) }
                }
            is ScreenState.Ready -> {
                val scope =
                    remember(s.store, s.runner, registry, pictures) {
                        RenderScope(s.store, bus, client, s.runner, registry, onUnknown, pictures, words)
                    }
                Column(
                    Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
                ) { Render(s.screen.root, scope) }
            }
        }
    }

    asking?.let { q ->
        AlertDialog(
            onDismissRequest = { controller.answer(false) },
            title = { Text(q.title) },
            text = if (q.text.isNotEmpty()) ({ Text(q.text) }) else null,
            confirmButton = { TextButton(onClick = { controller.answer(true) }) { Text(q.confirmLabel) } },
            dismissButton = { TextButton(onClick = { controller.answer(false) }) { Text(words(Phrase.Cancel)) } },
        )
    }
}
