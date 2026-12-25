package cloud.dashapp.mobile

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.unit.dp
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

// Long, because the first test also loads Compose and Skia while the runner still builds the Android app.
@OptIn(ExperimentalTestApi::class)
internal fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
internal fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

private const val VERIFY = "POST /api/public/customers/fresh/verify"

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
            setContent { App(FakePlatform(Kind.LaundryTeam, store, portal.engine)) }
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
            waitUntil(timeoutMillis = 30_000) { scans() > before }

            onNodeWithTag("org").performClick()
            onNodeWithTag("org:sparkle").performClick()
            waitForText("Hello at Sparkle")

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
                    on("POST /api/public/customers/fresh/code", """{"sent":true}""")
                    on(VERIFY, """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
                    on("GET /api/public/laundry/fresh/me/screens/home", screen("home", "Hello Meera"))
                    on("GET /api/public/laundry/fresh/me/screens/order/o1", screen("o1", "Order AND-1001"))
                    on("GET /api/public/laundry/fresh/me/screens/pickup", screen("pickup", "Book a pickup"))
                    on("GET /api/public/customers/fresh/me/screens/profile", screen("profile", "My details"))
                    on("POST /api/public/customers/fresh/me/logout", """{"ok":true}""")
                }
            val store = MemoryStore()
            setContent { App(FakePlatform(Kind.Laundry, store, portal.engine)) }
            waitForTag("customer:org")
            onNodeWithTag("customer:org").performTextInput("fresh")
            onNodeWithTag("customer:phone").performTextInput("9876543210")
            onNodeWithTag("customer:send").performClick()
            waitForText("code to 9876543210")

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
            assertEquals(KEY, portal.last("GET /api/public/laundry/fresh/me/screens/home").headers["x-customer-session"])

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
            waitForTag("customer:phone")
            assertTrue("POST /api/public/customers/fresh/me/logout" in portal.log)
            assertNull(store[SecureStore.SESSION])
        }

    @Test
    fun aBuildForOneLaundryAsksOnlyForThePhoneAndCanGoBack() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("POST /api/public/customers/fresh/code", """{"sent":true}""")
                    on(VERIFY, """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
                }
            setContent { App(FakePlatform(Kind.Laundry, MemoryStore(), portal.engine, org = "fresh")) }
            waitForTag("customer:phone")
            assertEquals(0, onAllNodesWithTag("customer:org").fetchSemanticsNodes().size)
            onNodeWithTag("customer:send").performClick()
            waitForText("Enter your phone number or email.")
            onNodeWithTag("customer:other-way").performClick()
            waitForText("Use my phone number")
            onNodeWithTag("customer:other-way").performClick()
            waitForText("Use my email")
            onNodeWithTag("customer:phone").performTextInput("9876543210")
            onNodeWithTag("customer:send").performClick()
            waitForText("code to 9876543210")
            onNodeWithTag("customer:back").performClick()
            waitForTag("customer:send")
            onNodeWithTag("customer:send").performClick()
            waitForTag("customer:code")
            onNodeWithTag("customer:code").performTextInput("12ab3456789")
            onNodeWithTag("customer:verify").performClick()
            waitForTag("customer:name")
            onNodeWithTag("customer:friend").performTextInput("RAVI5")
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
            setContent { App(FakePlatform(Kind.LaundryTeam, store, portal.engine)) }
            waitForText("new@fresh.in cannot open laundry-team yet")
            onNodeWithTag("message:action").performClick()
            waitForTag("signin:submit")
            assertNull(store[SecureStore.TOKEN])
        }

    @Test
    fun anUnreachableServerOffersToTryAgain() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", """{"error":"Down for maintenance."}""", 503) }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            setContent { App(FakePlatform(Kind.LaundryTeam, store, portal.engine)) }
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
            setContent { App(FakePlatform(Kind.LaundryTeam, MemoryStore(mapOf(SecureStore.TOKEN to "old")), portal.engine)) }
            waitForText("Your sign-in has ended.")
        }

    @Test
    fun theSettingsPageChangesTheThemeAtOnceAndBackClosesIt() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("GET /api/public/shop/fresh/me/screens/home", screen("home", "Hello Meera"))
                    on("POST /api/public/customers/fresh/me/logout", """{"ok":true}""")
                }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val platform = FakePlatform(Brand(Kind.Shop, "Acme", org = "fresh", color = "#aa3300", version = "2.4.0"), store, portal.engine)
            val model = AppModel(platform)
            setContent { App(platform, model) }
            waitForText("Hello Meera")
            onNodeWithTag("account").performClick()
            onNodeWithTag("settings").performClick()
            waitForTag("look:brand")
            assertEquals(0, onAllNodesWithTag("refresh").fetchSemanticsNodes().size)

            onNodeWithTag("theme:System").assertIsSelected()
            onNodeWithTag("theme:Dark").performClick()
            onNodeWithTag("theme:Dark").assertIsSelected().assertHeightIsAtLeast(48.dp)
            assertEquals("Dark", store[SecureStore.THEME])

            onNodeWithTag("look:brand").assertIsSelected().assertTextContains("Acme's colour")
            model.looks.forEach { onNodeWithTag("look:${it.id}").performScrollTo().assertHeightIsAtLeast(48.dp) }
            onNodeWithTag("look:ocean").performScrollTo().performClick()
            onNodeWithTag("look:ocean").assertIsSelected()
            onNodeWithTag("look:brand").assertIsNotSelected()
            assertEquals("ocean", store[SecureStore.LOOK])
            onNodeWithTag("settings:version").performScrollTo().assertTextContains("Version 2.4.0")

            onNodeWithTag("back").performClick()
            waitForText("Hello Meera")
            // The phone's own back button asks the model.
            onNodeWithTag("account").performClick()
            onNodeWithTag("settings").performClick()
            waitForTag("look:ocean")
            assertTrue(runOnIdle { model.back() })
            waitForText("Hello Meera")

            onNodeWithTag("account").performClick()
            onNodeWithTag("settings").performClick()
            waitForTag("settings:signout")
            onNodeWithTag("settings:signout").performScrollTo().performClick()
            waitForTag("customer:send")
            assertNull(store[SecureStore.SESSION])
            assertEquals("ocean", store[SecureStore.LOOK])
        }

    @Test
    fun theBellCountsAndLeadsToTheMessagesAndTheMenuToHelp() =
        runComposeUiTest {
            val count = "GET /api/public/customers/fresh/me/inbox/count"
            val portal =
                FakePortal().apply {
                    on("GET /api/public/shop/fresh/me/screens/home", screen("home", "Hello Meera"))
                    on(count, """{"unread":3}""")
                    on(
                        "GET /api/public/customers/fresh/me/screens/inbox",
                        """{"schema":1,"id":"inbox","root":{"type":"column","children":[{"type":"button","label":"Mark all as read",
                           "onClick":[{"type":"emit","signal":"inbox.read"}]}]}}""",
                    )
                    on("GET /api/public/support/fresh/me/screens/help", screen("help", "How can we help?"))
                }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            setContent { App(FakePlatform(Kind.Shop, store, portal.engine, org = "fresh")) }
            waitForText("Hello Meera")
            // The button merges what is in it, so the number is looked for in the unmerged tree.
            val numbers = { onAllNodesWithTag("bell:count", useUnmergedTree = true).fetchSemanticsNodes().size }
            waitUntil(timeoutMillis = 30_000) { numbers() == 1 }
            onNodeWithTag("bell").assertContentDescriptionEquals("Messages, 3 new").performClick()
            waitForText("Mark all as read")
            assertEquals(KEY, portal.last(count).headers["x-customer-session"])
            portal.on(count, """{"unread":0}""")
            onNodeWithText("Mark all as read").performClick()
            waitUntil(timeoutMillis = 30_000) { numbers() == 0 }

            onNodeWithTag("account").performClick()
            onNodeWithTag("help").performClick()
            waitForText("How can we help?")
            assertEquals("support.dashapp.cloud", portal.last("GET /api/public/support/fresh/me/screens/help").url.host)
        }

    @Test
    fun theCrmAppShowsTheNoteTakerBetweenItsOwnScreens() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("GET /api/session", SESSION)
                    on("GET /api/o/fresh/crm/screens/home", screen("home", "Three calls today"))
                    on("GET /api/o/fresh/crm/screens/more", screen("more", "More to do", "notetaker"))
                    on("GET /api/o/fresh/notetaker/screens/home", screen("home", "Your meetings", "notetaker/meetings/m1"))
                    on("GET /api/o/fresh/notetaker/screens/meetings/m1", screen("m1", "Call with Casa"))
                }
            setContent { App(FakePlatform(Kind.Crm, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal.engine)) }
            waitForText("Three calls today")
            // The team has no inbox and no customers' help.
            assertEquals(0, onAllNodesWithTag("bell").fetchSemanticsNodes().size)
            assertTrue(portal.log.none { it.contains("inbox") })
            onNodeWithTag("tab:more").performClick()
            waitForText("More to do")
            onNodeWithText("Open order").performClick()
            waitForText("Your meetings")
            onNodeWithText("Open order").performClick()
            waitForText("Call with Casa")
            onNodeWithTag("tab:more").assertIsSelected()
            onNodeWithTag("back").performClick()
            waitForText("Your meetings")
            onNodeWithTag("back").performClick()
            waitForText("More to do")
        }

    @Test
    fun anOldVersionMustUpdateAndANewerOneIsOffered() =
        runComposeUiTest {
            val hello = "POST /api/public/mobile/fresh/apps/abc/hello"
            val portal =
                FakePortal().apply {
                    on("GET /api/session", SESSION)
                    on("GET /api/o/fresh/fleet/ride", """{"rider":null}""")
                    on("GET /api/o/fresh/fleet/screens/home", screen("home", "Two jobs"))
                    on(hello, """{"update":"offer","note":"Faster maps","storeUrl":"https://store.test/x"}""")
                }
            val brand = Brand(Kind.Rider, "Fresh Riders", org = "fresh", code = "abc", color = "#aa3300")
            val platform = FakePlatform(brand, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal.engine)
            setContent { App(platform) }
            waitForText("Two jobs")
            waitForText("Faster maps")
            onNodeWithTag("update:open").performClick()
            assertEquals(listOf("https://store.test/x"), platform.opened)
            onNodeWithTag("update:later").performClick()
            waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag("update").fetchSemanticsNodes().isEmpty() }
        }

    @Test
    fun aVersionThatIsTooOldOnlyOffersTheStore() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("POST /api/public/mobile/fresh/apps/abc/hello", """{"update":"must","storeUrl":"https://store.test/x"}""") }
            val platform = FakePlatform(Brand(Kind.Shop, "Fresh", org = "fresh", code = "abc"), MemoryStore(), portal.engine)
            setContent { App(platform) }
            waitForText("This version is too old.")
            onNodeWithTag("message:action").performClick()
            waitUntil(timeoutMillis = 30_000) { platform.opened.isNotEmpty() }
        }
}
