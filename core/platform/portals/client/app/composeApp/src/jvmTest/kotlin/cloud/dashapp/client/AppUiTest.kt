package cloud.dashapp.client

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

// Long, because the first test also loads Compose and Skia while the runner still builds the Android app.
@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

private fun screen(
    id: String,
    text: String,
) = """{"schema":1,"id":"$id","root":{"type":"column","children":[{"type":"text","text":"$text","style":"title"},
       {"type":"link","text":"Open project","onClick":[{"type":"navigate","route":"project/1"}]}]}}"""

@OptIn(ExperimentalTestApi::class)
class AppUiTest {
    private fun portal(): FakePortal =
        FakePortal().apply {
            on("GET /api/session", SESSION)
            on("GET /api/o/acme/client/nav", NAV)
            on("GET /api/o/beta/client/nav", NAV)
            on("GET /api/o/acme/client/signals?wait=25", """{"cursor":"1","items":[]}""")
            on("GET /api/o/beta/client/signals?wait=25", """{"cursor":"1","items":[]}""")
            on("GET /api/o/acme/client/screens/dashboard", screen("dash", "Welcome to Acme"))
            on("GET /api/o/beta/client/screens/dashboard", screen("dash", "Welcome to Beta"))
            on("GET /api/o/acme/client/screens/payments", screen("pay", "Your invoices"))
            on("GET /api/o/acme/client/screens/project/1", screen("p1", "Website rebuild"))
        }

    @Test
    fun signsInThenBrowsesSwitchesOrganizationAndSignsOut() =
        runComposeUiTest {
            val portal = portal()
            val store = MemoryStore()
            val platform = FakePlatform(store, portal.engine)
            val model = AppModel(store, portal.engine, newState = { "STATE123" })
            setContent { App(platform, model) }
            waitForTag("signin:browser")
            onNodeWithTag("signin:browser").performClick()
            assertEquals(listOf("https://client.dashapp.cloud/api/client/app/handoff?state=STATE123"), platform.opened)

            DeepLinks.deliver("dashappclient://signed-in?token=tok&state=STATE123")
            waitForText("Welcome to Acme")
            waitForTag("nav:payments")
            onNodeWithText("2", useUnmergedTree = true).assertExists() // the unpaid invoices badge

            onNodeWithText("Open project").performClick()
            waitForText("Website rebuild")
            onNodeWithTag("back").performClick()
            waitForText("Welcome to Acme")

            onNodeWithTag("nav:payments").performClick()
            waitForText("Your invoices")

            onNodeWithTag("org").performClick()
            onNodeWithTag("org:beta").performClick()
            waitForText("Welcome to Beta")

            onNodeWithTag("account").performClick()
            onNodeWithTag("theme:Dark").performClick()
            assertEquals("Dark", store[SecureStore.THEME])
            onNodeWithTag("account").performClick()
            onNodeWithTag("signout").performClick()
            waitForTag("signin:browser")
            assertNull(store[SecureStore.TOKEN])
        }

    @Test
    fun anExpiredSessionAsksToSignInAgain() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", "{}", 401) }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "old"))
            setContent { App(FakePlatform(store, portal.engine)) }
            waitForText("Your sign-in has ended.")
        }

    @Test
    fun anAccountWithoutOrganizationsIsToldWhy() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", """{"user":{"email":"x@y.z"},"orgs":[]}""") }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            setContent { App(FakePlatform(store, portal.engine)) }
            waitForText("is not in an organization")
            onNodeWithText("Sign out").performClick()
            waitForTag("signin:browser")
        }

    @Test
    fun anUnreachableServerOffersToTryAgain() =
        runComposeUiTest {
            val portal = FakePortal().apply { on("GET /api/session", """{"error":"Down for maintenance."}""", 503) }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            setContent { App(FakePlatform(store, portal.engine)) }
            waitForText("Down for maintenance.")
            portal.on("GET /api/session", SESSION)
            portal.on("GET /api/o/acme/client/nav", NAV)
            portal.on("GET /api/o/acme/client/screens/dashboard", screen("dash", "Back again"))
            onNodeWithText("Try again").performClick()
            waitForText("Back again")
        }
}
