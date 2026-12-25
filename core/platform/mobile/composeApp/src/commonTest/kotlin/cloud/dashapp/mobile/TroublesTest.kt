package cloud.dashapp.mobile

import cloud.dashapp.sdui.compose.get
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val PAY = "/api/public/shop/fresh/me/orders/7f3a/pay"
private const val REPORT = "POST /api/public/mobile/fresh/apps/abc/crashes"

class TroublesTest {
    private val portal = FakePortal().apply { on("GET /api/public/shop/fresh/me/x", "{}", 500) }

    private suspend fun model(code: String): AppModel {
        val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
        return AppModel(FakePlatform(Brand(Kind.Shop, "Fresh", org = "fresh", code = code), store, portal.engine)).also { it.start() }
    }

    @Test
    fun aStepTheServerBrokeDownOnCanBeReportedOnce() =
        runTest {
            val m = model("abc")
            portal.on("POST $PAY", """{"error":"Something went wrong."}""", 503)
            m.client.request("POST", PAY, null)
            val trouble = m.trouble() ?: error("nothing to report")
            assertEquals(Trouble("POST", "public/shop/fresh/me/orders/:id/pay", 503), trouble)
            assertNull(m.trouble())

            portal.on(REPORT, "", 202)
            assertEquals("Thank you. The problem was reported.", m.report(trouble))
            val sent = portal.bodyOf(portal.log.lastIndexOf(REPORT))
            val said = listOf("\"ActionFailed\"", "\"The server answered 503 to POST public/shop/fresh/me/orders/:id/pay.\"", "\"screen\":\"home\"")
            said.forEach { assertTrue(it in sent, sent) }

            portal.on(REPORT, "", 429)
            assertEquals("The report could not be sent. Try again later.", m.report(trouble))
            portal.offline = true
            assertEquals("The report could not be sent. Try again later.", m.report(trouble))
        }

    @Test
    fun whatThePersonCanMendIsNoTrouble() =
        runTest {
            val m = model("abc")
            portal.on("POST $PAY", "{}", 500)
            m.client.upload(PAY, "a.jpg", ByteArray(1))
            portal.on("POST $PAY", """{"error":"Choose a time."}""", 422)
            m.client.request("POST", PAY, null)
            assertNull(m.trouble())
            m.client.get("/api/public/shop/fresh/me/x")
            assertNull(m.trouble())
        }

    @Test
    fun anAppMadeByHandHasNobodyToTell() =
        runTest {
            val m = model("")
            portal.on("POST $PAY", "{}", 500)
            m.client.upload(PAY, "a.jpg", ByteArray(1))
            assertNull(m.trouble())
        }
}
