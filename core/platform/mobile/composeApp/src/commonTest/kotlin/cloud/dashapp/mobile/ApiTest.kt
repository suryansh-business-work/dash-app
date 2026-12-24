package cloud.dashapp.mobile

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
    ) = Api(portal.engine, Brand(kind, "Fresh"), store, onUnauthorized, language = "hi-IN")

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
            assertEquals(CallResult.Done(KEY), api.verify("fresh", "x", "123456", ""))
            assertEquals("""{"phone":"x","code":"123456","app":"Fresh"}""", portal.bodyOf(3))
            api.verify("fresh", "x", "123456", "Meera")
            assertEquals("""{"phone":"x","code":"123456","name":"Meera","app":"Fresh"}""", portal.bodyOf(4))
            portal.on("POST /api/public/customers/fresh/verify", """{"error":"Invalid","fields":{"name":"Tell us your name."}}""", 422)
            assertEquals(CallResult.Problem(422, "name", "Tell us your name."), api.verify("fresh", "x", "1", ""))
            portal.on("POST /api/public/customers/fresh/verify", """{"customer":{}}""")
            assertEquals(CallResult.Problem(200, "", "Sign-in failed. Try again."), api.verify("fresh", "x", "1", ""))

            val before = portal.seen.size
            api.logout("fresh")
            assertEquals(before, portal.seen.size) // nobody signed in: nothing to end
            store[SecureStore.SESSION] = KEY
            portal.on("POST /api/public/customers/fresh/me/logout", """{"ok":true}""")
            api.logout("fresh")
            assertEquals(KEY, portal.last("POST /api/public/customers/fresh/me/logout").headers["x-customer-session"])
        }
}
