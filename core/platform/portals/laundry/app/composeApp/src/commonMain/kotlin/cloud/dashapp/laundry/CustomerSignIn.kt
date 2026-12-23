package cloud.dashapp.laundry

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The customer API calls sign-in needs ([LaundryApi] in the app). */
interface CustomerAuth {
    suspend fun sendCode(
        org: String,
        contact: String,
    ): CallResult

    suspend fun verify(
        org: String,
        contact: String,
        code: String,
        name: String,
    ): CallResult
}

/** Where a customer is in signing in. */
sealed interface CustomerStep {
    /** Which laundry (when the build names none) and the phone or email to send a code to. */
    data class Contact(
        val org: String,
        val contact: String = "",
        val problem: String? = null,
    ) : CustomerStep

    /** A code was sent by [channel] (whatsapp or email). [name] is kept for a new customer who already gave it. */
    data class Code(
        val org: String,
        val contact: String,
        val channel: String,
        val name: String = "",
        val problem: String? = null,
    ) : CustomerStep

    /** The code was right but nobody has this phone yet: the server needs the new customer's name. */
    data class Name(
        val org: String,
        val contact: String,
        val code: String,
        val problem: String? = null,
    ) : CustomerStep

    data class SignedIn(
        val org: String,
    ) : CustomerStep
}

/**
 * Customer sign-in without a DashApp account: phone (or email) → 6-digit code → session. A 422 on `name` means a new
 * customer: the app asks their name and verifies again. The session key is kept in the [SecureStore] and sent as
 * `x-laundry-session`; a 401 later ([signedOut]) starts over.
 */
class CustomerSignIn(
    private val auth: CustomerAuth,
    private val store: SecureStore,
    private val defaultOrg: String,
    private val onSignedIn: (org: String) -> Unit = {},
) {
    private val stepFlow = MutableStateFlow<CustomerStep>(CustomerStep.Contact(rememberedOrg()))
    val step: StateFlow<CustomerStep> = stepFlow.asStateFlow()

    /** True when the build names no laundry: the customer types its code (the organization's slug). */
    val asksForLaundry: Boolean get() = defaultOrg.isEmpty()

    private fun rememberedOrg(): String = defaultOrg.ifEmpty { store[SecureStore.ORG].orEmpty() }

    /** Back to the first step, saying why when it was not the customer's choice. */
    fun signedOut(message: String? = null) {
        store[SecureStore.SESSION] = null
        stepFlow.value = CustomerStep.Contact(rememberedOrg(), problem = message)
    }

    /** From the code or name step back to the first one, keeping what was typed. False on the first step. */
    fun back(): Boolean =
        when (val s = stepFlow.value) {
            is CustomerStep.Code -> {
                stepFlow.value = CustomerStep.Contact(s.org, s.contact)
                true
            }
            is CustomerStep.Name -> {
                stepFlow.value = CustomerStep.Contact(s.org, s.contact)
                true
            }
            else -> false
        }

    /** Sends a code to [contact] at laundry [org] (ignored when the build names one). */
    suspend fun requestCode(
        org: String,
        contact: String,
    ) {
        val laundry = (if (asksForLaundry) org else defaultOrg).trim().lowercase()
        val who = contact.trim()
        val problem =
            when {
                laundry.isEmpty() -> "Enter your laundry's code."
                !SLUG.matches(laundry) -> "A laundry's code has only letters, digits and dashes."
                who.isEmpty() -> "Enter your phone number or email."
                else -> null
            }
        if (problem != null) {
            stepFlow.value = CustomerStep.Contact(laundry, who, problem)
            return
        }
        stepFlow.value =
            when (val r = call { auth.sendCode(laundry, who) }) {
                is CallResult.Done -> CustomerStep.Code(laundry, who, r.value)
                is CallResult.Problem -> CustomerStep.Contact(laundry, who, r.message)
            }
    }

    /** Sends a new code to the same contact. */
    suspend fun resend() {
        val s = stepFlow.value as? CustomerStep.Code ?: return
        stepFlow.value =
            when (val r = call { auth.sendCode(s.org, s.contact) }) {
                is CallResult.Done -> s.copy(channel = r.value, problem = "We sent a new code.")
                is CallResult.Problem -> s.copy(problem = r.message)
            }
    }

    /** Checks the code; a new customer is asked their name next. */
    suspend fun verify(code: String) {
        val s = stepFlow.value as? CustomerStep.Code ?: return
        val digits = code.trim()
        if (digits.isEmpty()) {
            stepFlow.value = s.copy(problem = "Enter the code we sent.")
            return
        }
        when (val r = call { auth.verify(s.org, s.contact, digits, s.name) }) {
            is CallResult.Done -> signIn(s.org, r.value)
            is CallResult.Problem ->
                stepFlow.value =
                    when (r.field) {
                        "name" -> CustomerStep.Name(s.org, s.contact, digits)
                        // An email cannot sign a new customer up: back to the first step to give a phone number.
                        "contact" -> CustomerStep.Contact(s.org, s.contact, r.message)
                        else -> s.copy(problem = r.message)
                    }
        }
    }

    /**
     * Signs a new customer up with [name]. When the server no longer takes the code (it may count it used once
     * checked), a new code is sent and the name is kept for it.
     */
    suspend fun verifyName(name: String) {
        val s = stepFlow.value as? CustomerStep.Name ?: return
        val n = name.trim()
        if (n.isEmpty()) {
            stepFlow.value = s.copy(problem = "Tell us your name.")
            return
        }
        when (val r = call { auth.verify(s.org, s.contact, s.code, n) }) {
            is CallResult.Done -> signIn(s.org, r.value)
            is CallResult.Problem ->
                stepFlow.value =
                    when (r.field) {
                        "code" ->
                            when (val again = call { auth.sendCode(s.org, s.contact) }) {
                                is CallResult.Done -> CustomerStep.Code(s.org, s.contact, again.value, n, "Enter the new code we sent to finish.")
                                is CallResult.Problem -> CustomerStep.Code(s.org, s.contact, "", n, again.message)
                            }
                        "contact" -> CustomerStep.Contact(s.org, s.contact, r.message)
                        else -> s.copy(problem = r.message)
                    }
        }
    }

    private fun signIn(
        org: String,
        session: String,
    ) {
        store[SecureStore.SESSION] = session
        store[SecureStore.ORG] = org
        stepFlow.value = CustomerStep.SignedIn(org)
        onSignedIn(org)
    }

    private suspend fun call(block: suspend () -> CallResult): CallResult =
        try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            CallResult.Problem(0, "", UNREACHABLE)
        }

    companion object {
        const val UNREACHABLE = "The laundry could not be reached. Check your connection and try again."
        private val SLUG = Regex("^[a-z0-9][a-z0-9-]*$")
    }
}
