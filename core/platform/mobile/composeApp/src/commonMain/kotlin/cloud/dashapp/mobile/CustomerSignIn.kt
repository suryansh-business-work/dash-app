package cloud.dashapp.mobile

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The customer API calls sign-in needs ([Api] in the app). */
interface CustomerAuth {
    /** [phone] may be the email a customer confirmed before. */
    suspend fun sendCode(
        org: String,
        phone: String,
    ): CallResult

    suspend fun verify(
        org: String,
        phone: String,
        code: String,
        name: String,
        /** The code of the friend who sent a new customer. */
        referral: String,
    ): CallResult
}

/** Where a customer is in signing in. */
sealed interface CustomerStep {
    /** Which business (when the build names none) and the phone to send a code to. */
    data class Phone(
        val org: String,
        val phone: String = "",
        val problem: String? = null,
    ) : CustomerStep

    /** A code was sent. [name] and [referral] are kept for a new customer who already gave them. */
    data class Code(
        val org: String,
        val phone: String,
        val name: String = "",
        val referral: String = "",
        val problem: String? = null,
    ) : CustomerStep

    /** The code was right but nobody has this phone yet: the server needs the new customer's name. */
    data class Name(
        val org: String,
        val phone: String,
        val code: String,
        val problem: String? = null,
    ) : CustomerStep

    data class SignedIn(
        val org: String,
    ) : CustomerStep
}

/**
 * Customer sign-in without a DashApp account: phone → 6-digit code → session. Who confirmed an email may use it in place
 * of the phone. A 422 on `name` means a new
 * customer: the app asks their name and verifies again. The session key is kept in the [SecureStore] and sent as
 * `x-customer-session`; a 401 later ([signedOut]) starts over.
 */
class CustomerSignIn(
    private val auth: CustomerAuth,
    private val store: SecureStore,
    private val defaultOrg: String,
    private val onSignedIn: (org: String) -> Unit = {},
) {
    private val stepFlow = MutableStateFlow<CustomerStep>(CustomerStep.Phone(rememberedOrg()))
    val step: StateFlow<CustomerStep> = stepFlow.asStateFlow()

    /** The business that was chosen on a page before, when the build names none. */
    private var chosen: String? = null

    /** The number the last code went to. */
    var phone: String? = null
        private set

    /** True when nothing says which business it is: the customer types its code (the organization's slug). */
    val asksForOrg: Boolean get() = defaultOrg.isEmpty() && chosen == null

    /** Starts at [org], or by asking for a business when it is null. */
    fun at(
        org: String?,
        message: String? = null,
    ) {
        chosen = org
        stepFlow.value = CustomerStep.Phone(org ?: rememberedOrg(), problem = message)
    }

    private fun rememberedOrg(): String = defaultOrg.ifEmpty { store[SecureStore.ORG].orEmpty() }

    /** Back to the first step, saying why when it was not the customer's choice. */
    fun signedOut(message: String? = null) {
        store[SecureStore.SESSION] = null
        stepFlow.value = CustomerStep.Phone(rememberedOrg(), problem = message)
    }

    /** From the code or name step back to the first one, keeping what was typed. False on the first step. */
    fun back(): Boolean =
        when (val s = stepFlow.value) {
            is CustomerStep.Code -> {
                stepFlow.value = CustomerStep.Phone(s.org, s.phone)
                true
            }
            is CustomerStep.Name -> {
                stepFlow.value = CustomerStep.Phone(s.org, s.phone)
                true
            }
            else -> false
        }

    /** Sends a code to [phone] at [org] (ignored when the build names one). */
    suspend fun requestCode(
        org: String,
        phone: String,
    ) {
        val slug = (if (asksForOrg) org else chosen ?: defaultOrg).trim().lowercase()
        val who = phone.trim()
        val problem =
            when {
                slug.isEmpty() -> "Enter the code of the business."
                !SLUG.matches(slug) -> "A business's code has only letters, digits and dashes."
                who.isEmpty() -> "Enter your phone number or email."
                else -> null
            }
        if (problem != null) {
            stepFlow.value = CustomerStep.Phone(slug, who, problem)
            return
        }
        this.phone = who
        stepFlow.value =
            when (val r = call { auth.sendCode(slug, who) }) {
                is CallResult.Done -> CustomerStep.Code(slug, who)
                is CallResult.Problem -> CustomerStep.Phone(slug, who, r.message)
            }
    }

    /** Sends a new code to the same phone. */
    suspend fun resend() {
        val s = stepFlow.value as? CustomerStep.Code ?: return
        stepFlow.value =
            when (val r = call { auth.sendCode(s.org, s.phone) }) {
                is CallResult.Done -> s.copy(problem = "We sent a new code.")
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
        when (val r = call { auth.verify(s.org, s.phone, digits, s.name, s.referral) }) {
            is CallResult.Done -> signIn(s.org, r.value)
            is CallResult.Problem ->
                stepFlow.value =
                    when (r.field) {
                        "name" -> CustomerStep.Name(s.org, s.phone, digits)
                        "phone", "email" -> CustomerStep.Phone(s.org, s.phone, r.message)
                        else -> s.copy(problem = r.message)
                    }
        }
    }

    /**
     * Signs a new customer up with [name]. When the server no longer takes the code (it may count it used once
     * checked), a new code is sent and the name is kept for it.
     */
    suspend fun verifyName(
        name: String,
        referral: String = "",
    ) {
        val s = stepFlow.value as? CustomerStep.Name ?: return
        val n = name.trim()
        val friend = referral.trim()
        if (n.isEmpty()) {
            stepFlow.value = s.copy(problem = "Tell us your name.")
            return
        }
        when (val r = call { auth.verify(s.org, s.phone, s.code, n, friend) }) {
            is CallResult.Done -> signIn(s.org, r.value)
            is CallResult.Problem ->
                stepFlow.value =
                    when (r.field) {
                        "code" ->
                            when (val again = call { auth.sendCode(s.org, s.phone) }) {
                                is CallResult.Done -> CustomerStep.Code(s.org, s.phone, n, friend, "Enter the new code we sent to finish.")
                                is CallResult.Problem -> CustomerStep.Code(s.org, s.phone, n, friend, again.message)
                            }
                        "phone", "email" -> CustomerStep.Phone(s.org, s.phone, r.message)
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
        const val UNREACHABLE = "DashApp could not be reached. Check your connection and try again."
        private val SLUG = Regex("^[a-z0-9][a-z0-9-]*$")
    }
}
