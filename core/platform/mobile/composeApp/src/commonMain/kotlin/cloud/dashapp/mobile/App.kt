package cloud.dashapp.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.DashTheme
import cloud.dashapp.sdui.compose.LocalDashPalette
import cloud.dashapp.sdui.compose.colorOf
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

/** The whole app, for every kind. Platform entry points create the [Platform] and call this. */
@Composable
fun App(
    platform: Platform,
    model: AppModel = remember(platform) { AppModel(platform) },
) {
    val theme by model.theme.collectAsState()
    val look by model.look.collectAsState()
    val phase by model.phase.collectAsState()
    val update by model.update.collectAsState()
    // Sign-in outlives the sign-in screen: success replaces that screen, and its scope with it, mid-way.
    val appScope = rememberCoroutineScope()
    LaunchedEffect(model) { model.start() }
    LaunchedEffect(model) { model.hello() }
    LaunchedEffect(model) { model.tellCrashes() }
    DashTheme(theme, look, colorOf(model.brand.color)) {
        Box(Modifier.fillMaxSize().background(LocalDashPalette.current.page)) {
            if (update.update == "must") {
                Message(listOf("This version is too old. Update the app to go on.", update.note).filter { it.isNotEmpty() }.joinToString("\n\n"), "Update") {
                    platform.openUrl(update.storeUrl)
                }
                return@Box
            }
            when (val p = phase) {
                Phase.Starting -> CircularProgressIndicator(Modifier.align(Alignment.Center).testTag("starting"))
                is Phase.SignedOut ->
                    if (model.kind.staff) {
                        StaffSignInScreen(
                            brand = model.brand,
                            message = p.message,
                            onPassword = { email, password -> appScope.async { model.signInWithPassword(email, password) }.await() },
                        )
                    } else {
                        val onOther: (() -> Unit)? = model.market?.let { { model.openMarket() } }
                        CustomerSignInScreen(model.brand, model.customer, appScope, onOther)
                    }
                Phase.Market -> model.market?.let { MarketScreen(model, it, appScope) }
                is Phase.Failed -> Message(p.message, "Try again") { model.loadSession() }
                is Phase.NoOrganization ->
                    Message(
                        "${p.session.user.email} cannot open ${model.brand.name} yet. Ask your manager to give you access.",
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
