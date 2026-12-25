package cloud.dashapp.mobile

import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val ARRIVE = "/api/o/fresh/fleet/ride/stops/s1/arrive"
private const val DONE = "/api/o/fresh/fleet/ride/stops/s1"

class RidingTest {
    private val portal = FakePortal()
    private val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
    private val platform = FakePlatform(Kind.Rider, store, portal.engine)
    private val model = AppModel(platform)
    private val outbox = model.client as Outbox
    private val proof = buildJsonObject { put("code", JsonPrimitive("1234")) }

    @Test
    fun stepsAtAStopWaitForTheConnectionAndGoInOrder() =
        runTest {
            portal.offline = true
            assertEquals(202, outbox.request("POST", ARRIVE, null).status)
            portal.offline = false
            portal.on("POST $ARRIVE", "{}", 503)
            // The first still waits, so the second does not overtake it.
            assertEquals(202, outbox.request("POST", DONE, proof).status)
            assertEquals(2, outbox.size)
            assertFalse("POST $DONE" in portal.log)

            portal.on("POST $ARRIVE", "{}")
            portal.on("POST $DONE", """{"error":"This job is over."}""", 409)
            // A new app of the same phone finds what waits.
            AppModel(platform).riding!!.round("fresh")
            assertEquals(listOf("POST $ARRIVE", "POST $DONE"), portal.log.filter { it.startsWith("POST") }.takeLast(2))
            assertTrue(portal.seen.any { """{"code":"1234"}""" in portal.bodyOf(portal.seen.indexOf(it)) })
            assertEquals(0, outbox.size) // a refusal is an answer too
            assertNull(store[SecureStore.QUEUE])
            assertEquals(409, outbox.request("POST", DONE, proof).status)
        }

    @Test
    fun aPictureWaitsTooAndTheStepNamesTheFileItBecame() =
        runTest {
            val files = "/api/o/fresh/files?module=stops&field=photo"
            portal.offline = true
            val kept = outbox.upload(files, "photo.jpg", byteArrayOf(1, 2))
            assertTrue(kept.ok)
            val step = buildJsonObject { put("photo", kept.body!!) }
            outbox.request("POST", DONE, step)
            assertEquals(2, outbox.size)
            portal.offline = false
            portal.on("POST $files", """{"id":"f1","name":"photo.jpg"}""", 201)
            portal.on("POST $DONE", "{}")
            outbox.flush()
            assertEquals(0, outbox.size)
            val sent = """{"photo":{"id":"f1","name":"photo.jpg"}}"""
            assertEquals(sent, portal.bodyOf(portal.seen.lastIndex))
            // The picture arrived while the step was still on the screen.
            assertEquals(200, outbox.request("POST", DONE, step).status)
            assertEquals(sent, portal.bodyOf(portal.seen.lastIndex))
            // With a connection it goes at once; one the server refuses is not named by a mark.
            assertEquals(201, outbox.upload(files, "photo.jpg", byteArrayOf(1)).status)
            portal.offline = true
            val refused = outbox.upload(files, "photo.jpg", byteArrayOf(3))
            outbox.request("POST", DONE, buildJsonObject { put("photo", refused.body!!) })
            portal.offline = false
            portal.on("POST $files", """{"error":"Too big."}""", 413)
            outbox.flush()
            assertEquals("""{"photo":null}""", portal.bodyOf(portal.seen.lastIndex))
        }

    @Test
    fun theTabsAreInTheRidersLanguage() {
        assertEquals(listOf("आज", "काम", "कमाई"), Kind.Rider.tabs.map { it.label("hi-IN") })
        assertEquals(listOf("Today", "Jobs", "Earnings"), Kind.Rider.tabs.map { it.label("en-IN") })
        assertEquals("Today", Kind.Salon.tabs.first().let { Tab("home", "Today", it.glyph).label("hi-IN") })
    }

    @Test
    fun otherWorkIsNeverKept() =
        runTest {
            portal.on("POST /api/o/fresh/fleet/ride/duty", "{}")
            assertEquals(200, outbox.request("POST", "/api/o/fresh/fleet/ride/duty", null).status)
            assertEquals(404, outbox.request("GET", DONE, null).status)
            assertEquals(0, outbox.size)
            val other = AppModel(FakePlatform(Kind.Employee, store, portal.engine))
            assertNull(other.riding)
            assertFalse(other.client is Outbox)
        }

    @Test
    fun aRiderOnDutySaysWhereTheyAre() =
        runTest {
            val riding = model.riding!!
            val place = "POST /api/o/fresh/fleet/ride/place"
            platform.place = Place(26.85, 80.95, 12.0)
            portal.on(place, "{}")
            portal.on("GET /api/o/fresh/fleet/ride", """{"rider":null}""")
            assertFalse(riding.round("fresh"))
            portal.on("GET /api/o/fresh/fleet/ride", """{"rider":{"duty":"off"}}""")
            assertFalse(riding.round("fresh"))
            assertFalse(place in portal.log)
            portal.on("GET /api/o/fresh/fleet/ride", """{"rider":{"duty":"on"}}""")
            assertTrue(riding.round("fresh"))
            assertEquals("""{"lat":26.85,"lng":80.95}""", portal.bodyOf(portal.seen.lastIndex))
            platform.place = null
            assertFalse(riding.round("fresh"))
            portal.offline = true
            assertFalse(riding.round("fresh"))
        }
}
