package cloud.dashapp.laundry

import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class CustomerSignInTest {
    private val sent = CallResult.Done("whatsapp")

    private fun problem(
        field: String,
        message: String,
    ) = CallResult.Problem(422, field, message)

    @Test
    fun aBuildForOneLaundryNeverAsksWhichLaundry() =
        runTest {
            val auth = FakeAuth().apply { codes += sent }
            val s = CustomerSignIn(auth, MemoryStore(), "fresh")
            assertFalse(s.asksForLaundry)
            assertEquals(CustomerStep.Contact("fresh"), s.step.value)
            s.requestCode("typed-elsewhere", " +91 98765 43210 ")
            assertEquals(listOf("code fresh +91 98765 43210"), auth.calls)
            assertEquals(CustomerStep.Code("fresh", "+91 98765 43210", "whatsapp"), s.step.value)
        }

    @Test
    fun theLaundryAndContactAreCheckedBeforeAnyCall() =
        runTest {
            val auth = FakeAuth()
            val s = CustomerSignIn(auth, MemoryStore(mapOf(SecureStore.ORG to "sparkle")), "")
            assertTrue(s.asksForLaundry)
            assertEquals(CustomerStep.Contact("sparkle"), s.step.value) // the laundry signed in to last time
            s.requestCode(" ", "x")
            assertEquals("Enter your laundry's code.", (s.step.value as CustomerStep.Contact).problem)
            s.requestCode("fresh laundry", "x")
            assertEquals("A laundry's code has only letters, digits and dashes.", (s.step.value as CustomerStep.Contact).problem)
            s.requestCode("Fresh", " ")
            assertEquals(CustomerStep.Contact("fresh", "", "Enter your phone number or email."), s.step.value)
            assertTrue(auth.calls.isEmpty())
        }

    @Test
    fun theServersAndTheNetworksProblemsAreShownOnTheFirstStep() =
        runTest {
            val auth = FakeAuth().apply { codes += CallResult.Problem(429, "", "Too many codes. Try again in an hour.") }
            val s = CustomerSignIn(auth, MemoryStore(), "fresh")
            s.requestCode("", "a@b.c")
            assertEquals(CustomerStep.Contact("fresh", "a@b.c", "Too many codes. Try again in an hour."), s.step.value)
            auth.fail = true
            s.requestCode("", "a@b.c")
            assertEquals(CustomerSignIn.UNREACHABLE, (s.step.value as CustomerStep.Contact).problem)
        }

    @Test
    fun aKnownCustomerSignsInWithTheCode() =
        runTest {
            val auth = FakeAuth().apply { codes += sent; verifies += CallResult.Done(KEY) }
            val store = MemoryStore()
            var opened: String? = null
            val s = CustomerSignIn(auth, store, "fresh") { opened = it }
            s.verify("123456") // nothing asked yet: ignored
            s.verifyName("Meera") // ignored too
            assertTrue(auth.calls.isEmpty())
            s.requestCode("", "9876543210")
            s.verify(" ")
            assertEquals("Enter the code we sent.", (s.step.value as CustomerStep.Code).problem)
            s.verify(" 123456 ")
            assertEquals("verify fresh 9876543210 123456", auth.calls.last())
            assertEquals(CustomerStep.SignedIn("fresh"), s.step.value)
            assertEquals(KEY, store[SecureStore.SESSION])
            assertEquals("fresh", store[SecureStore.ORG])
            assertEquals("fresh", opened)
            assertFalse(s.back())
        }

    @Test
    fun aWrongCodeStaysOnTheCodeStepAndANewOneCanBeSent() =
        runTest {
            val auth = FakeAuth()
            auth.codes += sent
            auth.codes += CallResult.Done("email")
            auth.codes += problem("contact", "Enter your phone number or email.")
            auth.verifies += problem("code", "This code is wrong or too old. Ask for a new one.")
            val s = CustomerSignIn(auth, MemoryStore(), "fresh")
            s.requestCode("", "a@b.c")
            s.verify("000000")
            assertEquals("This code is wrong or too old. Ask for a new one.", (s.step.value as CustomerStep.Code).problem)
            s.resend()
            assertEquals(CustomerStep.Code("fresh", "a@b.c", "email", problem = "We sent a new code."), s.step.value)
            s.resend()
            assertEquals("Enter your phone number or email.", (s.step.value as CustomerStep.Code).problem)
            assertTrue(s.back())
            assertEquals(CustomerStep.Contact("fresh", "a@b.c"), s.step.value)
            s.resend() // not on the code step: ignored
            assertEquals(3, auth.calls.count { it.startsWith("code") })
        }

    @Test
    fun aNewPhoneGivesANameAndFinishesWithANewCode() =
        runTest {
            val auth = FakeAuth()
            auth.codes += sent
            auth.codes += sent
            auth.verifies += problem("name", "Tell us your name.")
            // The server counts the first code used once checked: the name comes back with a refused code.
            auth.verifies += problem("code", "This code is wrong or too old. Ask for a new one.")
            auth.verifies += CallResult.Done(KEY)
            val store = MemoryStore()
            val s = CustomerSignIn(auth, store, "fresh")
            s.requestCode("", "9876543210")
            s.verify("111111")
            assertEquals(CustomerStep.Name("fresh", "9876543210", "111111"), s.step.value)
            s.verifyName("  ")
            assertEquals("Tell us your name.", (s.step.value as CustomerStep.Name).problem)
            s.verifyName(" Meera ")
            assertEquals(
                CustomerStep.Code("fresh", "9876543210", "whatsapp", "Meera", "Enter the new code we sent to finish."),
                s.step.value,
            )
            s.verify("222222")
            assertEquals("verify fresh 9876543210 222222 Meera", auth.calls.last())
            assertEquals(CustomerStep.SignedIn("fresh"), s.step.value)
            assertEquals(KEY, store[SecureStore.SESSION])
        }

    @Test
    fun theNameStepShowsOtherProblemsAndCanGoBack() =
        runTest {
            val auth = FakeAuth()
            auth.codes += sent
            auth.codes += CallResult.Problem(429, "", "Too many codes. Try again in an hour.")
            repeat(2) { auth.verifies += problem("name", "Tell us your name.") }
            auth.verifies += problem("code", "This code is wrong or too old. Ask for a new one.")
            val s = CustomerSignIn(auth, MemoryStore(), "fresh")
            s.requestCode("", "9876543210")
            s.verify("111111")
            s.verifyName("Meera")
            assertEquals(CustomerStep.Name("fresh", "9876543210", "111111", "Tell us your name."), s.step.value)
            s.verifyName("Meera")
            assertEquals(CustomerStep.Code("fresh", "9876543210", "", "Meera", "Too many codes. Try again in an hour."), s.step.value)
            s.back()
            auth.codes += sent
            auth.verifies += problem("name", "Tell us your name.")
            s.requestCode("", "9876543210")
            s.verify("333333")
            assertTrue(s.step.value is CustomerStep.Name)
            assertTrue(s.back())
            assertEquals(CustomerStep.Contact("fresh", "9876543210"), s.step.value)
        }

    @Test
    fun anEmailCannotSignUpAndGoesBackToTheFirstStep() =
        runTest {
            val auth = FakeAuth()
            repeat(2) { auth.codes += CallResult.Done("email") }
            auth.verifies += problem("contact", "Sign up with your phone number first.")
            auth.verifies += problem("name", "Tell us your name.")
            auth.verifies += problem("contact", "Sign up with your phone number first.")
            val s = CustomerSignIn(auth, MemoryStore(), "fresh")
            s.requestCode("", "new@b.c")
            s.verify("111111")
            assertEquals(CustomerStep.Contact("fresh", "new@b.c", "Sign up with your phone number first."), s.step.value)
            s.requestCode("", "new@b.c")
            s.verify("222222")
            s.verifyName("Meera")
            assertEquals(CustomerStep.Contact("fresh", "new@b.c", "Sign up with your phone number first."), s.step.value)
        }

    @Test
    fun theNetworkFailingWhileVerifyingIsShown() =
        runTest {
            val auth = FakeAuth().apply { codes += sent }
            val s = CustomerSignIn(auth, MemoryStore(), "fresh")
            s.requestCode("", "9876543210")
            auth.fail = true
            s.verify("123456")
            assertEquals(CustomerSignIn.UNREACHABLE, (s.step.value as CustomerStep.Code).problem)
        }

    @Test
    fun signingOutForgetsTheSessionButKeepsTheLaundry() {
        val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
        val s = CustomerSignIn(FakeAuth(), store, "")
        s.signedOut("Your sign-in has ended. Sign in again.")
        assertNull(store[SecureStore.SESSION])
        assertEquals(CustomerStep.Contact("fresh", problem = "Your sign-in has ended. Sign in again."), s.step.value)
    }
}
