package cloud.dashapp.mobile

import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

private fun model(
    kind: Kind,
    store: SecureStore,
    portal: FakePortal,
    org: String = "",
) = AppModel(FakePlatform(kind, store, portal.engine, org))

class KindTest {
    @Test
    fun eachBuildKnowsWhichAppItIs() {
        assertEquals(Kind.LaundryTeam, Kind.of("laundry-team"))
        assertEquals(Kind.Rider, Kind.of(" Rider "))
        assertEquals(Kind.Shop, Kind.of(null))
        assertEquals(Kind.Shop, Kind.of("admin"))
        assertEquals("https://dine.dashapp.cloud", Kind.Food.base)
        assertEquals(setOf(Kind.SalonTeam, Kind.FoodTeam, Kind.LaundryTeam, Kind.Rider, Kind.Employee, Kind.Crm), Kind.entries.filter { it.staff }.toSet())
        assertEquals(12, Kind.entries.size)
        assertEquals(listOf("home", "leads", "calendar", "more"), Kind.of("crm").tabs.map { it.route })
    }

    @Test
    fun everyAppStartsAtHomeAndShowsItsTabs() {
        for (kind in Kind.entries) {
            assertEquals("home", kind.tabs.first().route, kind.id)
            assertTrue(kind.tabs.size in 3..4 && kind.lead.en.endsWith("."), kind.id)
            assertTrue(kind.staff || kind.tabs.last().route == "profile", kind.id)
        }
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
            val m = model(Kind.LaundryTeam, MemoryStore(), portal())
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
            val m = model(Kind.LaundryTeam, MemoryStore(), portal)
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
            val m = model(Kind.LaundryTeam, store, portal)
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
            val again = model(Kind.LaundryTeam, store, portal)
            again.start()
            assertEquals("sparkle", (again.phase.value as Phase.Ready).org)
        }

    @Test
    fun theSessionCanFailInFourWays() =
        runTest {
            val portal = FakePortal()
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            val m = model(Kind.LaundryTeam, store, portal)

            portal.on("GET /api/session", """{"user":{"email":"new@fresh.in"},"orgs":[]}""")
            m.start()
            assertEquals("new@fresh.in", assertIs<Phase.NoOrganization>(m.phase.value).session.user.email)

            portal.on("GET /api/session", """{"error":"Down for maintenance."}""", 503)
            m.loadSession()
            assertEquals(Phase.Failed("Down for maintenance."), m.phase.value)

            portal.offline = true
            m.loadSession()
            assertEquals(Phase.Failed("DashApp could not be reached. Check your connection and try again."), m.phase.value)

            portal.offline = false
            portal.on("GET /api/session", """{"error":"Sign in."}""", 401)
            m.loadSession()
            assertEquals(Phase.SignedOut(Word.SignInEnded.en), m.phase.value)
            assertNull(store[SecureStore.TOKEN])
        }

    @Test
    fun tabsReplaceTheStackAndOtherRoutesArePushed() =
        runTest {
            val portal = portal()
            val m = model(Kind.LaundryTeam, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal)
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
            val m = model(Kind.LaundryTeam, store, portal())
            assertEquals(ThemeMode.Dark, m.theme.value)
            m.setTheme(ThemeMode.Light)
            assertEquals("Light", store[SecureStore.THEME])
            assertEquals(ThemeMode.System, model(Kind.LaundryTeam, MemoryStore(mapOf(SecureStore.THEME to "Neon")), portal()).theme.value)
            m.start()
            m.signOut()
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertNull(store[SecureStore.TOKEN])
            assertNull(store[SecureStore.ORG])
            assertEquals("Light", store[SecureStore.THEME])
        }
}

class SettingsModelTest {
    private fun app(
        store: SecureStore = MemoryStore(),
        color: String = "",
    ) = AppModel(FakePlatform(Brand(Kind.Shop, "Acme", color = color), store, FakePortal().engine))

    @Test
    fun theChosenLookIsKept() =
        runTest {
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = app(store)
            assertEquals(Look.Dash, m.look.value)
            assertNull(store[SecureStore.LOOK])
            m.start()
            m.setLook(Look.Ocean)
            assertEquals(Look.Ocean, m.look.value)
            assertEquals("ocean", store[SecureStore.LOOK])
            m.signOut()
            assertEquals(Look.Ocean, m.look.value)
            assertEquals(Look.Ocean, app(store).look.value)
        }

    @Test
    fun aLookNobodyKnowsFallsBackToTheDefault() {
        val neon = MemoryStore(mapOf(SecureStore.LOOK to "neon"))
        assertEquals(Look.Dash, app(neon).look.value)
        assertEquals(Look.Brand, app(neon, "#aa3300").look.value)
    }

    @Test
    fun aBusinessWithAColourHasItAsTheDefault() {
        val plain = app()
        assertFalse(Look.Brand in plain.looks)
        plain.setLook(Look.Brand)
        assertEquals(Look.Dash, plain.look.value)
        assertFalse(Look.Brand in app(color = "red").looks)

        val store = MemoryStore()
        val m = app(store, "#aa3300")
        assertEquals(Look.entries.toList(), m.looks)
        assertEquals(Look.Brand, m.look.value)
        assertEquals("Acme's colour", m.nameOf(Look.Brand))
        assertEquals("Forest", m.nameOf(Look.Forest))
        m.setLook(Look.Dash)
        assertEquals(Look.Dash, app(store, "#aa3300").look.value)
        // The colour was taken away since: DashApp's own look.
        m.setLook(Look.Brand)
        assertEquals(Look.Dash, app(store).look.value)
    }

    @Test
    fun backAndATabCloseTheSettings() =
        runTest {
            val m = app(MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh")))
            m.start()
            m.openSettings()
            m.openSettings()
            assertEquals(listOf("home", AppModel.SETTINGS), m.routes.value)
            assertTrue(m.back())
            assertEquals("home", m.route)
            m.openSettings()
            m.navigate("cart")
            assertEquals(listOf("cart"), m.routes.value)
        }
}

class CustomerModelTest {
    @Test
    fun aSavedSessionOpensTheLaundryAndTheCustomerScreens() =
        runTest {
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = model(Kind.Laundry, store, FakePortal())
            m.start()
            assertEquals(Phase.Ready("fresh", "laundry"), m.phase.value)
            assertEquals("/api/public/laundry/fresh/me/screens", m.screensUrl)
            m.selectOrg("sparkle") // customers have no switcher
            assertEquals("fresh", (m.phase.value as Phase.Ready).org)
        }

    @Test
    fun withoutASessionOrLaundryTheCustomerSignsIn() =
        runTest {
            val noLaundry = model(Kind.Laundry, MemoryStore(mapOf(SecureStore.SESSION to KEY)), FakePortal())
            noLaundry.start()
            assertEquals(Phase.SignedOut(), noLaundry.phase.value)
            val noSession = model(Kind.Laundry, MemoryStore(mapOf(SecureStore.ORG to "fresh")), FakePortal())
            noSession.start()
            assertEquals(Phase.SignedOut(), noSession.phase.value)
            assertEquals(CustomerStep.Phone("fresh"), noSession.customer.step.value)
        }

    @Test
    fun aCodeSignsInAndBackWalksTheSteps() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("POST /api/public/customers/fresh/code", """{"sent":true,"channel":"whatsapp"}""")
                    on("POST /api/public/customers/fresh/verify", """{"session":"$KEY"}""")
                }
            val store = MemoryStore()
            val m = model(Kind.Laundry, store, portal, " fresh ")
            m.start()
            assertFalse(m.customer.asksForOrg)
            m.customer.requestCode("", "9876543210")
            assertTrue(m.back())
            assertIs<CustomerStep.Phone>(m.customer.step.value)
            assertFalse(m.back())
            m.customer.requestCode("", "9876543210")
            m.customer.verify("123456")
            assertEquals(Phase.Ready("fresh", "laundry"), m.phase.value)
            assertEquals(KEY, store[SecureStore.SESSION])
            assertNull(portal.seen.first().headers["x-customer-session"]) // sign-in calls carry no session
        }

    @Test
    fun signingOutEndsTheSessionOnTheServerToo() =
        runTest {
            val portal = FakePortal().apply { on("POST /api/public/customers/fresh/me/logout", """{"ok":true}""") }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = model(Kind.Laundry, store, portal)
            m.start()
            m.signOut()
            assertEquals(listOf("POST /api/public/customers/fresh/me/logout"), portal.log)
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertNull(store[SecureStore.SESSION])
            assertEquals("fresh", store[SecureStore.ORG]) // the laundry is offered again next time
        }

    @Test
    fun offlineSigningOutStillForgetsTheSession() =
        runTest {
            val portal = FakePortal().apply { offline = true }
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            val m = model(Kind.Laundry, store, portal)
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
            val m = model(Kind.Laundry, store, portal)
            m.start()
            m.api.request("GET", "${m.screensUrl}/home", null)
            assertEquals(Phase.SignedOut(Word.SignInEnded.en), m.phase.value)
            assertEquals(CustomerStep.Phone("fresh", problem = Word.SignInEnded.en), m.customer.step.value)
            assertNull(store[SecureStore.SESSION])
            m.api.request("GET", "/api/public/laundry/fresh/me/screens/home", null) // already signed out: nothing changes
            assertEquals(Phase.SignedOut(Word.SignInEnded.en), m.phase.value)
        }
}

class BrandedAppTest {
    private val brand = Brand(Kind.Employee, "Casa Team", org = "casa", code = "abc", version = "1.2.0")
    private val hello = "POST /api/public/mobile/casa/apps/abc/hello"

    @Test
    fun anAppOfOneOrganizationOpensOnlyThatOne() =
        runTest {
            val portal = FakePortal().apply { on("GET /api/session", SESSION) }
            val store = MemoryStore(mapOf(SecureStore.TOKEN to "tok"))
            val m = AppModel(FakePlatform(brand.copy(org = "sparkle"), store, portal.engine))
            m.start()
            assertEquals("sparkle", assertIs<Phase.Ready>(m.phase.value).org)
            val other = AppModel(FakePlatform(brand, store, portal.engine))
            other.start()
            assertIs<Phase.NoOrganization>(other.phase.value)
        }

    @Test
    fun itSaysHelloAndHearsOfNewerVersions() =
        runTest {
            val portal = FakePortal()
            val store = MemoryStore()
            val m = AppModel(FakePlatform(brand, store, portal.engine))
            portal.offline = true
            m.hello()
            assertEquals(Hello(), m.update.value)
            portal.offline = false
            portal.on(hello, "{}", 404)
            m.hello()
            assertEquals(Hello(), m.update.value)
            portal.on(hello, """{"update":"offer","note":"Payslips","storeUrl":"https://store.test/casa","name":"Casa"}""")
            m.hello()
            assertEquals(Hello("offer", "Payslips", "https://store.test/casa"), m.update.value)
            val device = store[SecureStore.DEVICE]
            assertEquals("""{"device":"$device","platform":"android","version":"1.2.0","language":"en-IN"}""", portal.bodyOf(portal.seen.lastIndex))
            m.later()
            assertEquals("none", m.update.value.update)
            portal.on(hello, """{"update":"must"}""")
            m.hello()
            m.later()
            assertEquals("must", m.update.value.update)
            assertEquals(device, store[SecureStore.DEVICE])

            val asked = portal.seen.size
            AppModel(FakePlatform(brand.copy(code = ""), store, portal.engine)).hello()
            assertEquals(asked, portal.seen.size) // made by hand: nobody to tell
        }

    @Test
    fun theCrmAppWalksThroughTheNoteTakersScreensAndBack() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("GET /api/session", SESSION)
                    on("GET /api/o/fresh/notetaker/meetings/m1/notes.md", "# Notes")
                }
            val platform = FakePlatform(Kind.Crm, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal.engine)
            val m = AppModel(platform)
            m.start()
            m.navigate("more")
            m.navigate("notetaker")
            m.navigate("notetaker/meetings/m1")
            assertEquals(listOf("more", "notetaker", "notetaker/meetings/m1"), m.routes.value)
            m.client.request("GET", "${m.screensUrl}/${m.route}", null)
            assertEquals("https://ai.dashapp.cloud/api/o/fresh/notetaker/screens/meetings/m1", portal.seen.last().url.toString())
            assertNull(m.openLink("/api/o/fresh/notetaker/meetings/m1/notes.md"))
            assertEquals(listOf("notes.md # Notes"), platform.opened)
            assertEquals("ai.dashapp.cloud", portal.seen.last().url.host)
            assertEquals("Bearer tok", portal.seen.last().headers["Authorization"])
            assertTrue(m.back())
            assertEquals("notetaker", m.route)
            assertTrue(m.back())
            assertEquals("more", m.route)
        }

    @Test
    fun filesOfThePortalAreFetchedWithTheSignInAndTheRestOpensInTheBrowser() =
        runTest {
            val portal = FakePortal().apply { on("GET /api/o/casa/employee/slips/1.pdf?x=1", "%PDF") }
            val platform = FakePlatform(brand, MemoryStore(mapOf(SecureStore.TOKEN to "tok")), portal.engine)
            val m = AppModel(platform)
            assertNull(m.openLink("https://pay.test/1"))
            assertNull(m.openLink("/api/o/casa/employee/slips/1.pdf?x=1"))
            assertEquals(listOf("https://pay.test/1", "1.pdf %PDF"), platform.opened)
            assertEquals("Bearer tok", portal.seen.last().headers["Authorization"])
            assertEquals("The file could not be opened. Try again.", m.openLink("/api/gone.pdf"))
            portal.offline = true
            assertEquals("The file could not be opened. Try again.", m.openLink("/api/gone.pdf"))
        }
}
