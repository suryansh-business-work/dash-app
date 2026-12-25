package cloud.dashapp.mobile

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

/** Staff: the DashApp account their manager made (email and password). */
@Composable
fun StaffSignInScreen(
    brand: Brand,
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
    SignInPage(brand.name, "${brand.kind.lead} Sign in with your DashApp account.") {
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
 * Customers: no DashApp account. Their phone gets a 6-digit code; a new phone is asked a name. Each step
 * is [CustomerSignIn]'s; this only draws it. Calls run in [appScope], which outlives this screen.
 */
@Composable
fun CustomerSignInScreen(
    brand: Brand,
    signIn: CustomerSignIn,
    appScope: CoroutineScope,
    /** Back to the page of restaurants, in the app that has one. */
    onOther: (() -> Unit)? = null,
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
    SignInPage(brand.name, brand.kind.lead) {
        when (val s = step) {
            is CustomerStep.Phone -> PhoneStep(s, signIn.asksForOrg, busy) { org, phone -> go { signIn.requestCode(org, phone) } }
            is CustomerStep.Code ->
                CodeStep(
                    s,
                    busy,
                    onVerify = { code -> go { signIn.verify(code) } },
                    onResend = { go { signIn.resend() } },
                    onBack = { signIn.back() },
                )
            is CustomerStep.Name ->
                NameStep(s, busy, onName = { name, friend -> go { signIn.verifyName(name, friend) } }, onBack = { signIn.back() })
            is CustomerStep.SignedIn -> CircularProgressIndicator(Modifier.testTag("customer:opening"))
        }
        onOther?.let { TextButton(onClick = it, enabled = !busy, modifier = Modifier.testTag("customer:other")) { Text("Other restaurants") } }
    }
}

@Composable
private fun PhoneStep(
    s: CustomerStep.Phone,
    asksForOrg: Boolean,
    busy: Boolean,
    onSend: (org: String, phone: String) -> Unit,
) {
    var org by rememberSaveable(s.org) { mutableStateOf(s.org) }
    var phone by rememberSaveable(s.phone) { mutableStateOf(s.phone) }
    var byEmail by rememberSaveable(s.phone) { mutableStateOf('@' in s.phone) }
    if (asksForOrg) {
        OutlinedTextField(
            value = org,
            onValueChange = { org = it },
            label = { Text("Code of the business") },
            supportingText = { Text("It is on your bill and in every message you got.") },
            singleLine = true,
            enabled = !busy,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next, autoCorrectEnabled = false),
            modifier = FIELD.testTag("customer:org"),
        )
    }
    OutlinedTextField(
        value = phone,
        onValueChange = { phone = it },
        label = { Text(if (byEmail) "Email" else "Phone number") },
        supportingText = if (byEmail) ({ Text("The one you confirmed in the app before.") }) else null,
        singleLine = true,
        enabled = !busy,
        keyboardOptions = KeyboardOptions(
                keyboardType = if (byEmail) KeyboardType.Email else KeyboardType.Phone,
                imeAction = ImeAction.Done,
                autoCorrectEnabled = false,
            ),
        keyboardActions = KeyboardActions(onDone = { onSend(org, phone) }),
        modifier = FIELD.testTag("customer:phone"),
    )
    Problem(s.problem, "customer:problem")
    PrimaryButton("Send me a code", busy, "customer:send") { onSend(org, phone) }
    TextButton(
        onClick = {
            byEmail = !byEmail
            phone = ""
        },
        enabled = !busy,
        modifier = Modifier.testTag("customer:other-way"),
    ) { Text(if (byEmail) "Use my phone number" else "Use my email") }
}

@Composable
private fun CodeStep(
    s: CustomerStep.Code,
    busy: Boolean,
    onVerify: (String) -> Unit,
    onResend: () -> Unit,
    onBack: () -> Unit,
) {
    var code by remember(s.phone) { mutableStateOf("") }
    Text("We sent a 6-digit code to ${s.phone}.", textAlign = TextAlign.Center, modifier = Modifier.testTag("customer:sent"))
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
    TextButton(onClick = onBack, enabled = !busy, modifier = Modifier.testTag("customer:back")) { Text("Use another number or email") }
}

@Composable
private fun NameStep(
    s: CustomerStep.Name,
    busy: Boolean,
    onName: (name: String, friend: String) -> Unit,
    onBack: () -> Unit,
) {
    var name by rememberSaveable { mutableStateOf("") }
    var friend by rememberSaveable { mutableStateOf("") }
    Text("Welcome! What is your name?", textAlign = TextAlign.Center, modifier = Modifier.testTag("customer:welcome"))
    OutlinedTextField(
        value = name,
        onValueChange = { name = it },
        label = { Text("Your name") },
        singleLine = true,
        enabled = !busy,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next),
        modifier = FIELD.testTag("customer:name"),
    )
    OutlinedTextField(
        value = friend,
        onValueChange = { friend = it },
        label = { Text("A friend's code (optional)") },
        singleLine = true,
        enabled = !busy,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done, autoCorrectEnabled = false),
        keyboardActions = KeyboardActions(onDone = { onName(name, friend) }),
        modifier = FIELD.testTag("customer:friend"),
    )
    Problem(s.problem, "customer:problem")
    PrimaryButton("Continue", busy, "customer:finish") { onName(name, friend) }
    TextButton(onClick = onBack, enabled = !busy, modifier = Modifier.testTag("customer:back")) { Text("Use another number or email") }
}

private const val CODE_LENGTH = 6
