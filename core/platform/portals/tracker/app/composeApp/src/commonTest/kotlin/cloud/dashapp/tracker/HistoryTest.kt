package cloud.dashapp.tracker

import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val PLACED = """{"enabled":true,"everyMinutes":15,"minMeters":200}"""

class HistoryTest {
    private fun signedIn(portal: FakePortal) = FakePlatform(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")))

    private fun api(portal: FakePortal) = DeviceApi(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")), "1.0.0", "android")

    @Test
    fun anyDayOpensWithItsPictures() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("GET /day?day=$TODAY", DAY)
                    on("GET /day?day=2026-09-20", DAY.replace("sh1", "sh0"))
                    on("GET /screenshots/sh1?size=thumb", "small")
                    on("GET /screenshots/sh1", "whole")
                    on("POST /screenshots/sh1/delete", "{}")
                    on("GET /earnings", EARNINGS)
                    on(RECENT, DAYS)
                }
            val h = History(api(portal)) { TODAY }
            h.loadDay()
            h.loadPictures()
            h.loadPictures()
            assertEquals(1, portal.count("GET /screenshots/sh1?size=thumb"), "a picture that is here is not fetched again")
            assertContentEquals("small".encodeToByteArray(), h.pictures.value["sh1"])
            assertContentEquals("whole".encodeToByteArray(), h.picture("sh1"))
            assertNull(h.picture("other"))
            assertNull(h.deleteShot("sh1"))
            assertTrue(h.pictures.value.isEmpty() && h.day.value!!.screenshots.isEmpty())
            h.stepDay(1)
            assertEquals(TODAY, h.recordsDay, "tomorrow is not there yet")
            h.stepDay(-1)
            assertEquals("2026-09-20", h.recordsDay)
            h.loadPictures()
            assertTrue(h.pictures.value.isEmpty(), "a picture that does not come leaves its place empty")
            h.loadToday()
            assertEquals("s1", h.now.value!!.sessions.single().id)
            assertEquals(20.0, h.earnings.value!!.rate)
            h.loadRecent()
            assertEquals(TODAY, h.recent.value.single().day)
            portal.offline = true
            assertNull(h.picture("sh1"))
        }

    @Test
    fun placesGoOutWhileRecordingWhenThePersonMoved() =
        runTest {
            val settings = SETTINGS.replace(""""idle":""", """"location":$PLACED,"idle":""")
            val portal =
                FakePortal().apply {
                    on("POST /heartbeat", beat(settings = settings))
                    on("GET /projects", PROJECTS)
                    on("GET /attendance", ATTENDANCE)
                    on("POST /locations", """{"items":[]}""")
                    on("GET /locations", PLACES)
                }
            val platform = signedIn(portal)
            val m = AppModel(platform)
            m.start()
            m.startTracking(null, null)
            m.step()
            assertEquals(1, portal.count("POST /locations"))
            assertTrue(""""latitude":38.72""" in portal.bodyOf("POST /locations"))
            val wait = {
                platform.clock += 15 * 60_000
            }
            wait()
            m.step()
            assertEquals(1, portal.count("POST /locations"), "the person did not move")
            platform.here = Place(38.73, -9.14)
            m.step()
            assertEquals(1, portal.count("POST /locations"), "not before the organization's minutes passed")
            portal.offline = true
            wait()
            m.step()
            portal.offline = false
            platform.here = Place(38.74, -9.14)
            wait()
            m.step()
            assertTrue("38.73" in portal.bodyOf("POST /locations"), "what could not be sent goes with the next one")
            // Switched off meanwhile: nothing waits here any more.
            portal.on("POST /locations", """{"error":"Off","code":"off"}""", 403)
            platform.here = Place(38.75, -9.14)
            wait()
            m.step()
            portal.on("POST /locations", """{"items":[]}""")
            platform.here = Place(38.76, -9.14)
            wait()
            m.step()
            assertTrue("38.75" !in portal.bodyOf("POST /locations"))
            platform.mayPlace = false
            val before = portal.count("POST /locations")
            wait()
            m.step()
            assertEquals(before, portal.count("POST /locations"))
            m.places.load()
            assertEquals(listOf("attendance", "track"), m.places.today.value.map { it.kind })
            m.places.forget()
            assertTrue(m.places.today.value.isEmpty())
        }

    @Test
    fun attendanceTakesThePlaceOrSaysWhyNot() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("POST /heartbeat", beat())
                    on("GET /projects", PROJECTS)
                    on("GET /attendance", ATTENDANCE)
                    on("POST /attendance", ATTENDANCE.replace(""""marked":false""", """"marked":true"""))
                    on("GET /locations", PLACES)
                }
            val platform = signedIn(portal)
            val m = AppModel(platform)
            m.start()
            platform.mayPlace = false
            assertEquals("This phone does not let the app see your place.", m.markAttendance("remote", "", true)["place"])
            platform.mayPlace = true
            platform.here = null
            assertEquals(setOf("place"), m.markAttendance("remote", "", true).keys)
            assertEquals(0, portal.count("POST /attendance"))
            platform.here = Place(38.72, -9.14, 40.0)
            assertEquals(emptyMap(), m.markAttendance("remote", "", true))
            assertTrue(""""place":{"latitude":38.72,"longitude":-9.14,"accuracy":40.0}""" in portal.bodyOf("POST /attendance"))
            assertEquals(2, m.places.today.value.size)
        }

    @Test
    fun distancesAndThePlan() {
        assertEquals(1111, metres(Place(38.72, -9.14), Place(38.73, -9.14)).toInt())
        assertTrue(plan(emptyList()).isEmpty())
        assertEquals(listOf(0.5f to 0.5f), plan(listOf(PlaceRow(latitude = 1.0, longitude = 2.0))))
        // The second one is further north and as far east: up and to the right.
        assertEquals(listOf(0f to 1f, 1f to 0f), plan(listOf(PlaceRow(), PlaceRow(latitude = 1.0, longitude = 1.0))))
        assertEquals("https://www.openstreetmap.org/?mlat=1.5&mlon=2.5#map=16/1.5/2.5", mapUrl(1.5, 2.5))
    }
}
