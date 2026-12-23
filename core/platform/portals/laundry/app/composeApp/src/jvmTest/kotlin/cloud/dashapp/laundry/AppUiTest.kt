package cloud.dashapp.laundry

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 5_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 5_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

private const val VERIFY = "POST /api/public/laundry/fresh/verify"

@OptIn(ExperimentalTestApi::class)
class AppUiTest {
    @Test
    fun aWorkerSignsInWorksSwitchesLaundryAndSignsOut() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("POST /api/auth/token", """{"token":"tok"}""")
                    on("GET /api/session", SESSION)
                    on("GET /api/o/fresh/laundry/screens/home", screen("home", "Hello Ravi"))
                    on("GET /api/o/fresh/laundry/screens/scan", screen("scan", "Scan the tag"))
                    on("GET /api/o/fresh/laundry/screens/order/o1", screen("o1", "Order AND-1001"))
                    on("GET /api/o/sparkle/laundry/screens/home", screen("home", "Hello at Sparkle"))
                }
            val store = MemoryStore()
            setContent { App(FakePlatform(Flavour.Worker, store, portal.engine)) }
            waitForTag("signin:submit")
            onNodeWithTag("signin:submit").performClick()
            waitForText("Enter your email address.")

            onNodeWithTag("signin:email").performTextInput("ravi@fresh.in")
            onNodeWithTag("signin:password").performTextInput("pw")
            onNodeWithTag("signin:show").performClick()
            onNodeWithTag("signin:submit").performClick()
            waitForText("Hello Ravi")
            assertEquals("tok", store[SecureStore.TOKEN])

            onNodeWithText("Open order").performClick()
            waitForText("Order AND-1001")
            onNodeWithTag("back").performClick()
            waitForText("Hello Ravi")

            onNodeWithTag("tab:scan").performClick()
            waitForText("Scan the tag")
            val scans = { portal.log.count { it == "GET /api/o/fresh/laundry/screens/scan" } }
            val before = scans()
            onNodeWithTag("refresh").performClick()
            waitUntil(timeoutMillis = 5_000) { scans() > before }

            onNodeWithTag("org").performClick()
            onNodeWithTag("org:sparkle").performClick()
            waitForText("Hello at Sparkle")

            onNodeWithTag("account").performClick()
            onNodeWithTag("theme:Dark").performClick()
            assertEquals("Dark", store[SecureStore.THEME])
            onNodeWithTag("account").performClick()
            onNodeWithTag("signout").performClick()
            waitForTag("signin:submit")
            assertNull(store[SecureStore.TOKEN])
        }

    @Test
    fun aNewCustomerSignsUpWithACodeAndFollowsAnOrder() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("POST /api/public/laundry/fresh/code", """{"sent":true,"channel":"whatsapp"}""")
                    on(VERIFY, """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
                    on("GET /api/public/laundry/fresh/me/screens/home", screen("home", "Hello Meera"))
                    on("GET /api/public/laundry/fresh/me/screens/order/o1", screen("o1", "Order AND-1001"))
                    on("GET /api/public/laundry/fresh/me/screens/pickup", screen("pickup", "Book a pickup"))
                    on("GET /api/public/laundry/fresh/me/screens/profile", screen("profile", "My details"))
                    on("POST /api/public/laundry/fresh/me/logout", """{"ok":true}""")
                }
            val store = MemoryStore()
            setContent { App(FakePlatform(Flavour.Customer, store, portal.engine)) }
            waitForTag("customer:org")
            onNodeWithTag("customer:org").performTextInput("fresh")
            onNodeWithTag("customer:contact").performTextInput("9876543210")
            onNodeWithTag("customer:send").performClick()
            waitForText("on WhatsApp to 9876543210")

            onNodeWithTag("customer:resend").performClick()
            waitForText("We sent a new code.")
            onNodeWithTag("customer:code").performTextInput("111111")
            onNodeWithTag("customer:verify").performClick()

            // A new phone: the name, then a fresh code because the server counted the first one used.
            waitForTag("customer:name")
            portal.on(VERIFY, """{"error":"Invalid","fields":{"code":"This code is wrong or too old. Ask for a new one."}}""", 422)
            onNodeWithTag("customer:name").performTextInput("Meera")
            onNodeWithTag("customer:finish").performClick()
            waitForText("Enter the new code we sent to finish.")
            portal.on(VERIFY, """{"session":"$KEY"}""")
            onNodeWithTag("customer:code").performTextInput("222222")
            onNodeWithTag("customer:verify").performClick()
            waitForText("Hello Meera")
            assertEquals(KEY, store[SecureStore.SESSION])
            assertEquals(KEY, portal.last("GET /api/public/laundry/fresh/me/screens/home").headers["x-laundry-session"])

            onNodeWithText("Open order").performClick()
            waitForText("Order AND-1001")
            onNodeWithTag("back").performClick()
            waitForText("Hello Meera")
            onNodeWithTag("tab:pickup").performClick()
            waitForText("Book a pickup")
            onNodeWithTag("tab:profile").performClick()
            waitForText("My details")

            onNodeWithTag("account").performClick()
            onNodeWithTag("signout").performClick()
            waitForTag("customer:contact")
            assertTrue("POST /api/public/laundry/fresh/me/logout" in portal.log)
            assertNull(store[SecureStore.SESSION])
        }

    @Test
    fun aBuildForOneLaundryAsksOnlyForThePhoneAndCanGoBack() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("POST /api/public/laundry/fresh/code", """{"sent":true,"channel":"email"}""")
                    on(VERIFY, """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
                }
            setContent { App(FakePlatform(Flavour.Customer, MemoryStore(), portal.engine, laundry = "fresh")) }
            waitForTag("customer:contact")
            assertEquals(0, onAllNodesWithTag("customer:org").fetchSemanticsNodes().size)
            onNodeWithTag("customer:send").performClick()
            waitForText("Enter your phone number or email.")
            onNodeWithTag("customer:contact").performTextInput("meera@mail.in")
            onNodeWithTag("customer:send").performClick()
            waitForText("by email to meera@mail.in")
            onNodeWithTag("customer:back").performClick()
            waitForTag("customer:send")
            onNodeWithTag("customer:send").performClick()
            waitForTag("customer:code")
            onNodeWithTag("customer:code").performTextInput("12ab3456789")
            onNodeWithTag("customer:verify").performClick()
            waitForTag("customer:name")
            onNodeWithTag("customer:finish").performClick()
            waitForText("Tell us your name.")
            onNodeWithTag("customer:back").performClick()
            waitForTag("customer:send")
            assertTrue(portal.bodyOf(portal.seen.indexOfLast { it.url.encodedPath.endsWith("/verify") }).contains("\"123456\""))
        }

    @Test
    fun anEndedSignInAsksAgainAndAnAccountWithoutLaundryIsToldWhy() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", """{"user":{"email":"new@fresh.in"},"orgs":[]}""") }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            setContent { App(FakePlatform(Flavour.Rider, store, portal.engine)) }
            waitForText("new@fresh.in is not in a laundry")
            onNodeWithTag("message:action").performClick()
            waitForTag("signin:submit")
            assertNull(store[SecureStore.TOKEN])
        }

    @Test
    fun anUnreachableServerOffersToTryAgain() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", """{"error":"Down for maintenance."}""", 503) }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            setContent { App(FakePlatform(Flavour.Rider, store, portal.engine)) }
            waitForText("Down for maintenance.")
            portal.on("GET /api/session", SESSION)
            portal.on("GET /api/o/fresh/laundry/screens/home", screen("home", "Today's trip"))
            onNodeWithTag("message:action").performClick()
            waitForText("Today's trip")
            onNodeWithTag("tab:trip").assertExists()
        }

    @Test
    fun anExpiredTokenAsksToSignInAgain() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", "{}", 401) }
            setContent { App(FakePlatform(Flavour.Worker, MemoryStore(mapOf(SecureStore.TOKEN to "old")), portal.engine)) }
            waitForText("Your sign-in has ended.")
        }
}
