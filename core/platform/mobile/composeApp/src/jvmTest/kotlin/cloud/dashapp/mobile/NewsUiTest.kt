package cloud.dashapp.mobile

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
import kotlin.test.assertTrue

private const val HOME = "GET /api/public/shop/fresh/me/screens/home"

/** What the app does by itself around a customer's screens: links, no connection, pop-ups and reports. */
@OptIn(ExperimentalTestApi::class)
class NewsUiTest {
    private val portal =
        FakePortal().apply {
            on(HOME, screen("home", "Hello Meera"))
            on("GET /api/public/shop/fresh/me/screens/order/o1", screen("o1", "Order 7"))
        }
    private val brand = Brand(Kind.Shop, "Fresh", org = "fresh", code = "abc", scheme = "dashapp-fresh-abc")
    private val platform = FakePlatform(brand, MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh")), portal.engine)
    private val model = AppModel(platform)

    private fun ComposeUiTest.shows(text: String) =
        waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

    private fun ComposeUiTest.waits(
        tag: String,
        there: Boolean,
    ) = waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() == there }

    @Test
    fun aLinkOpensAPageAndItStillOpensWithoutAConnection() =
        runComposeUiTest {
            setContent { App(platform, model) }
            shows("Hello Meera")
            runOnIdle { model.linkOpened("dashapp-fresh-abc://order/o1") }
            shows("Order 7")
            assertEquals(0, onAllNodesWithTag("offline").fetchSemanticsNodes().size)

            portal.offline = true
            onNodeWithTag("back").performClick()
            waits("offline", true)
            shows("Hello Meera")
            onNodeWithText("Open order").performClick()
            shows("Order 7")

            portal.offline = false
            onNodeWithTag("refresh").performClick()
            waits("offline", false)
            shows("Order 7")
        }

    @Test
    fun aPopupLeadsToAPageAndDoesNotComeBack() =
        runComposeUiTest {
            val events = "POST /api/p/fresh/popups/p1/events"
            portal.on("GET /api/public/customers/fresh/me/visitor", """{"visitor":"v1"}""")
            portal.on(
                "GET /api/p/fresh/popups?platform=android&visitor=v1",
                """{"popup":{"id":"p1","title":"Two for one","body":"Only today","ctaLabel":"See it",
                    "ctaUrl":"dashapp-fresh-abc://order/o1"}}""",
            )
            portal.on(events, """{"ok":true}""")
            setContent { App(platform, model) }
            shows("Two for one")
            shows("Only today")
            onNodeWithTag("popup:open").performClick()
            shows("Order 7")
            waits("popup:open", false)
            waitUntil(timeoutMillis = 30_000) { portal.log.count { it == events } == 3 }
        }

    @Test
    fun aFailedStepCanBeReported() =
        runComposeUiTest {
            portal.on(
                HOME,
                """{"schema":1,"id":"home","root":{"type":"column","children":[{"type":"button","label":"Pay now",
                   "onClick":[{"type":"request","method":"POST","url":"/api/public/shop/fresh/me/pay"}]}]}}""",
            )
            portal.on("POST /api/public/shop/fresh/me/pay", """{"error":"It did not work."}""", 500)
            portal.on("POST /api/public/mobile/fresh/apps/abc/crashes", "", 202)
            setContent { App(platform, model) }
            shows("Pay now")
            onNodeWithText("Pay now").performClick()
            shows("It did not work.")
            onNodeWithText("Report this problem").performClick()
            shows("Thank you. The problem was reported.")
            assertTrue(portal.log.any { it.endsWith("/apps/abc/crashes") })
        }
}
