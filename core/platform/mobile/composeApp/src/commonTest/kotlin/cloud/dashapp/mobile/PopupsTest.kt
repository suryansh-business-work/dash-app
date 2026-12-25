package cloud.dashapp.mobile

import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val VISITOR = "GET /api/public/customers/fresh/me/visitor"
private const val LIST = "GET /api/p/fresh/popups?platform=android&visitor=v1"
private const val EVENTS = "POST /api/p/fresh/popups/p1/events"

class PopupsTest {
    private val portal =
        FakePortal().apply {
            on(VISITOR, """{"visitor":"v1"}""")
            on(
                LIST,
                """{"popup":{"id":"p1","kind":"popup","title":"Sale","body":null,"image":"/api/p/fresh/popups/p1/image",
                    "ctaLabel":null,"ctaUrl":"","linkUrl":"https://acme.in"},"messages":[]}""",
            )
            on(EVENTS, """{"ok":true}""")
        }
    private val api = Api(portal.engine, Brand(Kind.Shop, "Fresh", org = "fresh"), MemoryStore(mapOf(SecureStore.SESSION to KEY)), {})
    private val popups = Popups(api, "android")

    private fun told() = portal.seen.indices.filter { portal.log[it] == EVENTS }.map { portal.bodyOf(it) }

    @Test
    fun aPopupShowsAndClosingItIsTold() =
        runTest {
            popups.look("fresh")
            val one = popups.popup.value ?: error("no pop-up")
            assertEquals("Sale" to "https://acme.in", one.title to one.target)
            assertEquals("https://marketing.dashapp.cloud/api/p/fresh/popups/p1/image", popups.picture(one))
            assertNull(popups.picture(one.copy(image = "https://evil.test/x.png")))
            assertNull(popups.picture(one.copy(image = null)))
            // Marketing never gets the customer's sign-in.
            assertNull(portal.last(LIST).headers["x-customer-session"])
            assertEquals(KEY, portal.last(VISITOR).headers["x-customer-session"])

            popups.close("fresh")
            assertNull(popups.popup.value)
            assertEquals(listOf("view", "close").map { """{"visitor":"v1","kind":"$it","platform":"android"}""" }, told())
            popups.close("fresh")
            assertEquals(2, told().size)
        }

    @Test
    fun itsButtonCountsAsAClickAndClosesIt() =
        runTest {
            popups.look("fresh")
            portal.offline = true
            popups.press("fresh")
            assertNull(popups.popup.value)
            assertEquals(listOf("view", "click", "close"), told().map { it.substringAfter("\"kind\":\"").substringBefore('"') })
        }

    @Test
    fun withoutAnAnswerThereIsNoPopup() =
        runTest {
            portal.on(LIST, """{"popup":null,"messages":[]}""")
            popups.look("fresh")
            portal.on(LIST, """{"popup":{"title":"No id"}}""")
            popups.look("fresh")
            portal.on(LIST, "{}", 429)
            popups.look("fresh")
            portal.on(VISITOR, "{}", 404)
            popups.look("fresh")
            portal.offline = true
            popups.look("fresh")
            assertNull(popups.popup.value)
            assertTrue(told().isEmpty())
        }
}
