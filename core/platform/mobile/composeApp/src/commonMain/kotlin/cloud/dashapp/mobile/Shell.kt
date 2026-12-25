package cloud.dashapp.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.SignalBus
import cloud.dashapp.sdui.Tone
import cloud.dashapp.sdui.compose.LocalDashPalette
import cloud.dashapp.sdui.compose.Pictures
import cloud.dashapp.sdui.compose.ScreenEnvironment
import cloud.dashapp.sdui.compose.ScreenHost
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The signed-in app, the same for every kind: the server's screens (or the settings) between a top bar and the kind's tabs. */
@Composable
internal fun Shell(
    model: AppModel,
    ready: Phase.Ready,
    platform: Platform,
) {
    val routes by model.routes.collectAsState()
    val route = routes.last()
    val words = LocalWords.current
    val snackbar = remember { SnackbarHostState() }
    val launcher = rememberCoroutineScope()
    // The portals push no signals here: screens listen only to the events their own actions emit.
    val bus = remember(ready.org) { SignalBus() }
    var reloads by remember { mutableIntStateOf(0) }
    val inbox = remember(model, ready) { if (model.kind.staff) null else Inbox(model.client) }
    val popups = remember(model, ready) { if (model.kind.staff) null else Popups(model.api, platform.system) }
    val signOut: () -> Unit = { launcher.launch { model.signOut() } }

    if (!model.kind.staff) {
        val decision by model.speech.decision.collectAsState()
        LaunchedEffect(model, ready.org, decision) { model.speech.settle(model.api, ready.org) }
    }
    model.riding?.let { riding ->
        LaunchedEffect(riding, ready.org) {
            while (true) {
                riding.round(ready.org)
                delay(Riding.EVERY_MS)
            }
        }
    }
    inbox?.let { InboxRounds(it, ready.org, route, bus) }
    val env = remember(model, snackbar, launcher) { environment(model, snackbar, launcher) }

    popups?.let { p ->
        val pictures = remember(p) { Pictures(model.api) }
        PopupCard(p, ready.org, pictures) { Links.follow(it, model.brand, model::navigate, platform::openUrl) }
    }

    Scaffold(
        modifier = Modifier.safeDrawingPadding(),
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = { ShellBar(model, ready, routes, inbox, onRefresh = { reloads++ }, onSignOut = signOut) },
        bottomBar = {
            NavigationBar(containerColor = LocalDashPalette.current.card) {
                model.kind.tabs.forEach { tab -> TabEntry(tab, selected = routes.first() == tab.route) { model.navigate(tab.route) } }
            }
        },
    ) { padding ->
        Column(Modifier.padding(padding)) {
            NewVersion(model) { platform.openUrl(it) }
            OfflineBar(model)
            if (route == AppModel.SETTINGS) {
                SettingsScreen(model, onSignOut = signOut, modifier = Modifier.weight(1f))
            } else {
                // A refresh builds the screen again, which loads it again.
                key(reloads) {
                    ScreenHost(
                        route = route,
                        screensUrl = model.screensUrl.orEmpty(),
                        client = model.client,
                        bus = bus,
                        env = env,
                        modifier = Modifier.weight(1f),
                        words = words.phrases,
                    )
                }
            }
        }
    }
}

/** What a screen can ask of the app around it. */
private fun environment(
    model: AppModel,
    snackbar: SnackbarHostState,
    launcher: CoroutineScope,
): ScreenEnvironment =
    object : ScreenEnvironment {
        override fun navigate(route: String) = model.navigate(route)

        override fun back() {
            model.back()
        }

        override fun openUrl(url: String) {
            launcher.launch { model.openLink(url)?.let { snackbar.showSnackbar(it) } }
        }

        override fun share(
            text: String,
            url: String,
        ) = model.share(text, url)

        override fun switchOrg(org: String) = model.selectOrg(org)

        override fun toast(
            text: String,
            tone: String,
        ) {
            val trouble = if (tone == Tone.ERROR) model.trouble() else null
            launcher.launch { if (trouble == null) snackbar.showSnackbar(text) else report(model, snackbar, text, trouble) }
        }
    }

/** Says that a step failed, with a way to tell DashApp of it. */
private suspend fun report(
    model: AppModel,
    snackbar: SnackbarHostState,
    text: String,
    trouble: Trouble,
) {
    val pressed = snackbar.showSnackbar(text, actionLabel = model.speech.words(Word.Report), duration = SnackbarDuration.Long)
    if (pressed == SnackbarResult.ActionPerformed) snackbar.showSnackbar(model.report(trouble))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ShellBar(
    model: AppModel,
    ready: Phase.Ready,
    routes: List<String>,
    inbox: Inbox?,
    onRefresh: () -> Unit,
    onSignOut: () -> Unit,
) {
    val words = LocalWords.current
    val settings = routes.last() == AppModel.SETTINGS
    val tab = model.kind.tabs.firstOrNull { it.route == routes.first() }
    val title = if (settings) words(Word.Settings) else tab?.let { words(it.label) } ?: model.brand.name
    TopAppBar(
        colors = TopAppBarDefaults.topAppBarColors(containerColor = LocalDashPalette.current.card),
        navigationIcon = {
            if (routes.size > 1) {
                TextButton(onClick = { model.back() }, modifier = Modifier.testTag("back")) { Text("←") }
            }
        },
        title = { Text(title, fontWeight = FontWeight.SemiBold, maxLines = 1) },
        actions = {
            if (!settings) {
                if (ready.session != null) OrgSwitcher(ready, ready.session, model.brand.org.isNotEmpty()) { model.selectOrg(it) }
                inbox?.let { Bell(it) { model.navigate(Inbox.ROUTE) } }
                TextButton(onClick = onRefresh, modifier = Modifier.testTag("refresh")) { Text("↻") }
                AccountMenu(
                    ready.session?.user,
                    onHelp = if (model.kind.staff) null else ({ model.navigate(AppModel.HELP) }),
                    onOther = model.market?.let { { model.openMarket() } },
                    onSettings = { model.openSettings() },
                    onSignOut = onSignOut,
                )
            }
        },
    )
}

/** A word about a newer version, until the person takes it or closes it. */
@Composable
private fun NewVersion(
    model: AppModel,
    onOpen: (String) -> Unit,
) {
    val update by model.update.collectAsState()
    if (update.update != "offer") return
    val words = LocalWords.current
    Row(
        Modifier.fillMaxWidth().background(LocalDashPalette.current.accentSoft).padding(start = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(update.note.ifEmpty { words(Word.NewerVersion) }, Modifier.weight(1f).testTag("update"), maxLines = 2)
        if (update.storeUrl.isNotEmpty()) {
            TextButton(onClick = { onOpen(update.storeUrl) }, modifier = Modifier.testTag("update:open")) { Text(words(Word.Update)) }
        }
        TextButton(onClick = { model.later() }, modifier = Modifier.testTag("update:later")) { Text(words(Word.Later)) }
    }
}

@Composable
private fun RowScope.TabEntry(
    tab: Tab,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val p = LocalDashPalette.current
    NavigationBarItem(
        selected = selected,
        onClick = onClick,
        modifier = Modifier.testTag("tab:${tab.route}"),
        icon = { Text(tab.glyph) },
        label = { Text(LocalWords.current(tab.label), maxLines = 1) },
        colors =
            NavigationBarItemDefaults.colors(
                selectedIconColor = p.accentText,
                selectedTextColor = p.accentText,
                indicatorColor = p.accentSoft,
            ),
    )
}

/** Where somebody of the staff works, in the header; tap to switch when it is more than one place. */
@Composable
private fun OrgSwitcher(
    ready: Phase.Ready,
    session: Session,
    fixed: Boolean,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val many = session.orgs.size > 1 && !fixed
    Box {
        TextButton(onClick = { open = true }, enabled = many, modifier = Modifier.testTag("org")) {
            Text(ready.orgName + if (many) " ▾" else "", maxLines = 1)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            session.orgs.forEach { o ->
                DropdownMenuItem(
                    text = { Text(if (o.slug == ready.org) "✓ ${o.name}" else o.name) },
                    onClick = {
                        open = false
                        onPick(o.slug)
                    },
                    modifier = Modifier.testTag("org:${o.slug}"),
                )
            }
        }
    }
}

@Composable
private fun AccountMenu(
    user: SessionUser?,
    onHelp: (() -> Unit)?,
    onOther: (() -> Unit)?,
    onSettings: () -> Unit,
    onSignOut: () -> Unit,
) {
    val words = LocalWords.current
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }, modifier = Modifier.testTag("account")) {
            Text(user?.name?.firstOrNull()?.uppercase() ?: "☺")
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            if (user != null) {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                    Text(user.name, fontWeight = FontWeight.SemiBold)
                    Text(user.email, style = MaterialTheme.typography.bodySmall, color = LocalDashPalette.current.textMuted)
                }
                HorizontalDivider()
            }
            onHelp?.let {
                DropdownMenuItem(
                    text = { Text(words(Word.Help)) },
                    onClick = {
                        open = false
                        it()
                    },
                    modifier = Modifier.testTag("help"),
                )
            }
            onOther?.let { other ->
                DropdownMenuItem(
                    text = { Text(LocalWords.current(Word.OtherRestaurants)) },
                    onClick = {
                        open = false
                        other()
                    },
                    modifier = Modifier.testTag("restaurants"),
                )
            }
            DropdownMenuItem(
                text = { Text(words(Word.Settings)) },
                onClick = {
                    open = false
                    onSettings()
                },
                modifier = Modifier.testTag("settings"),
            )
            DropdownMenuItem(
                text = { Text(words(Word.SignOut)) },
                onClick = {
                    open = false
                    onSignOut()
                },
                modifier = Modifier.testTag("signout"),
            )
        }
    }
}
