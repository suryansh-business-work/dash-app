package cloud.dashapp.mobile

import cloud.dashapp.sdui.compose.get
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class CrashesTest {
    private val brand = Brand(Kind.Food, "Casa", org = "casa", code = "abc", version = "1.4.0")
    private val told = "POST /api/public/mobile/casa/apps/abc/crashes"

    /** What is kept, as [Crashes.send] hands it over; the server is busy, so it stays. */
    private suspend fun kept(crashes: Crashes): List<Broken> {
        var all = emptyList<Broken>()
        crashes.send {
            all = it
            429
        }
        return all
    }

    @Test
    fun aCrashIsSentAtTheNextStartAndOnce() =
        runTest {
            val portal = FakePortal().apply { on(told, "", 202) }
            val store = MemoryStore(mapOf(SecureStore.DEVICE to "d1"))
            val phone = FakePlatform(brand, store, portal.engine)
            val before = AppModel(phone)
            before.navigate("orders/o-17?q=asha")
            assertNotNull(phone.told)(IllegalStateException("No route"))
            assertTrue(portal.seen.isEmpty())

            val m = AppModel(phone)
            portal.offline = true
            m.tellCrashes()
            assertNotNull(store[Crashes.KEY])
            portal.offline = false
            m.tellCrashes()
            assertNull(store[Crashes.KEY])
            val body = portal.bodyOf(portal.seen.lastIndex)
            assertTrue(
                body.startsWith(
                    """{"device":"d1","platform":"android","version":"1.4.0","model":"Pixel 8","os":"Android 15",""" +
                        """"errors":[{"name":"IllegalStateException","message":"No route","stack":"at """,
                ),
                body,
            )
            assertTrue(""""screen":"orders/:id","fatal":true""" in body, body)
            val asked = portal.seen.size
            m.tellCrashes()
            assertEquals(asked, portal.seen.size)
        }

    @Test
    fun anAppMadeByHandTellsNobody() =
        runTest {
            val portal = FakePortal()
            val phone = FakePlatform(brand.copy(code = ""), MemoryStore(), portal.engine)
            val m = AppModel(phone)
            assertNotNull(phone.told)(IllegalStateException("No route"))
            m.tellCrashes()
            assertTrue(portal.seen.isEmpty())
        }

    @Test
    fun nothingSomebodyTypedIsKept() {
        fun said(text: String) = Clean.message(IllegalStateException(text))
        assertEquals("No [value] of [value]", said("No \"Asha Rao\" of 'Pune'\nAsha"))
        assertEquals("Ask [address] at [address] or #", said("Ask asha@x.test at https://x.test/a?b=c or +91 98765 43210"))
        assertEquals("Key [token], code #", said("Key ${"k".repeat(48)}, code 123456"))
        assertEquals("Index 3 out of bounds", said("Index 3 out of bounds"))
        assertEquals("", Clean.message(IllegalArgumentException("Asha Rao")))
        assertEquals("The server answered 503.", Clean.message(ApiException(503, "Asha Rao is busy")))
        assertEquals("orders/:id/pay", Clean.route("/orders/o-17/pay?q=asha"))
        assertEquals("settings", Clean.route(AppModel.SETTINGS))

        val stack = Clean.stack(IllegalStateException("one\nat home asha\nCaused by: Asha", RuntimeException("Asha Rao")))
        assertFalse("Asha" in stack || "at home" in stack, stack)
        assertTrue(stack.lines().all { it.startsWith("at ") || it.startsWith("Caused by: ") || it.startsWith("... ") }, stack)
        assertTrue("Caused by: " in stack && "CrashesTest" in stack, stack)
    }

    @Test
    fun theFirstFewAreKeptAndCounted() =
        runTest {
            val store = MemoryStore()
            val crashes = Crashes(store)
            repeat(3) { crashes.screenFailed("orders", "The server answered 500.") }
            for (route in listOf("a", "b", "c", "d", "e")) crashes.screenFailed(route, "The server answered 500.")
            assertEquals(listOf("orders", "a", "b", "c", "d"), kept(crashes).map { it.screen })
            assertEquals(3, kept(crashes).first().times)
            // A crash takes the place of screens that did not open.
            crashes.crashed(IllegalStateException("x"), "home")
            assertEquals(listOf("home"), kept(crashes).map { it.screen })

            // What broke while the call was on its way stays; what the server will never take goes.
            crashes.send {
                crashes.screenFailed("late", "The server answered 500.")
                404
            }
            assertEquals(listOf("late"), kept(crashes).map { it.screen })
            crashes.send { 503 }
            assertEquals(1, kept(crashes).size)
            store[Crashes.KEY] = "not a list"
            assertTrue(kept(crashes).isEmpty())
        }

    @Test
    fun screensThatDoNotOpenAreKept() =
        runTest {
            val portal = FakePortal()
            val crashes = Crashes(MemoryStore())
            val api = Api(portal.engine, brand, MemoryStore(), onUnauthorized = {})
            val client = crashes.watching(api)
            val screens = "/api/public/dine/casa/me/screens"
            portal.on("GET $screens/home", screen("home", "Menu"))
            portal.on("GET $screens/cart", """{"error":"Broken"}""", 500)
            portal.on("GET $screens/orders/o-17?q=asha", "<html>")
            portal.on("GET $screens/secret", """{"error":"No"}""", 403)
            portal.on("GET /api/public/dine/casa/me/orders", "{}", 500)
            for (path in listOf("home", "cart", "orders/o-17?q=asha", "secret")) client.get("$screens/$path")
            client.get("/api/public/dine/casa/me/orders")
            assertEquals(
                listOf("cart" to "The server answered 500.", "orders/:id" to "This page could not be read."),
                kept(crashes).map { it.screen to it.message },
            )
            assertTrue(kept(crashes).none { it.fatal })
        }
}
