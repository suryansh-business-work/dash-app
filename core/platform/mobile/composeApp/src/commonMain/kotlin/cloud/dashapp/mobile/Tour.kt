package cloud.dashapp.mobile

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.LocalDashPalette
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** One page of the tour. */
data class TourStep(
    val title: Word,
    val text: Word,
    /** What is shown under the text. */
    val shows: Shows = Shows.Nothing,
) {
    enum class Shows { Nothing, Languages, Tabs }
}

/** A few pages about the app before the first sign-in on a phone, shown once. [known]: somebody is signed in already. */
class Tour(
    private val store: SecureStore,
    known: Boolean,
) {
    private val open = MutableStateFlow(!known && store[SecureStore.TOUR] == null)
    val showing: StateFlow<Boolean> = open.asStateFlow()

    init {
        // An app that was only updated: its person knows the way.
        if (known) over()
    }

    /** Read to the end or skipped: it never comes back. */
    fun over() {
        if (store[SecureStore.TOUR] == null) store[SecureStore.TOUR] = "seen"
        open.value = false
    }

    companion object {
        fun steps(kind: Kind): List<TourStep> =
            listOfNotNull(
                TourStep(Word.TourWelcome, kind.lead, TourStep.Shows.Languages),
                TourStep(Word.TourTabs, Word.TourTabsText, TourStep.Shows.Tabs),
                TourStep(Word.TourOffline, Word.TourOfflineText).takeIf { kind == Kind.Rider },
                if (kind.staff) TourStep(Word.TourMenu, Word.TourMenuText) else TourStep(Word.TourNews, Word.TourNewsText),
            )
    }
}

/** The tour, a page at a time, over the whole screen. */
@Composable
internal fun TourScreen(model: AppModel) {
    val words = LocalWords.current
    val p = LocalDashPalette.current
    val steps = Tour.steps(model.kind)
    var at by rememberSaveable { mutableIntStateOf(0) }
    val step = steps[at]
    val last = at == steps.lastIndex
    Column(Modifier.fillMaxSize().safeDrawingPadding().padding(horizontal = 28.dp, vertical = 24.dp).testTag("tour")) {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Text(words(Word.TourStep, at + 1, steps.size), color = p.textMuted, modifier = Modifier.testTag("tour:step"))
            TextButton(onClick = { model.tour.over() }, modifier = Modifier.testTag("tour:skip")) { Text(words(Word.Skip)) }
        }
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                words(step.title, model.brand.name),
                Modifier.semantics { heading() },
                style = MaterialTheme.typography.headlineMedium,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
            )
            Text(words(step.text), color = p.textSecondary, textAlign = TextAlign.Center)
            when (step.shows) {
                TourStep.Shows.Languages -> LanguageChoice(model)
                TourStep.Shows.Tabs -> TabsShown(model.kind)
                TourStep.Shows.Nothing -> Unit
            }
        }
        Button(
            onClick = { if (last) model.tour.over() else at++ },
            colors = ButtonDefaults.buttonColors(containerColor = p.button, contentColor = p.onButton),
            modifier =
                Modifier
                    .align(Alignment.CenterHorizontally)
                    .widthIn(max = 420.dp)
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .testTag("tour:next"),
        ) { Text(words(if (last) Word.Start else Word.Next)) }
    }
}

/** The tabs as they stand at the bottom of the app. */
@Composable
private fun TabsShown(kind: Kind) {
    val words = LocalWords.current
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        kind.tabs.forEach { tab ->
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(tab.glyph, color = LocalDashPalette.current.accentText)
                Text(words(tab.label), fontWeight = FontWeight.Medium)
            }
        }
    }
}

/** The languages to choose from, each by its own name, and whatever the phone has. */
@Composable
internal fun LanguageChoice(model: AppModel) {
    val words = LocalWords.current
    val decision by model.speech.decision.collectAsState()
    val chosen = Language.named(decision)
    Column(Modifier.selectableGroup()) {
        ChoiceRow(words(Word.AsPhone), chosen == null, "language:phone") { model.speech.choose(null) }
        Language.entries.forEach { l -> ChoiceRow(l.label, l == chosen, "language:${l.tag}") { model.speech.choose(l) } }
    }
}
