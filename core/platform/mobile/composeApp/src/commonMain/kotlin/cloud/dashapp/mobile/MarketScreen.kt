package cloud.dashapp.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.LocalDashPalette
import cloud.dashapp.sdui.compose.Pictures
import cloud.dashapp.sdui.compose.Thumb
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The restaurants of every business: found by name, cuisine or city, those that are open first. Calls that open one run in [appScope]. */
@Composable
internal fun MarketScreen(
    model: AppModel,
    market: Market,
    appScope: CoroutineScope,
) {
    val shelf by market.shelf.collectAsState()
    val pictures = remember(model) { Pictures(model.api) }
    var query by rememberSaveable { mutableStateOf(shelf.query) }
    var city by rememberSaveable { mutableStateOf(shelf.city) }
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(query, city, tries) {
        // Not at every letter.
        if (query != shelf.query || city != shelf.city) delay(TYPING_MS)
        market.look(query, city)
    }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (model.hasRestaurant) {
                TextButton(onClick = { model.leaveMarket() }, modifier = Modifier.testTag("back")) { Text("←") }
            }
            Text(
                model.brand.name,
                Modifier.weight(1f).semantics { heading() },
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.SemiBold,
            )
        }
        Search("Restaurant or cuisine", query, "market:query") { query = it }
        Search("City", city, "market:city") { city = it }
        shelf.problem?.let { text ->
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(text, Modifier.weight(1f).testTag("market:problem"), color = LocalDashPalette.current.error)
                TextButton(onClick = { tries++ }, modifier = Modifier.testTag("market:again")) { Text(LocalWords.current(Word.TryAgain)) }
            }
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val found = shelf.found
            when {
                found == null ->
                    if (shelf.problem == null) item { CircularProgressIndicator(Modifier.testTag("market:loading")) }
                found.isEmpty() ->
                    item {
                        val quiet = LocalDashPalette.current.textSecondary
                        Text("No restaurant fits. Try another name or city.", Modifier.testTag("market:none"), quiet)
                    }
                else ->
                    items(found, key = { it.id }) { r ->
                        Entry(r, pictures, busy = shelf.opening == r.id) { appScope.launch { market.choose(r) } }
                    }
            }
            item {
                TextButton(onClick = { market.byCode() }, modifier = Modifier.testTag("market:code")) {
                    Text("I have the code of a business")
                }
            }
        }
    }
}

@Composable
private fun Search(
    label: String,
    text: String,
    tag: String,
    onType: (String) -> Unit,
) = OutlinedTextField(
    value = text,
    onValueChange = onType,
    label = { Text(label) },
    singleLine = true,
    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search, autoCorrectEnabled = false),
    modifier = Modifier.fillMaxWidth().testTag(tag),
)

/** One restaurant; the whole row opens it. */
@Composable
private fun Entry(
    r: Restaurant,
    pictures: Pictures,
    busy: Boolean,
    onOpen: () -> Unit,
) {
    val p = LocalDashPalette.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 72.dp)
            .clip(MaterialTheme.shapes.medium)
            .background(p.card)
            .clickable(enabled = !busy, role = Role.Button, onClick = onOpen)
            .testTag("restaurant:${r.id}")
            .padding(12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        r.picture?.let { Thumb(it, pictures) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(r.name, fontWeight = FontWeight.SemiBold)
            r.about.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = p.textSecondary) }
        }
        if (busy) {
            CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
        } else {
            val (state, tone) = if (r.open) "Open" to p.accentText else "Closed" to p.textMuted
            Text(state, style = MaterialTheme.typography.labelMedium, color = tone)
        }
    }
}

private const val TYPING_MS = 400L
