package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.SduiClient
import cloud.dashapp.sdui.compose.get
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Answers with [reply], or as a lost connection does. */
private class FakeClient(
    var reply: Reply = Reply(200),
    var fails: Exception? = null,
) : SduiClient {
    val asked = mutableListOf<String>()

    /** Runs while a call is on its way. */
    var meanwhile: () -> Unit = {}

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        asked += "$method $url"
        meanwhile()
        return fails?.let { throw it } ?: reply
    }

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply = request("UPLOAD", url, null)
}

private fun page(text: String) = buildJsonObject { put("title", text) }

private const val SCREENS = "/api/public/shop/fresh/me/screens"

/** A store of a phone that is full. */
private object FullStore : SecureStore {
    override fun get(key: String): String? = throw IllegalStateException("No room")

    override fun set(
        key: String,
        value: String?,
    ) = throw IllegalStateException("No room")
}

class ReachTest {
    @Test
    fun aCallWithoutAnAnswerMeansOfflineUntilTheNextAnswer() =
        runTest {
            val server = FakeClient(fails = IllegalStateException("No connection"))
            val reach = Reach(server)
            assertFalse(reach.offline.value)
            assertFailsWith<IllegalStateException> { reach.get("/api/x") }
            assertTrue(reach.offline.value)
            server.fails = null
            server.reply = Reply(503)
            assertEquals(503, reach.get("/api/x").status)
            assertFalse(reach.offline.value)

            server.fails = IllegalStateException("No connection")
            assertFailsWith<IllegalStateException> { reach.upload("/api/x", "a.jpg", ByteArray(1)) }
            assertTrue(reach.offline.value)
            server.fails = null
            reach.upload("/api/x", "a.jpg", ByteArray(1))
            assertFalse(reach.offline.value)

            // Leaving a page ends its call: that says nothing about the connection.
            server.fails = CancellationException("left")
            assertFailsWith<CancellationException> { reach.get("/api/x") }
            assertFalse(reach.offline.value)
        }
}

class LastSeenTest {
    private val server = FakeClient()
    private val store = MemoryStore()
    private val seen = LastSeen(server, store)
    private val lost = IllegalStateException("No connection")

    private suspend fun sees(
        route: String,
        text: String,
    ) {
        server.fails = null
        server.reply = Reply(200, page(text))
        seen.get("$SCREENS/$route")
    }

    private suspend fun offline(route: String): JsonElement? {
        server.fails = lost
        return runCatching { seen.get("$SCREENS/$route") }.getOrNull()?.body
    }

    @Test
    fun aScreenThatWasSeenOpensWithoutAConnection() =
        runTest {
            sees("orders", "One")
            sees("orders", "Two")
            assertEquals(page("Two"), offline("orders"))
            assertNull(offline("order/o1"))
            // The next start of the app has it too.
            assertEquals(page("Two"), LastSeen(server, store).get("$SCREENS/orders").body)
            server.fails = CancellationException("left")
            assertFailsWith<CancellationException> { seen.get("$SCREENS/orders") }
        }

    @Test
    fun onlyScreensAreKeptNeverWritesOrLists() =
        runTest {
            server.reply = Reply(200, page("Paid"))
            seen.request("POST", "$SCREENS/orders", null)
            seen.get("/api/public/shop/fresh/me/orders?page=1")
            assertNull(offline("orders"))
            assertFailsWith<IllegalStateException> { seen.get("/api/public/shop/fresh/me/orders?page=1") }
            assertNull(store["seen"])
        }

    @Test
    fun theOldestOnesGoAndABigOneIsNotKept() =
        runTest {
            repeat(LastSeen.MOST) { sees("order/$it", "Order $it") }
            sees("order/0", "Order 0") // seen again: the newest now
            sees("order/new", "New")
            assertEquals(page("Order 0"), offline("order/0"))
            assertEquals(page("New"), offline("order/new"))
            assertNull(offline("order/1"))
            assertEquals(page("Order 2"), offline("order/2"))
            assertNull(store["seen${LastSeen.MOST}"])

            sees("order/2", "x".repeat(LastSeen.LONGEST))
            assertNull(offline("order/2"))
        }

    @Test
    fun whatIsGoneOrClosedIsNotShownAgain() =
        runTest {
            sees("order/o1", "Order")
            server.reply = Reply(503)
            assertEquals(503, seen.get("$SCREENS/order/o1").status)
            assertEquals(page("Order"), offline("order/o1"))
            server.fails = null
            server.reply = Reply(404)
            seen.get("$SCREENS/order/o1")
            assertNull(offline("order/o1"))
        }

    @Test
    fun signingOutForgetsAllAlsoWhatIsOnItsWay() =
        runTest {
            sees("orders", "Mine")
            server.meanwhile = { seen.forget() }
            sees("orders", "Mine still")
            server.meanwhile = {}
            assertNull(offline("orders"))
            assertNull(store["seen"])
            assertNull(store["seen0"])
        }

    @Test
    fun aBrokenOrFullStoreNeverStopsAScreen() =
        runTest {
            val full = LastSeen(server, FullStore)
            server.reply = Reply(200, page("Hello"))
            assertEquals(page("Hello"), full.get("$SCREENS/home").body)
            full.forget()
            server.fails = lost
            assertFailsWith<IllegalStateException> { full.get("$SCREENS/home") }
            store["seen"] = "no list"
            assertNull(offline("home"))
            store["seen"] = """[{"url":"$SCREENS/home","place":0}]"""
            store["seen0"] = "{"
            assertNull(offline("home"))
        }
}

class FreshTest {
    private fun kept(screen: String) = Fresh.kept(SduiJson.parseToJsonElement(screen))

    private fun refresh(root: String) = (kept("""{"id":"x","root":$root}""") as Map<*, *>)["refresh"]

    @Test
    fun aScreenToLookAtLoadsItselfAgain() {
        assertEquals(JsonPrimitive(Fresh.SECONDS), refresh("""{"type":"text","text":"On its way"}"""))
        assertEquals(JsonPrimitive(Fresh.SECONDS), refresh("""{"type":"tabs","bind":"tab","children":[{"type":"button","label":"Pay"}]}"""))
        assertEquals(JsonPrimitive(5), (kept("""{"id":"x","refresh":5,"root":{"type":"textField","bind":"q"}}""") as Map<*, *>)["refresh"])
        assertEquals(JsonPrimitive("no screen"), Fresh.kept(JsonPrimitive("no screen")))
    }

    @Test
    fun aScreenWhereSomebodyTypesOrChoosesStaysAsItIs() {
        assertNull(refresh("""{"type":"column","children":[{"type":"card","children":[{"type":"textField","bind":"form.name"}]}]}"""))
        assertNull(refresh("""{"type":"tabs","bind":"tab","children":[{"type":"select","bind":"size"}]}"""))
        assertNull(refresh("""{"type":"chat","source":{"url":"/api/x"},"send":{"url":"/api/x","bind":"draft"}}"""))
        assertNull(refresh("""{"type":"capture"}"""))
        assertNull(refresh("""{"type":"list","search":{"bind":"q"}}"""))
    }

    @Test
    fun onlyScreensThatOpenedAreChanged() =
        runTest {
            val server = FakeClient(Reply(200, page("Orders")))
            val fresh = Fresh(server)
            assertEquals(JsonPrimitive(Fresh.SECONDS), (fresh.get("$SCREENS/orders").body as Map<*, *>)["refresh"])
            assertEquals(page("Orders"), fresh.get("/api/public/shop/fresh/me/orders").body)
            assertEquals(page("Orders"), fresh.request("POST", "$SCREENS/orders", null).body)
            server.reply = Reply(404, page("Gone"))
            assertEquals(page("Gone"), fresh.get("$SCREENS/orders").body)
        }
}

class OfflineModelTest {
    private val portal =
        FakePortal().apply {
            on("GET $SCREENS/orders", screen("orders", "Order 7"))
            on("POST /api/public/customers/fresh/me/logout", """{"ok":true}""")
        }

    private suspend fun open(
        kind: Kind,
        store: SecureStore,
    ) = AppModel(FakePlatform(kind, store, portal.engine, org = "fresh")).also { it.start() }

    @Test
    fun aCustomerStillSeesAnOrderOfflineUntilTheySignOut() =
        runTest {
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = open(Kind.Shop, store)
            val shown = m.client.get("$SCREENS/orders")
            portal.offline = true
            assertEquals(shown, m.client.get("$SCREENS/orders"))
            assertTrue(m.offline.value)

            m.signOut()
            assertNull(store["seen"])
            assertFailsWith<IllegalStateException> { m.client.get("$SCREENS/orders") }
        }

    @Test
    fun aSessionThatEndedLeavesNothingBehind() =
        runTest {
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = open(Kind.Shop, store)
            m.client.get("$SCREENS/orders")
            assertTrue(store["seen"] != null)
            portal.on("GET $SCREENS/orders", """{"error":"Sign in again."}""", 401)
            m.client.get("$SCREENS/orders")
            assertEquals(Phase.SignedOut(Word.SignInEnded.en), m.phase.value)
            assertNull(store["seen"])

            store["seen"] = "left over"
            open(Kind.Shop, store)
            assertNull(store["seen"])
        }

    @Test
    fun theStaffsScreensAreNeverKept() =
        runTest {
            portal.on("GET /api/session", SESSION)
            portal.on("GET /api/o/fresh/laundry/screens/home", screen("home", "Today"))
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            val m = open(Kind.LaundryTeam, store)
            assertTrue(m.client.get("/api/o/fresh/laundry/screens/home").ok)
            assertNull(store["seen"])
            portal.offline = true
            assertFailsWith<IllegalStateException> { m.client.get("/api/o/fresh/laundry/screens/home") }
            assertTrue(m.offline.value)
        }
}
