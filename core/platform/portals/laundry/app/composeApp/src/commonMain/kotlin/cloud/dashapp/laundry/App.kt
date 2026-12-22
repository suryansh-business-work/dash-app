package cloud.dashapp.laundry

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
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
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.SignalBus
import cloud.dashapp.sdui.compose.DashTheme
import cloud.dashapp.sdui.compose.LocalDashPalette
import cloud.dashapp.sdui.compose.ScreenEnvironment
import cloud.dashapp.sdui.compose.ScreenHost
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

/** The whole app, for all three flavours. Platform entry points create the [Platform] and call this. */
@Composable
fun App(
    platform: Platform,
    model: AppModel = remember(platform) { AppModel(platform.flavour, platform.store, platform.engine, platform.laundry) },
) {
    val theme by model.theme.collectAsState()
    val phase by model.phase.collectAsState()
    // Sign-in outlives the sign-in screen: success replaces that screen, and its scope with it, mid-way.
    val appScope = rememberCoroutineScope()
    LaunchedEffect(model) { model.start() }
    DashTheme(theme) {
        Box(Modifier.fillMaxSize().background(LocalDashPalette.current.page)) {
            when (val p = phase) {
                Phase.Starting -> CircularProgressIndicator(Modifier.align(Alignment.Center).testTag("starting"))
                is Phase.SignedOut ->
                    if (model.flavour.staff) {
                        StaffSignInScreen(
                            flavour = model.flavour,
                            message = p.message,
                            onPassword = { email, password -> appScope.async { model.signInWithPassword(email, password) }.await() },
                        )
                    } else {
                        CustomerSignInScreen(model.customer, appScope)
                    }
                is Phase.Failed -> Message(p.message, "Try again") { model.loadSession() }
                is Phase.NoOrganization ->
                    Message(
                        "${p.session.user.email} is not in a laundry on DashApp yet. Ask your manager to add you to " +
                            "Workers and riders.",
                        "Sign out",
                    ) { model.signOut() }
                is Phase.Ready -> Shell(model, p, platform)
            }
        }
    }
}

@Composable
private fun Message(
    text: String,
    action: String,
    onAction: suspend () -> Unit,
) {
    val launcher = rememberCoroutineScope()
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().padding(32.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(text, textAlign = TextAlign.Center, modifier = Modifier.testTag("message"))
        OutlinedButton(onClick = { launcher.launch { onAction() } }, modifier = Modifier.testTag("message:action")) { Text(action) }
    }
}

/** The signed-in app: the server's screens between a top bar and the flavour's tabs. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Shell(
    model: AppModel,
    ready: Phase.Ready,
    platform: Platform,
) {
    val routes by model.routes.collectAsState()
    val route = routes.last()
    val snackbar = remember { SnackbarHostState() }
    val launcher = rememberCoroutineScope()
    // The laundry portal pushes no signals: screens listen only to the events their own actions emit.
    val bus = remember(ready.org) { SignalBus() }
    var reloads by remember { mutableIntStateOf(0) }
    val tabs = model.flavour.tabs
    val current = tabs.firstOrNull { it.route == routes.first() }

    val env =
        remember(model, platform) {
            object : ScreenEnvironment {
                override fun navigate(route: String) = model.navigate(route)

                override fun back() {
                    model.back()
                }

                override fun openUrl(url: String) = platform.openUrl(url)

                override fun switchOrg(org: String) = model.selectOrg(org)

                override fun toast(
                    text: String,
                    tone: String,
                ) {
                    launcher.launch { snackbar.showSnackbar(text) }
                }
            }
        }

    Scaffold(
        modifier = Modifier.safeDrawingPadding(),
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            TopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(containerColor = LocalDashPalette.current.card),
                navigationIcon = {
                    if (routes.size > 1) {
                        TextButton(onClick = { model.back() }, modifier = Modifier.testTag("back")) { Text("←") }
                    }
                },
                title = { Text(current?.label ?: model.flavour.title, fontWeight = FontWeight.SemiBold, maxLines = 1) },
                actions = {
                    if (ready.session != null) OrgSwitcher(ready, ready.session) { model.selectOrg(it) }
                    TextButton(onClick = { reloads++ }, modifier = Modifier.testTag("refresh")) { Text("↻") }
                    AccountMenu(model, ready, launcher)
                },
            )
        },
        bottomBar = {
            NavigationBar(containerColor = LocalDashPalette.current.card) {
                tabs.forEach { tab -> TabEntry(tab, selected = routes.first() == tab.route) { model.navigate(tab.route) } }
            }
        },
    ) { padding ->
        // A refresh builds the screen again, which loads it again.
        key(reloads) {
            ScreenHost(
                route = route,
                screensUrl = Endpoints.screens(model.flavour, ready.org),
                client = model.api,
                bus = bus,
                env = env,
                modifier = Modifier.padding(padding),
            )
        }
    }
}

@Composable
private fun RowScope.TabEntry(
    tab: Tab,
    selected: Boolean,
    onClick: () -> Unit,
) {
    NavigationBarItem(
        selected = selected,
        onClick = onClick,
        modifier = Modifier.testTag("tab:${tab.route}"),
        icon = { Text(tab.glyph) },
        label = { Text(tab.label, maxLines = 1) },
    )
}

/** A worker's or rider's laundry in the header; tap to switch when they work for more than one. */
@Composable
private fun OrgSwitcher(
    ready: Phase.Ready,
    session: Session,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val many = session.orgs.size > 1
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
    model: AppModel,
    ready: Phase.Ready,
    launcher: kotlinx.coroutines.CoroutineScope,
) {
    var open by remember { mutableStateOf(false) }
    val theme by model.theme.collectAsState()
    val user = ready.session?.user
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
            ThemeMode.entries.forEach { m ->
                DropdownMenuItem(
                    text = { Text((if (m == theme) "✓ " else "") + m.name) },
                    onClick = {
                        model.setTheme(m)
                        open = false
                    },
                    modifier = Modifier.testTag("theme:${m.name}"),
                )
            }
            HorizontalDivider()
            DropdownMenuItem(
                text = { Text("Sign out") },
                onClick = {
                    open = false
                    launcher.launch { model.signOut() }
                },
                modifier = Modifier.testTag("signout"),
            )
        }
    }
}
