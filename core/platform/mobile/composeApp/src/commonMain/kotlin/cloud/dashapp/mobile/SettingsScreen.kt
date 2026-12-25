package cloud.dashapp.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.DashPalette
import cloud.dashapp.sdui.compose.LocalDashPalette
import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode
import cloud.dashapp.sdui.compose.colorOf

/** How the app looks, its version and the way out: the same page for every kind. */
@Composable
internal fun SettingsScreen(
    model: AppModel,
    onSignOut: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val mode by model.theme.collectAsState()
    val look by model.look.collectAsState()
    val p = LocalDashPalette.current
    val words = LocalWords.current
    Column(
        modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Heading(words(Word.LanguageTitle))
        LanguageChoice(model)
        Heading(words(Word.Appearance))
        Column(Modifier.selectableGroup()) {
            ThemeMode.entries.forEach { m -> ChoiceRow(words(Word.of(m)), m == mode, "theme:${m.name}") { model.setTheme(m) } }
        }
        Heading(words(Word.Theme))
        Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            model.looks.chunked(COLUMNS).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    row.forEach { l ->
                        val colours = (if (p.dark) DashPalette.Dark else DashPalette.Light).inLook(l, colorOf(model.brand.color))
                        LookCard(l, model.nameOf(l), colours, selected = l == look, modifier = Modifier.weight(1f)) { model.setLook(l) }
                    }
                    repeat(COLUMNS - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
        Heading(words(Word.About))
        Text(words(Word.Version, model.brand.version), color = p.textSecondary, modifier = Modifier.testTag("settings:version"))
        OutlinedButton(
            onClick = onSignOut,
            modifier = Modifier.padding(top = 16.dp).fillMaxWidth().heightIn(min = 48.dp).testTag("settings:signout"),
        ) { Text(words(Word.SignOut)) }
    }
}

@Composable
private fun Heading(text: String) {
    Text(
        text,
        Modifier.padding(top = 8.dp).semantics { heading() },
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
    )
}

/** One choice of several: the whole row is the button. */
@Composable
internal fun ChoiceRow(
    text: String,
    selected: Boolean,
    tag: String,
    onPick: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onPick)
            .testTag(tag),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = null)
        Text(text)
    }
}

/** One theme: its colour and its name. The chosen one has a tick, bold text and a thicker frame. */
@Composable
private fun LookCard(
    look: Look,
    name: String,
    colours: DashPalette,
    selected: Boolean,
    modifier: Modifier = Modifier,
    onPick: () -> Unit,
) {
    val p = LocalDashPalette.current
    val shape = MaterialTheme.shapes.medium
    Row(
        modifier
            .heightIn(min = 56.dp)
            .clip(shape)
            .background(p.card)
            .border(if (selected) 2.dp else 1.dp, if (selected) p.accent else p.borderStrong, shape)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onPick)
            .testTag("look:${look.id}")
            .padding(12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(28.dp).background(colours.accent, CircleShape), contentAlignment = Alignment.Center) {
            if (selected) Text("✓", color = colours.onAccent, fontWeight = FontWeight.Bold)
        }
        Text(
            name,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

private const val COLUMNS = 2
