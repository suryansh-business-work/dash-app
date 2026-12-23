package cloud.dashapp.laundry

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import io.ktor.http.HttpHeaders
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
    @Test
    fun pathsResolveAgainstTheLaundryPortalAndFullUrlsStay() {
        assertEquals("https://laundry.dashapp.cloud/api/x", Endpoints.resolve("/api/x"))
        assertEquals("https://laundry.dashapp.cloud/api/x", Endpoints.resolve(" api/x "))
        assertEquals("http://10.0.2.2:9120/api/x", Endpoints.resolve("/api/x", "http://10.0.2.2:9120/"))
        assertEquals("https://maps.example/x", Endpoints.resolve("https://maps.example/x"))
        assertEquals("http://maps.example/x", Endpoints.resolve("http://maps.example/x"))
    }

    @Test
    fun onlyTheLaundryPortalIsOwn() {
        assertTrue(Endpoints.isOwn("https://laundry.dashapp.cloud/api/x"))
        assertTrue(Endpoints.isOwn("https://laundry.dashapp.cloud"))
        assertTrue(Endpoints.isOwn("https://laundry.dashapp.cloud?x=1"))
        assertFalse(Endpoints.isOwn("https://laundry.dashapp.cloud.evil.example/api/x"))
        assertFalse(Endpoints.isOwn("https://app.dashapp.cloud/api/auth/token"))
    }

    @Test
    fun eachAppHasItsScreens() {
        assertEquals("/api/o/fresh/laundry/screens", Endpoints.screens(Flavour.Worker, "fresh"))
        assertEquals("/api/o/fresh/laundry/screens", Endpoints.screens(Flavour.Rider, "fresh"))
        assertEquals("/api/public/laundry/fresh/me/screens", Endpoints.screens(Flavour.Customer, "fresh"))
    }

    @Test
    fun staffSendTheirTokenAndCustomersTheirSession() {
        val store = MemoryStore()
        assertNull(AuthHeaders.of(Flavour.Worker, store))
        assertNull(AuthHeaders.of(Flavour.Customer, store))
        store[SecureStore.TOKEN] = ""
        store[SecureStore.SESSION] = ""
        assertNull(AuthHeaders.of(Flavour.Rider, store))
        assertNull(AuthHeaders.of(Flavour.Customer, store))
        store[SecureStore.TOKEN] = "tok"
        store[SecureStore.SESSION] = KEY
        assertEquals(HttpHeaders.Authorization to "Bearer tok", AuthHeaders.of(Flavour.Rider, store))
        assertEquals("x-laundry-session" to KEY, AuthHeaders.of(Flavour.Customer, store))
    }

    @Test
    fun problemsNameTheFieldTheServerBlamed() {
        val field = Reply(422, SduiJson.parseToJsonElement("""{"error":"Invalid","fields":{"code":"This code is wrong."}}"""))
        assertEquals(CallResult.Problem(422, "code", "This code is wrong."), LaundryApi.problem(field))
        val error = Reply(429, SduiJson.parseToJsonElement("""{"error":"Too many codes."}"""))
        assertEquals(CallResult.Problem(429, "", "Too many codes."), LaundryApi.problem(error))
        assertEquals(CallResult.Problem(502, "", "The server answered 502."), LaundryApi.problem(Reply(502, JsonNull)))
    }
}

class LaundryApiTest {
    private fun api(
        portal: FakePortal,
        flavour: Flavour,
        store: SecureStore,
        onUnauthorized: () -> Unit = {},
    ) = LaundryApi(portal.engine, flavour, store, onUnauthorized)

    @Test
    fun staffRequestsCarryTheTokenAndWritesTheGuard() =
        runTest {
            val portal = FakePortal()
            portal.on("GET /api/o/fresh/laundry/screens/home", """{"ok":true}""")
            portal.on("POST /api/o/fresh/laundry/scan", """{"to":"ironing"}""")
            portal.on("GET /api/empty", "")
            portal.on("GET /api/broken", "{broken")
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok", SecureStore.SESSION to KEY))
            val api = api(portal, Flavour.Worker, store)
            assertTrue(api.request("GET", "/api/o/fresh/laundry/screens/home", null).ok)
            val scan = api.request("POST", "/api/o/fresh/laundry/scan", buildJsonObject { put("tag", JsonPrimitive("A-1")) })
            assertEquals("ironing", scan.body.jsonObject["to"]?.jsonPrimitive?.content)
            assertEquals(JsonNull, api.request("GET", "/api/empty", null).body)
            assertEquals(JsonNull, api.request("GET", "/api/broken", null).body)
            assertEquals("Bearer tok", portal.seen[0].headers[HttpHeaders.Authorization])
            assertNull(portal.seen[0].headers["x-laundry-session"])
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
            api(portal, Flavour.Customer, store).request("POST", "/api/public/laundry/fresh/me/pickups", null)
            assertEquals(KEY, portal.seen[0].headers["x-laundry-session"])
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
            val api = api(portal, Flavour.Rider, MemoryStore(mapOf(SecureStore.TOKEN to "tok"))) { ended++ }
            assertEquals(401, api.request("get", "/api/o/fresh/laundry/screens/home", null).status)
            assertEquals(1, ended)
            api.request("GET", "https://maps.example/elsewhere", null)
            assertNull(portal.seen[1].headers[HttpHeaders.Authorization])
            assertEquals(1, ended)
        }

    @Test
    fun aPasswordGivesATokenOrTheServersWords() =
        runTest {
            val portal = FakePortal()
            val api = api(portal, Flavour.Worker, MemoryStore())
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
            val api = api(portal, Flavour.Rider, MemoryStore(mapOf(SecureStore.TOKEN to "tok")))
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
            val api = api(portal, Flavour.Customer, store)
            portal.on("POST /api/public/laundry/fresh/code", """{"sent":true,"channel":"whatsapp"}""")
            assertEquals(CallResult.Done("whatsapp"), api.sendCode("fresh", "+91 98765 43210"))
            assertEquals("""{"contact":"+91 98765 43210"}""", portal.bodyOf(0))
            assertEquals("1", portal.seen[0].headers["x-portal-request"])
            portal.on("POST /api/public/laundry/fresh/code", """{"error":"Too many codes. Try again in an hour."}""", 429)
            assertEquals(CallResult.Problem(429, "", "Too many codes. Try again in an hour."), api.sendCode("fresh", "x"))
            portal.on("POST /api/public/laundry/fresh/code", """{"sent":true}""")
            assertEquals(CallResult.Done(""), api.sendCode("fresh", "x"))

            portal.on("POST /api/public/laundry/fresh/verify", """{"session":"$KEY","until":"2027-01-01","customer":{"id":"c1"}}""")
            assertEquals(CallResult.Done(KEY), api.verify("fresh", "x", "123456", ""))
            assertEquals("""{"contact":"x","code":"123456"}""", portal.bodyOf(3))
            api.verify("fresh", "x", "123456", "Meera")
            assertEquals("""{"contact":"x","code":"123456","name":"Meera"}""", portal.bodyOf(4))
            portal.on("POST /api/public/laundry/fresh/verify", """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
            assertEquals(CallResult.Problem(422, "name", "Tell us your name."), api.verify("fresh", "x", "1", ""))
            portal.on("POST /api/public/laundry/fresh/verify", """{"customer":{}}""")
            assertEquals(CallResult.Problem(200, "", "Sign-in failed. Try again."), api.verify("fresh", "x", "1", ""))

            val before = portal.seen.size
            api.logout("fresh")
            assertEquals(before, portal.seen.size) // nobody signed in: nothing to end
            store[SecureStore.SESSION] = KEY
            portal.on("POST /api/public/laundry/fresh/me/logout", """{"ok":true}""")
            api.logout("fresh")
            assertEquals(KEY, portal.last("POST /api/public/laundry/fresh/me/logout").headers["x-laundry-session"])
        }
}
