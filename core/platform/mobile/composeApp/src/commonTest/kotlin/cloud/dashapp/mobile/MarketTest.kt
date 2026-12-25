package cloud.dashapp.mobile

import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

const val CASA =
    """{"id":"b1","org":"casa","name":"Casa","city":"Lucknow","cuisines":["Italian","Pizza"],"open":true,"forTwoText":"₹600",
        "photo":"f1","km":null}"""
const val DOSA = """{"id":"b2","org":"dosa","name":"Dosa House","address":"2 Lake Road","open":false,"forTwoText":null,"photo":""}"""
const val MARKET = "GET /api/public/dine-market?q=&city="
private const val CUSTOMERS = "/api/public/customers"
private val OTHER_KEY = "d".repeat(48)

/** Casa takes codes, and Dosa House takes who comes from Casa. */
fun marketPortal() =
    FakePortal().apply {
        on(MARKET, """{"restaurants":[$CASA,$DOSA]}""")
        on("POST $CUSTOMERS/casa/code", """{"sent":true}""")
        on("POST $CUSTOMERS/casa/verify", """{"session":"$KEY"}""")
        on("POST $CUSTOMERS/dosa/hop", """{"session":"$OTHER_KEY"}""")
    }

class MarketTest {
    private val store = MemoryStore()
    private val portal = marketPortal()

    private fun app() = AppModel(FakePlatform(Kind.Food, store, portal.engine))

    private suspend fun AppModel.found(name: String): Restaurant {
        market!!.look("", "")
        return market.shelf.value.found!!.first { it.name == name }
    }

    /** Somebody who signed in at Casa with a code. */
    private suspend fun atCasa(): AppModel =
        app().apply {
            start()
            market!!.choose(found("Casa"))
            customer.requestCode("", "9876543210")
            customer.verify("123456")
        }

    private fun AppModel.org() = (phase.value as? Phase.Ready)?.org

    @Test
    fun onlyTheFoodAppOfNoBusinessHasManyRestaurants() {
        assertNotNull(app().market)
        assertNull(AppModel(FakePlatform(Kind.Food, store, portal.engine, org = "casa")).market)
        assertNull(AppModel(FakePlatform(Kind.Salon, store, portal.engine)).market)
    }

    @Test
    fun restaurantsAreFoundAndSayWhatTheyAre() =
        runTest {
            val m = app()
            m.start()
            assertEquals(Phase.Market, m.phase.value)
            val casa = m.found("Casa")
            assertEquals(listOf("Italian, Pizza", "Lucknow", "₹600 for two"), casa.about)
            assertEquals("/api/public/dine/casa/photo/f1", casa.picture)
            assertEquals(listOf("2 Lake Road"), m.found("Dosa House").about)
            assertNull(m.found("Dosa House").picture)

            portal.on("GET /api/public/dine-market?q=masala%20dosa&city=Pune", """{"restaurants":[]}""")
            m.market!!.look(" masala dosa", "Pune ")
            assertEquals(emptyList(), m.market.shelf.value.found)
            // The city stays for the next time.
            assertEquals("Pune", app().market!!.shelf.value.city)
        }

    @Test
    fun aListThatDoesNotComeSaysWhyAndKeepsTheOneShown() =
        runTest {
            val market = app().market!!
            market.look("", "")
            portal.on(MARKET, """{"error":"Too many requests."}""", 429)
            market.look("", "")
            assertEquals("Too many requests." to 2, market.shelf.value.let { it.problem to it.found?.size })
            portal.offline = true
            market.look("", "")
            assertEquals(CustomerSignIn.UNREACHABLE, market.shelf.value.problem)
        }

    @Test
    fun theFirstRestaurantAsksForACodeAndOpensItsMenu() =
        runTest {
            val m = app()
            m.start()
            m.market!!.choose(m.found("Casa"))
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertFalse(m.customer.asksForOrg)
            assertEquals(CustomerStep.Phone("casa"), m.customer.step.value)
            // Back to the page of restaurants, and here again.
            assertTrue(m.back())
            assertEquals(Phase.Market, m.phase.value)
            assertFalse(m.back()) // nothing is open behind it
            m.market.choose(m.found("Casa"))
            m.customer.requestCode("typed elsewhere", "9876543210")
            m.customer.verify("123456")
            assertEquals("casa", m.org())
            assertEquals(listOf("home", "menu/b1"), m.routes.value)
            assertTrue("\"app\":\"food-market\"" in portal.bodyOf(portal.log.indexOf("POST $CUSTOMERS/casa/verify")))
        }

    @Test
    fun anotherRestaurantTakesNoCodeAndGoingBackNoCall() =
        runTest {
            val m = atCasa()
            m.openMarket()
            assertTrue(m.hasRestaurant)
            m.market!!.choose(m.found("Dosa House"))
            assertEquals("dosa" to listOf("home", "menu/b2"), m.org() to m.routes.value)
            assertEquals(OTHER_KEY, store[SecureStore.SESSION])
            val hop = portal.last("POST $CUSTOMERS/dosa/hop")
            assertEquals(KEY, hop.headers["x-customer-session"])
            assertTrue("\"from\":\"casa\"" in portal.bodyOf(portal.seen.indexOf(hop)))

            m.openMarket()
            val casa = m.found("Casa")
            val calls = portal.log.size
            m.market.choose(casa)
            assertEquals(calls, portal.log.size)
            assertEquals("casa" to KEY, m.org() to store[SecureStore.SESSION])
            // Back leaves the page of restaurants for the one that is open.
            m.openMarket()
            assertTrue(m.back())
            assertEquals("casa" to listOf("home", "menu/b1"), m.org() to m.routes.value)
            // The next start opens the last one.
            val again = app()
            again.start()
            assertEquals("casa", again.org())
        }

    @Test
    fun whoIsACustomerThereAlreadyGetsACodeAtOnce() =
        runTest {
            portal.on("POST $CUSTOMERS/dosa/hop", """{"error":"Invalid","fields":{"code":"You are a customer here already."}}""", 422)
            portal.on("POST $CUSTOMERS/dosa/code", """{"sent":true}""")
            portal.on("POST $CUSTOMERS/dosa/verify", """{"session":"$OTHER_KEY"}""")
            val m = atCasa()
            m.openMarket()
            m.market!!.choose(m.found("Dosa House"))
            assertEquals(CustomerStep.Code("dosa", "9876543210"), m.customer.step.value)
            m.customer.verify("222222")
            assertEquals("dosa", m.org())
            // Casa is still open to them.
            m.market.choose(m.found("Casa"))
            assertEquals("casa" to KEY, m.org() to store[SecureStore.SESSION])
        }

    @Test
    fun aHopThatFailsStaysOnThePage() =
        runTest {
            val m = atCasa()
            m.openMarket()
            portal.on("POST $CUSTOMERS/dosa/hop", """{"error":"This business is not open."}""", 404)
            val dosa = m.found("Dosa House")
            m.market!!.choose(dosa)
            assertEquals(Phase.Market, m.phase.value)
            assertEquals("This business is not open." to null, m.market.shelf.value.let { it.problem to it.opening })
            portal.offline = true
            m.market.choose(dosa)
            assertEquals(CustomerSignIn.UNREACHABLE, m.market.shelf.value.problem)
            portal.offline = false
            // The sign-in that would have opened it is over: a code is asked.
            portal.on("POST $CUSTOMERS/dosa/hop", "{}", 401)
            portal.on("POST $CUSTOMERS/dosa/code", """{"error":"Too many codes. Try again in an hour."}""", 429)
            m.market.choose(dosa)
            assertEquals(CustomerStep.Phone("dosa", "9876543210", "Too many codes. Try again in an hour."), m.customer.step.value)
            assertNull(store[SecureStore.SESSION])
        }

    @Test
    fun anEndedSignInAsksOnlyWhereItEnded() =
        runTest {
            val m = atCasa()
            m.openMarket()
            m.market!!.choose(m.found("Dosa House"))
            portal.on("GET /api/public/dine/dosa/me/screens/home", "{}", 401)
            m.client.request("GET", "/api/public/dine/dosa/me/screens/home", null)
            assertEquals(Phase.SignedOut(Word.SignInEnded.en), m.phase.value)
            assertEquals(CustomerStep.Phone("dosa", problem = Word.SignInEnded.en), m.customer.step.value)
            assertFalse(m.customer.asksForOrg)
            m.back()
            // A late answer for the one before changes nothing here.
            m.client.request("GET", "/api/public/dine/dosa/me/screens/home", null)
            assertEquals(Phase.Market, m.phase.value)
            m.market.choose(m.found("Casa"))
            assertEquals("casa", m.org())
        }

    @Test
    fun theCodeOfABusinessStillWorks() =
        runTest {
            val m = app()
            m.start()
            m.market!!.byCode()
            assertTrue(m.customer.asksForOrg)
            m.customer.requestCode("Casa", "9876543210")
            m.customer.verify("123456")
            assertEquals("casa" to listOf("home"), m.org() to m.routes.value)
        }

    @Test
    fun signingOutEndsEverySession() =
        runTest {
            portal.on("POST $CUSTOMERS/casa/me/logout", "{}")
            portal.on("POST $CUSTOMERS/dosa/me/logout", "{}")
            val m = atCasa()
            m.openMarket()
            m.market!!.choose(m.found("Dosa House"))
            m.signOut()
            assertEquals(Phase.Market, m.phase.value)
            assertEquals(KEY, portal.last("POST $CUSTOMERS/casa/me/logout").headers["x-customer-session"])
            assertEquals(OTHER_KEY, portal.last("POST $CUSTOMERS/dosa/me/logout").headers["x-customer-session"])
            m.market.choose(m.found("Casa"))
            assertEquals(CustomerStep.Phone("casa"), m.customer.step.value)
        }
}
