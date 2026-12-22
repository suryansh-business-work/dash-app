package cloud.dashapp.laundry

import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

class FlavourTest {
    @Test
    fun eachBuildKnowsWhichAppItIs() {
        assertEquals(Flavour.Worker, Flavour.of("worker"))
        assertEquals(Flavour.Rider, Flavour.of(" Rider "))
        assertEquals(Flavour.Customer, Flavour.of("customer"))
        assertEquals(Flavour.Customer, Flavour.of(null))
        assertEquals(Flavour.Customer, Flavour.of("admin"))
        assertFalse(Flavour.Customer.staff)
        assertTrue(Flavour.Worker.staff && Flavour.Rider.staff)
        assertEquals(listOf("home", "pickup", "profile"), Flavour.Customer.tabs.map { it.route })
        assertEquals(listOf("home", "scan", "earnings"), Flavour.Worker.tabs.map { it.route })
        assertEquals(listOf("home", "trip", "earnings"), Flavour.Rider.tabs.map { it.route })
        assertEquals("Laundry Rider", Flavour.Rider.title)
    }

    @Test
    fun theMemoryStoreSetsAndClears() {
        val m = MemoryStore(mapOf("a" to "1"))
        assertEquals("1", m["a"])
        m["a"] = null
        assertNull(m["a"])
        m["b"] = "2"
        assertEquals("2", m["b"])
    }
}

class StaffModelTest {
    private fun portal() = FakePortal().apply { on("GET /api/session", SESSION) }

    @Test
    fun withoutATokenTheWorkerSignsIn() =
        runTest {
            val m = AppModel(Flavour.Worker, MemoryStore(), portal().engine)
            assertFalse(m.started)
            assertNull(m.screensUrl)
            m.start()
            assertTrue(m.started)
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertFalse(m.back()) // nothing to go back to on the staff sign-in
        }

    @Test
    fun theFormIsCheckedBeforeTheServerIsAsked() =
        runTest {
            val portal = portal()
            val m = AppModel(Flavour.Worker, MemoryStore(), portal.engine)
            assertEquals("Enter your email address.", m.signInWithPassword(" ", "pw"))
            assertEquals("Enter a valid email address, like name@company.com.", m.signInWithPassword("ravi", "pw"))
            assertEquals("Enter your password.", m.signInWithPassword("ravi@fresh.in", ""))
            assertTrue(portal.seen.isEmpty())
            portal.on("POST /api/auth/token", """{"error":"Email or password is incorrect"}""", 401)
            assertEquals("Email or password is incorrect", m.signInWithPassword("ravi@fresh.in", "nope"))
            portal.offline = true
            assertEquals("DashApp could not be reached. Check your connection and try again.", m.signInWithPassword("ravi@fresh.in", "pw"))
        }

    @Test
    fun aPasswordSignsInToTheFirstLaundryAndRemembersTheChoice() =
        runTest {
            val portal = portal().apply { on("POST /api/auth/token", """{"token":"tok"}""") }
            val store = MemoryStore()
            val m = AppModel(Flavour.Rider, store, portal.engine)
            assertNull(m.signInWithPassword(" ravi@fresh.in ", "pw"))
            assertEquals("tok", store[SecureStore.TOKEN])
            val ready = assertIs<Phase.Ready>(m.phase.value)
            assertEquals("fresh" to "Fresh Laundry", ready.org to ready.orgName)
            assertEquals("/api/o/fresh/laundry/screens", m.screensUrl)
            assertEquals("Bearer tok", portal.last("GET /api/session").headers["Authorization"])

            m.selectOrg("sparkle")
            assertEquals("sparkle", (m.phase.value as Phase.Ready).org)
            assertEquals("sparkle", store[SecureStore.ORG])
            m.selectOrg("sparkle") // already there
            m.selectOrg("nowhere") // not theirs
            assertEquals("sparkle", (m.phase.value as Phase.Ready).org)

            // Next start: the remembered laundry opens.
            val again = AppModel(Flavour.Rider, store, portal.engine)
            again.start()
            assertEquals("sparkle", (again.phase.value as Phase.Ready).org)
        }

    @Test
    fun theSessionCanFailInFourWays() =
        runTest {
            val portal = FakePortal()
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            val m = AppModel(Flavour.Worker, store, portal.engine)

            portal.on("GET /api/session", """{"user":{"email":"new@fresh.in"},"orgs":[]}""")
            m.start()
            assertEquals("new@fresh.in", assertIs<Phase.NoOrganization>(m.phase.value).session.user.email)

            portal.on("GET /api/session", """{"error":"Down for maintenance."}""", 503)
            m.loadSession()
            assertEquals(Phase.Failed("Down for maintenance."), m.phase.value)

            portal.offline = true
            m.loadSession()
            assertEquals(Phase.Failed("The laundry could not be reached. Check your connection and try again."), m.phase.value)

            portal.offline = false
            portal.on("GET /api/session", """{"error":"Sign in."}""", 401)
            m.loadSession()
            assertEquals(Phase.SignedOut(AppModel.ENDED), m.phase.value)
            assertNull(store[SecureStore.TOKEN])
        }

    @Test
    fun tabsReplaceTheStackAndOtherRoutesArePushed() =
        runTest {
            val portal = portal()
            val m = AppModel(Flavour.Worker, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal.engine)
            m.start()
            assertEquals("home", m.route)
            m.navigate("scan")
            assertEquals(listOf("scan"), m.routes.value)
            m.navigate("/order/o1/")
            m.navigate("order/o1")
            assertEquals(listOf("scan", "order/o1"), m.routes.value)
            assertTrue(m.back())
            assertFalse(m.back())
            m.navigate("")
            assertEquals(listOf("home"), m.routes.value)
            m.selectOrg("sparkle")
            assertEquals(listOf("home"), m.routes.value)
        }

    @Test
    fun theThemeIsKeptAndSigningOutForgetsTheAccount() =
        runTest {
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok", SecureStore.THEME to "Dark"))
            val m = AppModel(Flavour.Worker, store, portal().engine)
            assertEquals(ThemeMode.Dark, m.theme.value)
            m.setTheme(ThemeMode.Light)
            assertEquals("Light", store[SecureStore.THEME])
            assertEquals(ThemeMode.System, AppModel(Flavour.Worker, MemoryStore(mapOf(SecureStore.THEME to "Neon")), portal().engine).theme.value)
            m.start()
            m.signOut()
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertNull(store[SecureStore.TOKEN])
            assertNull(store[SecureStore.ORG])
            assertEquals("Light", store[SecureStore.THEME])
        }
}

class CustomerModelTest {
    @Test
    fun aSavedSessionOpensTheLaundryAndTheCustomerScreens() =
        runTest {
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = AppModel(Flavour.Customer, store, FakePortal().engine)
            m.start()
            assertEquals(Phase.Ready("fresh", "Laundry"), m.phase.value)
            assertEquals("/api/public/laundry/fresh/me/screens", m.screensUrl)
            m.selectOrg("sparkle") // customers have no switcher
            assertEquals("fresh", (m.phase.value as Phase.Ready).org)
        }

    @Test
    fun withoutASessionOrLaundryTheCustomerSignsIn() =
        runTest {
            val noLaundry = AppModel(Flavour.Customer, MemoryStore(mapOf(SecureStore.SESSION to KEY)), FakePortal().engine)
            noLaundry.start()
            assertEquals(Phase.SignedOut(), noLaundry.phase.value)
            val noSession = AppModel(Flavour.Customer, MemoryStore(mapOf(SecureStore.ORG to "fresh")), FakePortal().engine)
            noSession.start()
            assertEquals(Phase.SignedOut(), noSession.phase.value)
            assertEquals(CustomerStep.Contact("fresh"), noSession.customer.step.value)
        }

    @Test
    fun aCodeSignsInAndBackWalksTheSteps() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("POST /api/public/laundry/fresh/code", """{"sent":true,"channel":"whatsapp"}""")
                    on("POST /api/public/laundry/fresh/verify", """{"session":"$KEY"}""")
                }
            val store = MemoryStore()
            val m = AppModel(Flavour.Customer, store, portal.engine, defaultOrg = " fresh ")
            m.start()
            assertFalse(m.customer.asksForLaundry)
            m.customer.requestCode("", "9876543210")
            assertTrue(m.back())
            assertIs<CustomerStep.Contact>(m.customer.step.value)
            assertFalse(m.back())
            m.customer.requestCode("", "9876543210")
            m.customer.verify("123456")
            assertEquals(Phase.Ready("fresh", "Laundry"), m.phase.value)
            assertEquals(KEY, store[SecureStore.SESSION])
            assertNull(portal.seen.first().headers["x-laundry-session"]) // sign-in calls carry no session
        }

    @Test
    fun signingOutEndsTheSessionOnTheServerToo() =
        runTest {
            val portal = FakePortal().apply { on("POST /api/public/laundry/fresh/me/logout", """{"ok":true}""") }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = AppModel(Flavour.Customer, store, portal.engine)
            m.start()
            m.signOut()
            assertEquals(listOf("POST /api/public/laundry/fresh/me/logout"), portal.log)
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertNull(store[SecureStore.SESSION])
            assertEquals("fresh", store[SecureStore.ORG]) // the laundry is offered again next time
        }

    @Test
    fun offlineSigningOutStillForgetsTheSession() =
        runTest {
            val portal = FakePortal().apply { offline = true }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = AppModel(Flavour.Customer, store, portal.engine)
            m.start()
            m.signOut()
            assertNull(store[SecureStore.SESSION])
            assertEquals(Phase.SignedOut(), m.phase.value)
        }

    @Test
    fun anEndedSessionAsksToSignInAgain() =
        runTest {
            val portal = FakePortal().apply { on("GET /api/public/laundry/fresh/me/screens/home", """{"error":"Sign in again."}""", 401) }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = AppModel(Flavour.Customer, store, portal.engine)
            m.start()
            m.api.request("GET", "${m.screensUrl}/home", null)
            assertEquals(Phase.SignedOut(AppModel.ENDED), m.phase.value)
            assertEquals(CustomerStep.Contact("fresh", problem = AppModel.ENDED), m.customer.step.value)
            assertNull(store[SecureStore.SESSION])
            m.api.request("GET", "/api/public/laundry/fresh/me/screens/home", null) // already signed out: nothing changes
            assertEquals(Phase.SignedOut(AppModel.ENDED), m.phase.value)
        }
}
