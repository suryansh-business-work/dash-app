package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.request.HttpRequestData
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class EndpointsTest {
    private val customer = Endpoints(Kind.Laundry)

    @Test
    fun pathsResolveAgainstThePortalAndFullUrlsStay() {
        assertEquals("https://laundry.dashapp.cloud/api/x", customer.resolve("/api/x"))
        assertEquals("https://laundry.dashapp.cloud/api/x", customer.resolve(" api/x "))
        assertEquals("http://10.0.2.2:9120/api/x", Endpoints(Kind.Laundry, "http://10.0.2.2:9120/").resolve("/api/x"))
        assertEquals("https://maps.example/x", customer.resolve("https://maps.example/x"))
        assertEquals("http://maps.example/x", customer.resolve("http://maps.example/x"))
    }

    @Test
    fun onlyThePortalAndCustomersGetTheSignIn() {
        assertTrue(customer.isOwn("https://laundry.dashapp.cloud/api/x"))
        assertTrue(customer.isOwn("https://laundry.dashapp.cloud"))
        assertTrue(customer.isOwn("https://laundry.dashapp.cloud?x=1"))
        assertTrue(customer.isOwn("https://customers.dashapp.cloud/api/public/customers/fresh/me"))
        assertFalse(Endpoints(Kind.LaundryTeam).isOwn("https://customers.dashapp.cloud/api/x"))
        assertFalse(customer.isOwn("https://laundry.dashapp.cloud.evil.example/api/x"))
        assertFalse(customer.isOwn("https://app.dashapp.cloud/api/auth/token"))
    }

    @Test
    fun everyCustomersProfileIsTheCustomersPortals() {
        val there = "https://customers.dashapp.cloud/api/public/customers/fresh"
        for (kind in Kind.entries.filter { !it.staff }) {
            val e = Endpoints(kind)
            assertEquals("$there/me/screens/profile", e.resolve("${e.screens("fresh")}/profile"), kind.id)
            assertEquals("$there/me/screens/profile?tab=a", e.resolve("${e.screens("fresh")}/profile?tab=a"), kind.id)
            assertEquals("$there/me/screens/profile/edit", e.resolve("${e.screens("fresh")}/profile/edit"), kind.id)
            assertEquals("$there/me/files", e.resolve("api/public/customers/fresh/me/files"), kind.id)
            assertEquals("${kind.base}${e.screens("fresh")}/profiles", e.resolve("${e.screens("fresh")}/profiles"), kind.id)
            assertEquals("${kind.base}${e.screens("fresh")}/home", e.resolve("${e.screens("fresh")}/home"), kind.id)
        }
        val here = Endpoints(Kind.Laundry, "http://10.0.2.2:9120", customers = "http://10.0.2.2:9130/")
        assertEquals("http://10.0.2.2:9130/api/public/customers/fresh/me", here.resolve("/api/public/customers/fresh/me"))
        assertTrue(here.isOwn("http://10.0.2.2:9130/api/public/customers/fresh/me"))
    }

    @Test
    fun everyCustomerAppHasTheSameInboxAndHelp() {
        val customers = "https://customers.dashapp.cloud/api/public/customers/fresh"
        val support = "https://support.dashapp.cloud/api/public/support/fresh"
        for (kind in Kind.entries.filter { !it.staff }) {
            val e = Endpoints(kind)
            val screens = e.screens("fresh")
            assertEquals("$customers/me/screens/inbox", e.resolve("$screens/inbox"), kind.id)
            assertEquals("$customers/me/screens/inbox/m1", e.resolve("$screens/inbox/m1"), kind.id)
            assertEquals("$customers/me/inbox?page=1", e.resolve("/api/public/customers/fresh/me/inbox?page=1"), kind.id)
            assertEquals("$support/me/screens/help", e.resolve("$screens/help"), kind.id)
            assertEquals("$support/me/screens/help/ticket/t1", e.resolve("$screens/help/ticket/t1"), kind.id)
            assertEquals("$support/me/tickets", e.resolve("/api/public/support/fresh/me/tickets"), kind.id)
            assertEquals("${kind.base}$screens/helpers", e.resolve("$screens/helpers"), kind.id)
            assertTrue(e.isOwn("$support/me/tickets"), kind.id)
            assertFalse(e.isOwn("https://support.dashapp.cloud.evil.example/api/x"), kind.id)
        }
        val team = Endpoints(Kind.SalonTeam)
        assertFalse(team.isOwn("$support/me/tickets"))
        assertEquals("https://salon.dashapp.cloud/api/o/fresh/salon/screens/help", team.resolve("${team.screens("fresh")}/help"))
        val here = Endpoints(Kind.Shop, "http://10.0.2.2:9120", support = "http://10.0.2.2:9140/")
        assertEquals("http://10.0.2.2:9140/api/public/support/fresh/me/tickets", here.resolve("/api/public/support/fresh/me/tickets"))
    }

    @Test
    fun theCrmAppAsksTheAiPortalForTheNoteTaker() {
        val crm = Endpoints(Kind.Crm)
        val ai = "https://ai.dashapp.cloud/api/o/fresh"
        val screens = crm.screens("fresh")
        assertEquals("/api/o/fresh/crm/screens", screens)
        assertEquals("$ai/notetaker/screens/home", crm.resolve("$screens/notetaker"))
        assertEquals("$ai/notetaker/screens/home", crm.resolve("$screens/notetaker/"))
        assertEquals("$ai/notetaker/screens/home?tab=mine", crm.resolve("$screens/notetaker?tab=mine"))
        assertEquals("$ai/notetaker/screens/meetings/m1?q=a/b", crm.resolve("$screens/notetaker/meetings/m1?q=a/b"))
        assertEquals("$ai/notetaker/meetings?page=1", crm.resolve("/api/o/fresh/notetaker/meetings?page=1"))
        assertEquals("$ai/assistant/chats", crm.resolve("/api/o/fresh/assistant/chats"))
        for (own in listOf("$screens/leads", "$screens/notetakers", "/api/o/fresh/crm/pipeline", "/api/o/fresh/ai/prompts", "/api/session")) {
            assertEquals("https://crm.dashapp.cloud$own", crm.resolve(own))
        }
        assertTrue(crm.isOwn("$ai/notetaker/meetings"))
        assertFalse(crm.isOwn("https://ai.dashapp.cloud.evil.example/api/x"))
        assertFalse(crm.isOwn("https://customers.dashapp.cloud/api/x"))
    }

    @Test
    fun theOtherAppsKeepToTheirOwnPortals() {
        for (kind in Kind.entries.filter { it != Kind.Crm }) {
            val e = Endpoints(kind)
            assertFalse(e.isOwn("https://ai.dashapp.cloud/api/x"), kind.id)
            assertEquals("${kind.base}/api/o/fresh/notetaker/meetings", e.resolve("/api/o/fresh/notetaker/meetings"), kind.id)
        }
        val rider = Endpoints(Kind.Rider)
        assertEquals("https://fleet.dashapp.cloud/api/public/customers/fresh/me", rider.resolve("/api/public/customers/fresh/me"))
        assertEquals("https://fleet.dashapp.cloud/api/o/fresh/fleet/screens/profile", rider.resolve("/api/o/fresh/fleet/screens/profile"))
    }

    @Test
    fun eachAppHasItsScreens() {
        assertEquals("/api/o/fresh/laundry/screens", Endpoints(Kind.LaundryTeam).screens("fresh"))
        assertEquals("/api/o/fresh/fleet/screens", Endpoints(Kind.Rider).screens("fresh"))
        assertEquals("/api/public/shop/fresh/me/screens", Endpoints(Kind.Shop).screens("fresh"))
    }

    @Test
    fun staffSendTheirTokenAndCustomersTheirSession() {
        val store = MemoryStore()
        assertNull(AuthHeaders.of(Kind.LaundryTeam, store))
        assertNull(AuthHeaders.of(Kind.Laundry, store))
        store[SecureStore.TOKEN] = ""
        store[SecureStore.SESSION] = ""
        assertNull(AuthHeaders.of(Kind.LaundryTeam, store))
        assertNull(AuthHeaders.of(Kind.Laundry, store))
        store[SecureStore.TOKEN] = "tok"
        store[SecureStore.SESSION] = KEY
        assertEquals(HttpHeaders.Authorization to "Bearer tok", AuthHeaders.of(Kind.LaundryTeam, store))
        assertEquals("x-customer-session" to KEY, AuthHeaders.of(Kind.Laundry, store))
    }

    @Test
    fun problemsNameTheFieldTheServerBlamed() {
        val field = Reply(422, SduiJson.parseToJsonElement("""{"error":"Invalid","fields":{"code":"This code is wrong."}}"""))
        assertEquals(CallResult.Problem(422, "code", "This code is wrong."), Api.problem(field))
        val error = Reply(429, SduiJson.parseToJsonElement("""{"error":"Too many codes."}"""))
        assertEquals(CallResult.Problem(429, "", "Too many codes."), Api.problem(error))
        assertEquals(CallResult.Problem(502, "", "The server answered 502."), Api.problem(Reply(502, JsonNull)))
    }
}

class ApiTest {
    @Test
    fun aPictureGoesWithTheSignIn() =
        runTest {
            val portal = FakePortal()
            portal.on("POST /api/o/acme/files", """{"id":"f1"}""", 201)
            val store = MemoryStore().apply { this[SecureStore.TOKEN] = "t" }
            val api = Api(portal.engine, Brand(Kind.Rider, "Rider"), store, onUnauthorized = {}, camera = { byteArrayOf(1) })
            assertEquals(1, api.photo()?.size)
            assertTrue(api.upload("/api/o/acme/files", "photo.jpg", byteArrayOf(1, 2)).ok)
            val sent = portal.last("POST /api/o/acme/files")
            assertEquals("Bearer t", sent.headers["Authorization"])
            assertEquals("1", sent.headers["x-portal-request"])
            assertTrue(sent.body.contentType.toString().startsWith("multipart/form-data"))
        }

    private fun api(
        portal: FakePortal,
        kind: Kind,
        store: SecureStore,
        onUnauthorized: () -> Unit = {},
    ) = Api(portal.engine, Brand(kind, "Fresh"), store, onUnauthorized, language = { "hi-IN" })

    @Test
    fun staffRequestsCarryTheTokenAndWritesTheGuard() =
        runTest {
            val portal = FakePortal()
            portal.on("GET /api/o/fresh/laundry/screens/home", """{"ok":true}""")
            portal.on("POST /api/o/fresh/laundry/scan", """{"to":"ironing"}""")
            portal.on("GET /api/empty", "")
            portal.on("GET /api/broken", "{broken")
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok", SecureStore.SESSION to KEY))
            val api = api(portal, Kind.LaundryTeam, store)
            assertTrue(api.request("GET", "/api/o/fresh/laundry/screens/home", null).ok)
            val scan = api.request("POST", "/api/o/fresh/laundry/scan", buildJsonObject { put("tag", JsonPrimitive("A-1")) })
            assertEquals("ironing", scan.body.jsonObject["to"]?.jsonPrimitive?.content)
            assertEquals(JsonNull, api.request("GET", "/api/empty", null).body)
            assertEquals(JsonNull, api.request("GET", "/api/broken", null).body)
            assertEquals("Bearer tok", portal.seen[0].headers[HttpHeaders.Authorization])
            assertEquals("hi-IN", portal.seen[0].headers[HttpHeaders.AcceptLanguage])
            assertNull(portal.seen[0].headers["x-customer-session"])
            assertNull(portal.seen[0].headers["x-portal-request"])
            assertEquals("1", portal.seen[1].headers["x-portal-request"])
            assertEquals("""{"tag":"A-1"}""", portal.bodyOf(1))
            api.close()
        }

    @Test
    fun customerRequestsCarryTheSessionAndAWriteWithoutBodySendsAnEmptyObject() =
        runTest {
            val portal = FakePortal()
            portal.on("POST /api/public/laundry/fresh/me/pickups", """{"id":"o1"}""")
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok", SecureStore.SESSION to KEY))
            api(portal, Kind.Laundry, store).request("POST", "/api/public/laundry/fresh/me/pickups", null)
            assertEquals(KEY, portal.seen[0].headers["x-customer-session"])
            assertNull(portal.seen[0].headers[HttpHeaders.Authorization])
            assertEquals("{}", portal.bodyOf(0))
        }

    @Test
    fun aRefusedSignInSignsOutButAnotherHostNeverGetsTheToken() =
        runTest {
            val portal = FakePortal()
            portal.on("GET /api/o/fresh/laundry/screens/home", """{"error":"Sign in."}""", 401)
            portal.on("GET /elsewhere", """{"error":"No."}""", 401)
            var ended = 0
            val api = api(portal, Kind.LaundryTeam, MemoryStore(mapOf(SecureStore.TOKEN to "tok"))) { ended++ }
            assertEquals(401, api.request("get", "/api/o/fresh/laundry/screens/home", null).status)
            assertEquals(1, ended)
            api.request("GET", "https://maps.example/elsewhere", null)
            assertNull(portal.seen[1].headers[HttpHeaders.Authorization])
            assertEquals(1, ended)
        }

    @Test
    fun theOtherPortalGetsTheSignInOfItsKind() =
        runTest {
            val portal = FakePortal()
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok", SecureStore.SESSION to KEY))
            var ended = 0
            val shop = api(portal, Kind.Shop, store) { ended++ }
            shop.request("GET", "/api/public/shop/fresh/me/screens/profile", null)
            shop.upload("/api/public/customers/fresh/me/files", "photo.jpg", byteArrayOf(1))
            assertEquals("https://customers.dashapp.cloud/api/public/customers/fresh/me/screens/profile", portal.seen[0].url.toString())
            assertEquals("customers.dashapp.cloud", portal.seen[1].url.host)
            portal.seen.forEach {
                assertEquals(KEY, it.headers["x-customer-session"])
                assertNull(it.headers[HttpHeaders.Authorization])
            }

            portal.on("POST /api/o/fresh/notetaker/meetings", """{"error":"Sign in."}""", 401)
            api(portal, Kind.Crm, store) { ended++ }.request("POST", "/api/o/fresh/notetaker/meetings", null)
            val asked = portal.seen.last()
            assertEquals("ai.dashapp.cloud", asked.url.host)
            assertEquals("Bearer tok", asked.headers[HttpHeaders.Authorization])
            assertEquals("1", asked.headers["x-portal-request"])
            assertNull(asked.headers["x-customer-session"])
            assertEquals(1, ended)
        }

    @Test
    fun aPictureOfAnotherHostComesWithoutTheSignIn() =
        runTest {
            val portal = FakePortal()
            portal.on("GET /api/o/fresh/files/f1", "own")
            portal.on("GET /a.jpg", "theirs")
            val api = api(portal, Kind.LaundryTeam, MemoryStore(mapOf(SecureStore.TOKEN to "tok")))
            assertEquals("own", api.picture("/api/o/fresh/files/f1")?.decodeToString())
            assertEquals("theirs", api.picture("https://cdn.example/a.jpg")?.decodeToString())
            assertNull(api.picture("/api/gone"))
            assertEquals(listOf("Bearer tok", null, "Bearer tok"), portal.seen.map { it.headers[HttpHeaders.Authorization] })
        }

    @Test
    fun aRedirectToAnotherHostLeavesTheSignInBehind() =
        runTest {
            for (kind in listOf(Kind.Shop, Kind.Crm)) {
                val seen = mutableListOf<HttpRequestData>()
                val engine =
                    MockEngine { req ->
                        seen += req
                        val next = if (seen.size == 1) "${kind.base}/api/b" else "https://files.example/c"
                        if (seen.size < 3) respond("", HttpStatusCode.Found, headersOf(HttpHeaders.Location, next)) else respond("ok")
                    }
                val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok", SecureStore.SESSION to KEY))
                val header = if (kind.staff) HttpHeaders.Authorization else "x-customer-session"
                assertEquals("ok", Api(engine, Brand(kind, "Fresh"), store, {}).file("/api/a")?.second?.decodeToString())
                assertEquals(listOf(true, true, false), seen.map { header in it.headers }, kind.id)
            }
        }

    @Test
    fun aPasswordGivesATokenOrTheServersWords() =
        runTest {
            val portal = FakePortal()
            val api = api(portal, Kind.LaundryTeam, MemoryStore())
            portal.on("POST /api/auth/token", """{"token":"tok","expiresAt":1}""")
            assertEquals(PasswordResult.Granted("tok"), api.passwordToken("ravi@fresh.in", "pw"))
            assertEquals("https://app.dashapp.cloud/api/auth/token", portal.seen[0].url.toString())
            assertEquals("1", portal.seen[0].headers["x-portal-request"])
            assertNull(portal.seen[0].headers[HttpHeaders.Authorization])
            assertEquals("ravi@fresh.in", SduiJson.parseToJsonElement(portal.bodyOf(0)).jsonObject["email"]?.jsonPrimitive?.content)

            portal.on("POST /api/auth/token", """{"error":"Email or password is incorrect"}""", 401)
            assertEquals(PasswordResult.Refused("Email or password is incorrect"), api.passwordToken("a@b.c", "x"))
            portal.on("POST /api/auth/token", """{"error":"Invalid","fields":{"email":"Enter a valid email."}}""", 422)
            assertEquals(PasswordResult.Refused("Enter a valid email."), api.passwordToken("a@b.c", "x"))
            portal.on("POST /api/auth/token", """{"token":""}""")
            assertEquals(PasswordResult.Refused("Sign-in failed. Try again."), api.passwordToken("a@b.c", "x"))
            portal.on("POST /api/auth/token", "[]")
            assertEquals(PasswordResult.Refused("Sign-in failed. Try again."), api.passwordToken("a@b.c", "x"))
        }

    @Test
    fun theSessionListsTheLaundriesOrSaysWhyNot() =
        runTest {
            val portal = FakePortal()
            portal.on("GET /api/session", SESSION)
            val api = api(portal, Kind.LaundryTeam, MemoryStore(mapOf(SecureStore.TOKEN to "tok")))
            val s = api.session()
            assertEquals("Ravi Kumar", s.user.name)
            assertEquals(listOf("fresh", "sparkle"), s.orgs.map { it.slug })
            portal.on("GET /api/session", """{"error":"Down for maintenance."}""", 503)
            val e = assertFailsWith<ApiException> { api.session() }
            assertEquals(503, e.status)
            assertEquals("Down for maintenance.", e.message)
        }

    @Test
    fun customersAskForACodeVerifyItAndLogOut() =
        runTest {
            val portal = FakePortal()
            val store = MemoryStore()
            val api = api(portal, Kind.Laundry, store)
            portal.on("POST /api/public/customers/fresh/code", """{"sent":true}""")
            assertEquals(CallResult.Done(""), api.sendCode("fresh", "+91 98765 43210"))
            assertEquals("""{"phone":"+91 98765 43210"}""", portal.bodyOf(0))
            assertEquals("1", portal.seen[0].headers["x-portal-request"])
            portal.on("POST /api/public/customers/fresh/code", """{"error":"Too many codes. Try again in an hour."}""", 429)
            assertEquals(CallResult.Problem(429, "", "Too many codes. Try again in an hour."), api.sendCode("fresh", "x"))
            portal.on("POST /api/public/customers/fresh/code", """{"sent":true}""")
            assertEquals(CallResult.Done(""), api.sendCode("fresh", "x"))

            portal.on("POST /api/public/customers/fresh/verify", """{"session":"$KEY","until":"2027-01-01","customer":{"id":"c1"}}""")
            assertEquals(CallResult.Done(KEY), api.verify("fresh", "x", "123456", "", ""))
            assertEquals("""{"phone":"x","code":"123456","app":"Fresh"}""", portal.bodyOf(3))
            api.verify("fresh", "x", "123456", "Meera", "RAVI5")
            assertEquals("""{"phone":"x","code":"123456","name":"Meera","referral":"RAVI5","app":"Fresh"}""", portal.bodyOf(4))
            api.sendCode("fresh", "meera@x.in")
            assertEquals("""{"email":"meera@x.in"}""", portal.bodyOf(5))
            portal.on("POST /api/public/customers/fresh/verify", """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
            assertEquals(CallResult.Problem(422, "name", "Tell us your name."), api.verify("fresh", "x", "1", "", ""))
            portal.on("POST /api/public/customers/fresh/verify", """{"customer":{}}""")
            assertEquals(CallResult.Problem(200, "", "Sign-in failed. Try again."), api.verify("fresh", "x", "1", "", ""))

            val before = portal.seen.size
            api.logout("fresh")
            assertEquals(before, portal.seen.size) // nobody signed in: nothing to end
            store[SecureStore.SESSION] = KEY
            portal.on("POST /api/public/customers/fresh/me/logout", """{"ok":true}""")
            api.logout("fresh")
            assertEquals(KEY, portal.last("POST /api/public/customers/fresh/me/logout").headers["x-customer-session"])
        }
}
