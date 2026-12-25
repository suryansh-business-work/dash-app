package cloud.dashapp.mobile

import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

private val ACME = Brand(Kind.Shop, "Acme", org = "acme", scheme = "dashapp-acme-x1", linkHost = "shop.acme.in")

class LinksTest {
    private fun route(url: String) = Links.route(url, ACME)

    @Test
    fun aLinkNamesAPageOfTheApp() {
        assertEquals("orders", route("dashapp-acme-x1://orders"))
        assertEquals("order/o1", route(" DASHAPP-acme-x1:///order/o1/ "))
        assertEquals("home", route("dashapp-acme-x1://"))
        assertEquals("order/o1", route("https://shop.acme.in/app/order/o1"))
        assertEquals("order/o1", route("https://Shop.Acme.in/app/order/o1?utm_source=mail#top"))
        assertEquals("home", route("https://shop.acme.in/app"))
    }

    @Test
    fun otherAddressesAreNoLinksOfTheApp() {
        assertNull(route("orders"))
        assertNull(route("dashapp://orders"))
        assertNull(route("http://shop.acme.in/app/orders"))
        assertNull(route("https://shop.acme.in/orders"))
        assertNull(route("https://shop.acme.in/apple"))
        assertNull(route("https://shop.acme.in.evil.test/app/orders"))
        assertNull(route("https://me@shop.acme.in/app/orders"))
        assertNull(route("https://evil.test/app/orders"))
        assertNull(Links.route("https:///app/orders", ACME.copy(linkHost = "")))
        assertNull(Links.route("://orders", ACME.copy(scheme = "")))
    }

    @Test
    fun aLinkOpensNothingButAPlainPage() {
        val odd = listOf("app:settings", "a/../b", "a//b", "a%2Fb", "a b", "https://evil.test", "javascript:alert(1)", "order.o1")
        for (bad in odd + "a/b/c/d/e/f/g/h/i" + "x".repeat(201)) {
            assertNull(route("dashapp-acme-x1://$bad"), bad)
            assertNull(route("https://shop.acme.in/app/$bad"), bad)
        }
    }

    @Test
    fun aLinkOfTheBusinessOpensHereOrInTheBrowser() {
        val went = mutableListOf<String>()
        for (url in listOf("dashapp-acme-x1://offers", "https://acme.in/sale", "http://acme.in", "mailto:x@acme.in")) {
            Links.follow(url, ACME, { went += "page $it" }, { went += "web $it" })
        }
        assertEquals(listOf("page offers", "web https://acme.in/sale"), went)
    }

    @Test
    fun aLinkWaitsForTheSignInAndNeverSignsAnybodyIn() =
        runTest {
            val portal = FakePortal()
            val store = MemoryStore()
            val m = AppModel(FakePlatform(ACME, store, portal.engine))
            m.linkOpened("dashapp-acme-x1://order/o1")
            m.start()
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertEquals(listOf("home"), m.routes.value)
            assertTrue(portal.seen.isEmpty())

            portal.on("POST /api/public/customers/acme/code", """{"sent":true}""")
            portal.on("POST /api/public/customers/acme/verify", """{"session":"$KEY"}""")
            m.customer.requestCode("acme", "9876543210")
            m.customer.verify("111111")
            assertIs<Phase.Ready>(m.phase.value)
            assertEquals(listOf("home", "order/o1"), m.routes.value)

            m.linkOpened("https://shop.acme.in/app/orders")
            assertEquals(listOf("orders"), m.routes.value)
            m.linkOpened("https://evil.test/app/profile")
            assertEquals(listOf("orders"), m.routes.value)
        }

    @Test
    fun aLinkOpensForSomebodyWhoIsSignedInAlready() =
        runTest {
            val portal = FakePortal().apply { on("GET /api/session", SESSION) }
            val team = ACME.copy(kind = Kind.LaundryTeam, org = "")
            val m = AppModel(FakePlatform(team, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal.engine))
            m.linkOpened("dashapp-acme-x1://order/o1")
            m.start()
            assertEquals(listOf("home", "order/o1"), m.routes.value)
            m.selectOrg("sparkle")
            assertEquals(listOf("home"), m.routes.value)
        }
}
