package cloud.dashapp.laundry

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.LocalDashPalette
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

private val FIELD = Modifier.fillMaxWidth().widthIn(max = 420.dp)

/** The page every sign-in step sits on: the app's name, a line about it, then the step. */
@Composable
private fun SignInPage(
    title: String,
    lead: String,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(horizontal = 28.dp, vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(title, style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
        Text(lead, color = LocalDashPalette.current.textSecondary, textAlign = TextAlign.Center)
        content()
    }
}

@Composable
private fun Problem(
    text: String?,
    tag: String,
) {
    text?.let { Text(it, color = LocalDashPalette.current.error, textAlign = TextAlign.Center, modifier = Modifier.testTag(tag)) }
}

@Composable
private fun PrimaryButton(
    label: String,
    busy: Boolean,
    tag: String,
    onClick: () -> Unit,
) {
    val p = LocalDashPalette.current
    Button(
        onClick = onClick,
        enabled = !busy,
        colors = ButtonDefaults.buttonColors(containerColor = p.button, contentColor = p.onButton),
        modifier = FIELD.height(48.dp).testTag(tag),
    ) {
        if (busy) CircularProgressIndicator(Modifier.size(20.dp), color = p.onButton, strokeWidth = 2.dp) else Text(label)
    }
}

/** Workers and riders: the DashApp account their manager made (email and password), as in the DashApp Client app. */
@Composable
fun StaffSignInScreen(
    flavour: Flavour,
    message: String?,
    onPassword: suspend (email: String, password: String) -> String?,
) {
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    var email by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var shown by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val submit: () -> Unit = {
        if (!busy) {
            busy = true
            problem = null
            focus.clearFocus()
            scope.launch {
                problem = onPassword(email, password)
                busy = false
            }
        }
    }
    val lead =
        if (flavour == Flavour.Rider) "Your pickups, deliveries and earnings." else "Scan garments, see your queue and your earnings."
    SignInPage(flavour.title, "$lead Sign in with your DashApp account.") {
        Problem(message, "signin:message")
        OutlinedTextField(
            value = email,
            onValueChange = { email = it },
            label = { Text("Email") },
            singleLine = true,
            enabled = !busy,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Next, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onNext = { focus.moveFocus(FocusDirection.Down) }),
            modifier = FIELD.testTag("signin:email"),
        )
        OutlinedTextField(
            value = password,
            onValueChange = { password = it },
            label = { Text("Password") },
            singleLine = true,
            enabled = !busy,
            visualTransformation = if (shown) VisualTransformation.None else PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onDone = { submit() }),
            trailingIcon = {
                TextButton(onClick = { shown = !shown }, modifier = Modifier.testTag("signin:show")) { Text(if (shown) "Hide" else "Show") }
            },
            modifier = FIELD.testTag("signin:password"),
        )
        Problem(problem, "signin:error")
        PrimaryButton("Sign in", busy, "signin:submit", submit)
    }
}

/**
 * Customers: no DashApp account. Their phone (or email) gets a 6-digit code; a new phone is asked a name. Each step
 * is [CustomerSignIn]'s; this only draws it. Calls run in [appScope], which outlives this screen.
 */
@Composable
fun CustomerSignInScreen(
    signIn: CustomerSignIn,
    appScope: CoroutineScope,
) {
    val step by signIn.step.collectAsState()
    var busy by remember { mutableStateOf(false) }
    val go: (suspend () -> Unit) -> Unit = { block ->
        if (!busy) {
            busy = true
            appScope.launch {
                try {
                    block()
                } finally {
                    busy = false
                }
            }
        }
    }
    SignInPage(Flavour.Customer.title, "Book pickups, follow your clothes and see your package.") {
        when (val s = step) {
            is CustomerStep.Contact -> ContactStep(s, signIn.asksForLaundry, busy) { org, contact -> go { signIn.requestCode(org, contact) } }
            is CustomerStep.Code ->
                CodeStep(
                    s,
                    busy,
                    onVerify = { code -> go { signIn.verify(code) } },
                    onResend = { go { signIn.resend() } },
                    onBack = { signIn.back() },
                )
            is CustomerStep.Name ->
                NameStep(s, busy, onName = { name -> go { signIn.verifyName(name) } }, onBack = { signIn.back() })
            is CustomerStep.SignedIn -> CircularProgressIndicator(Modifier.testTag("customer:opening"))
        }
    }
}

@Composable
private fun ContactStep(
    s: CustomerStep.Contact,
    asksForLaundry: Boolean,
    busy: Boolean,
    onSend: (org: String, contact: String) -> Unit,
) {
    var org by rememberSaveable(s.org) { mutableStateOf(s.org) }
    var contact by rememberSaveable(s.contact) { mutableStateOf(s.contact) }
    if (asksForLaundry) {
        OutlinedTextField(
            value = org,
            onValueChange = { org = it },
            label = { Text("Your laundry's code") },
            supportingText = { Text("On your receipt and in every message from your laundry.") },
            singleLine = true,
            enabled = !busy,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next, autoCorrectEnabled = false),
            modifier = FIELD.testTag("customer:org"),
        )
    }
    OutlinedTextField(
        value = contact,
        onValueChange = { contact = it },
        label = { Text("Phone number or email") },
        singleLine = true,
        enabled = !busy,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Done, autoCorrectEnabled = false),
        keyboardActions = KeyboardActions(onDone = { onSend(org, contact) }),
        modifier = FIELD.testTag("customer:contact"),
    )
    Problem(s.problem, "customer:problem")
    PrimaryButton("Send me a code", busy, "customer:send") { onSend(org, contact) }
}

@Composable
private fun CodeStep(
    s: CustomerStep.Code,
    busy: Boolean,
    onVerify: (String) -> Unit,
    onResend: () -> Unit,
    onBack: () -> Unit,
) {
    var code by remember(s.contact) { mutableStateOf("") }
    val by = if (s.channel == "email") "by email" else "on WhatsApp"
    Text("We sent a 6-digit code $by to ${s.contact}.", textAlign = TextAlign.Center, modifier = Modifier.testTag("customer:sent"))
    OutlinedTextField(
        value = code,
        onValueChange = { v -> code = v.filter { it.isDigit() }.take(CODE_LENGTH) },
        label = { Text("Code") },
        singleLine = true,
        enabled = !busy,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { onVerify(code) }),
        modifier = FIELD.testTag("customer:code"),
    )
    Problem(s.problem, "customer:problem")
    PrimaryButton("Sign in", busy, "customer:verify") { onVerify(code) }
    TextButton(onClick = onResend, enabled = !busy, modifier = Modifier.testTag("customer:resend")) { Text("Send a new code") }
    TextButton(onClick = onBack, enabled = !busy, modifier = Modifier.testTag("customer:back")) { Text("Use another number") }
}

@Composable
private fun NameStep(
    s: CustomerStep.Name,
    busy: Boolean,
    onName: (String) -> Unit,
    onBack: () -> Unit,
) {
    var name by rememberSaveable { mutableStateOf("") }
    Text("Welcome! What is your name?", textAlign = TextAlign.Center, modifier = Modifier.testTag("customer:welcome"))
    OutlinedTextField(
        value = name,
        onValueChange = { name = it },
        label = { Text("Your name") },
        singleLine = true,
        enabled = !busy,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { onName(name) }),
        modifier = FIELD.testTag("customer:name"),
    )
    Problem(s.problem, "customer:problem")
    PrimaryButton("Continue", busy, "customer:finish") { onName(name) }
    TextButton(onClick = onBack, enabled = !busy, modifier = Modifier.testTag("customer:back")) { Text("Use another number") }
}

private const val CODE_LENGTH = 6
