package cloud.dashapp.mobile

import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals

class InboxTest {
    private val asked = "GET /api/public/customers/fresh/me/inbox/count"

    @Test
    fun theNumberStaysWhenThereIsNoAnswer() =
        runTest {
            val portal = FakePortal().apply { on(asked, """{"unread":4}""") }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY))
            val inbox = Inbox(Api(portal.engine, Brand(Kind.Shop, "Fresh", "fresh"), store, onUnauthorized = {}))
            assertEquals(0, inbox.unread.value)
            inbox.look("fresh")
            assertEquals(4, inbox.unread.value)
            for (odd in listOf("""{"unread":"many"}""", "[]", "{}")) {
                portal.on(asked, odd)
                inbox.look("fresh")
            }
            portal.on(asked, """{"error":"Busy"}""", 503)
            inbox.look("fresh")
            portal.offline = true
            inbox.look("fresh")
            assertEquals(4, inbox.unread.value)
            portal.offline = false
            portal.on(asked, """{"unread":0}""")
            inbox.look("fresh")
            assertEquals(0, inbox.unread.value)
        }

    @Test
    fun theBellHasRoomForTwoDigits() {
        assertEquals("7", Inbox.label(7))
        assertEquals("99", Inbox.label(99))
        assertEquals("99+", Inbox.label(100))
    }
}
