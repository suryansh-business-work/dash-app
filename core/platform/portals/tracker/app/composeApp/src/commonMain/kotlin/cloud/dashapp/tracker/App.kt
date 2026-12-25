package cloud.dashapp.tracker

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cloud.dashapp.sdui.compose.DashTheme
import cloud.dashapp.sdui.compose.LocalDashPalette
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The whole app: the shared theme, then sign-in, consent or the tabs. [loop] runs the recorder (tests step it themselves). */
@Composable
fun App(
    platform: Platform,
    model: AppModel = remember { AppModel(platform) },
    loop: Boolean = true,
) {
    val theme by model.theme.collectAsState()
    val look by model.look.collectAsState()
    val phase by model.phase.collectAsState()
    // Sign-in and consent outlive their own screens (the phase changes under them), so they run in the app's scope.
    val scope = rememberCoroutineScope()
    LaunchedEffect(model) { model.start() }
    if (loop) LaunchedEffect(model) { model.run() }
    DashTheme(theme, look) {
        Surface(Modifier.fillMaxSize()) {
            when (val p = phase) {
                Phase.Starting -> Loading()
                is Phase.SignedOut -> SignInScreen(model, p.message, scope)
                is Phase.Pairing -> PairingScreen(model, p)
                is Phase.Consent -> ConsentScreen(model, p, scope)
                Phase.Ready -> Shell(model)
            }
        }
    }
}

@Composable
private fun Loading() =
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
        CircularProgressIndicator()
    }

/** A scrolling page with a title. */
@Composable
fun Page(
    title: String,
    content: @Composable ColumnScope.() -> Unit,
) = Column(
    Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp),
    verticalArrangement = Arrangement.spacedBy(12.dp),
) {
    Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
    content()
}

/** A card with a heading. */
@Composable
fun Section(
    title: String,
    content: @Composable ColumnScope.() -> Unit,
) = Card(
    Modifier.fillMaxWidth(),
    colors = CardDefaults.cardColors(LocalDashPalette.current.card, LocalDashPalette.current.text),
    border = BorderStroke(1.dp, LocalDashPalette.current.border),
) {
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        content()
    }
}

/** A text field with its error under it, as every form of the app shows them. */
@Composable
fun Field(
    label: String,
    value: String,
    onChange: (String) -> Unit,
    tag: String,
    error: String? = null,
    singleLine: Boolean = true,
) = Column {
    OutlinedTextField(
        value,
        onChange,
        Modifier.fillMaxWidth().testTag(tag),
        label = { Text(label) },
        isError = error != null,
        singleLine = singleLine,
    )
    if (error != null) {
        Text(error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("$tag:error"))
    }
}

/** The form's own problem (not of one field). */
@Composable
fun FormProblem(errors: FieldErrors) {
    errors["form"]?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("form:error")) }
}

@Composable
private fun SignInScreen(
    model: AppModel,
    message: String?,
    scope: CoroutineScope,
) {
    var link by remember { mutableStateOf(model.savedLogin) }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(28.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("Time Tracker", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
        Text("Sign in with your organization's account in the browser, then allow this phone there.")
        if (message != null) Text(message, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("signin:message"))
        Field("Your organization's link (optional)", link, { link = it }, "signin:login", errors["login"])
        Button({ scope.launch { errors = model.signIn(link) } }, Modifier.fillMaxWidth().testTag("signin:submit")) { Text("Sign in") }
    }
}

@Composable
private fun PairingScreen(
    model: AppModel,
    p: Phase.Pairing,
) = Column(
    Modifier.fillMaxSize().safeDrawingPadding().padding(28.dp),
    verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
    horizontalAlignment = Alignment.CenterHorizontally,
) {
    Text("Allow this phone in the browser", style = MaterialTheme.typography.titleLarge)
    Text("Check that the browser shows the same code:")
    Text(p.userCode, fontSize = 34.sp, fontWeight = FontWeight.Bold, modifier = Modifier.testTag("pair:code"))
    if (p.portalUrl.isNotEmpty()) Text("If the browser did not open, go to ${p.portalUrl} and type the code.")
    CircularProgressIndicator()
    TextButton(model::cancelPairing, Modifier.testTag("pair:cancel")) { Text("Cancel") }
}

@Composable
private fun ConsentScreen(
    model: AppModel,
    p: Phase.Consent,
    scope: CoroutineScope,
) {
    var name by remember { mutableStateOf("") }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    val settings = model.beat.collectAsState().value?.settings
    Page(p.doc.title.ifEmpty { "Before you track time" }) {
        p.problem?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("consent:problem")) }
        // Paragraphs of the organization's text, then every fact as it is, in order, with no way to skip one.
        p.doc.text.split("\n\n").filter { it.isNotBlank() }.forEach { Text(it) }
        Section("What your organization records") { p.doc.facts.forEach { Text("• ${it.text}") } }
        Section("What this phone records") { RecordLines(model.platform.capabilities, settings) }
        Field(
            if (p.doc.nameRequired) "Your full name" else "Your full name (optional)",
            name,
            { name = it },
            "consent:name",
            errors["name"],
        )
        FormProblem(errors)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ scope.launch { errors = model.accept(name) } }, Modifier.testTag("consent:accept")) { Text("I accept") }
            TextButton({ scope.launch { model.decline() } }, Modifier.testTag("consent:decline")) { Text("Decline") }
            TextButton({ scope.launch { model.signOut() } }, Modifier.testTag("consent:signout")) { Text("Sign out") }
        }
    }
}

/** "What this phone records", line by line, with what it does not record. */
@Composable
fun RecordLines(
    caps: Capabilities,
    settings: Settings?,
) {
    PhoneRecords.lines(caps, settings).forEach { line ->
        Column(Modifier.testTag("records:${line.id}")) {
            Text((if (line.recorded) "✓ " else "✕ ") + line.title, fontWeight = FontWeight.SemiBold)
            Text(line.detail, style = MaterialTheme.typography.bodySmall)
        }
    }
    Text(PhoneRecords.NOTHING_WHEN_STOPPED, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun Shell(model: AppModel) {
    val tab by model.tab.collectAsState()
    val beat by model.beat.collectAsState()
    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Column(Modifier.weight(1f)) {
            when (tab) {
                Tab.Today -> TodayTab(model)
                Tab.Records -> RecordsTab(model)
                Tab.Report -> ReportTab(model)
                Tab.Messages -> MessagesTab(model)
                Tab.Settings -> SettingsTab(model)
            }
        }
        val p = LocalDashPalette.current
        NavigationBar(containerColor = p.card) {
            Tab.entries.forEach { t ->
                val unread = if (t == Tab.Messages) beat?.unreadMessages ?: 0 else 0
                NavigationBarItem(
                    selected = t == tab,
                    onClick = { model.select(t) },
                    icon = { if (unread > 0) Text("$unread") else TabIcon(t) },
                    label = { Text(t.label) },
                    colors =
                        NavigationBarItemDefaults.colors(
                            selectedIconColor = p.accentText,
                            selectedTextColor = p.accentText,
                            indicatorColor = p.accentSoft,
                            unselectedIconColor = p.textSecondary,
                            unselectedTextColor = p.textSecondary,
                        ),
                    modifier = Modifier.testTag("tab:${t.name}"),
                )
            }
        }
    }
}
