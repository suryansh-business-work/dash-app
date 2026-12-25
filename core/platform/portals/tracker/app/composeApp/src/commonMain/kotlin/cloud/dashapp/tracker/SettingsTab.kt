package cloud.dashapp.tracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.launch

/** Settings: what this phone records, the rules, permissions, time zone, look, updates, consent and sign-out. */
@Composable
fun SettingsTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val beat by model.beat.collectAsState()
    val update by model.update.collectAsState()
    Page("Settings") {
        beat?.let { b -> Text("${b.person.name} · ${b.org.name}", modifier = Modifier.testTag("settings:who")) }
        Section("What this phone records") { RecordLines(model.platform.capabilities, beat?.settings) }
        beat?.settings?.let { s ->
            Section("Your organization's rules") {
                Rules.lines(s).forEach { Text("• $it") }
            }
        }
        Permissions(model.platform)
        TimeZone(model, beat?.person?.timeZone.orEmpty())
        Look(model)
        Section("Updates") {
            update?.let { u ->
                Text(
                    if (u.available) "Version ${u.version} is available." else "This is the newest version.",
                    modifier = Modifier.testTag("settings:update"),
                )
                if (u.available) {
                    TextButton({ model.platform.openUrl(u.file?.url?.ifEmpty { null } ?: u.downloadsUrl) }) { Text("Get it") }
                }
            }
            Button({ scope.launch { model.checkUpdate() } }, Modifier.testTag("settings:check")) { Text("Check for updates") }
        }
        Section("Consent") {
            Text("You can withdraw your consent at any time: recording stops at once.")
            OutlinedButton({ scope.launch { model.withdraw() } }, Modifier.testTag("settings:withdraw")) { Text("Withdraw consent") }
        }
        Button({ scope.launch { model.signOut() } }, Modifier.testTag("signout")) { Text("Sign out") }
    }
}

/** What the app may use on this phone, each with a button to allow it. */
@Composable
private fun Permissions(platform: Platform) {
    val scope = rememberCoroutineScope()
    var all by remember { mutableStateOf(platform.permissions()) }
    if (all.isEmpty()) return
    Section("Permissions of this phone") {
        all.forEach { p ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text((if (p.granted) "✓ " else "") + p.title, modifier = Modifier.testTag("permission:${p.id}"))
                    Text(p.why, style = MaterialTheme.typography.bodySmall)
                }
                if (!p.granted) {
                    TextButton({
                        scope.launch {
                            platform.grant(p.id)
                            all = platform.permissions()
                        }
                    }, Modifier.testTag("permission:${p.id}:grant")) { Text("Allow") }
                }
            }
        }
        TextButton(platform::openAppSettings, Modifier.testTag("permission:settings")) { Text("Open the phone's settings") }
    }
}

@Composable
private fun TimeZone(
    model: AppModel,
    zone: String,
) {
    val scope = rememberCoroutineScope()
    val zones = remember { model.platform.timeZones() }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    val set = { name: String ->
        scope.launch { errors = model.setTimeZone(name) }
        Unit
    }
    Section("Time zone") {
        Text(zone.ifEmpty { "Follows this phone" }, modifier = Modifier.testTag("settings:zone:now"))
        errors["timeZone"]?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("settings:zone:error")) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SearchPicker("Choose another", zones, "settings:zone", set)
            TextButton({ set("") }, Modifier.testTag("settings:zone:phone")) { Text("Follow this phone") }
        }
    }
}

@Composable
private fun Look(model: AppModel) {
    val theme by model.theme.collectAsState()
    val look by model.look.collectAsState()
    val sound by model.sound.collectAsState()
    val bar by model.progressBar.collectAsState()
    Section("Look and sound") {
        Choices(ThemeMode.entries.map { Option(it.name, it.name) }, theme.name, "theme") { model.setTheme(ThemeMode.valueOf(it)) }
        Text("Colours", style = MaterialTheme.typography.labelMedium)
        // The business's own colour belongs to apps made for one business.
        Choices(Look.entries.filter { it != Look.Brand }.map { Option(it.id, it.label) }, look.id, "look") { id ->
            Look.entries.firstOrNull { it.id == id }?.let(model::setLook)
        }
        Text("The day's progress", style = MaterialTheme.typography.labelMedium)
        Choices(listOf(Option("ring", "Ring"), Option("bar", "Bar")), if (bar) "bar" else "ring", "progress") { model.setProgressBar(it == "bar") }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text("Capture sound on this phone", Modifier.weight(1f))
            Switch(sound, model::setSound, Modifier.testTag("settings:sound"))
        }
    }
}
