package cloud.dashapp.tracker

import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val CONNECTED =
    """{"status":"connected","token":"dtk_abc","device":{"id":"d1","name":"Pixel 8"},
    "person":{"email":"ana@acme.example","name":"Ana Silva","timeZone":"Asia/Kolkata"},"org":{"slug":"acme","name":"Acme","login":"acme-team"}}"""
private const val PAIRED =
    """{"pairId":"p4","userCode":"BCDF-2345","verifyUrl":"https://app.dashapp.cloud/login/acme?next=x","portalUrl":"https://tracker.dashapp.cloud/connect","pollSeconds":1}"""

/** A portal where Ana is signed in and accepted the consent. */
private fun ready(extra: FakePortal.() -> Unit = {}): FakePortal =
    FakePortal().apply {
        on("POST /heartbeat", beat())
        on("GET /projects", PROJECTS)
        on("GET /attendance", ATTENDANCE)
        extra()
    }

private fun model(
    portal: FakePortal,
    platform: FakePlatform = FakePlatform(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc"))),
) = AppModel(platform)

class AppModelTest {
    @Test
    fun aPhoneSignsInInTheBrowserThenAcceptsTheConsent() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("POST /pair", PAIRED, 201)
                    on("POST /token", """{"status":"pending","pollSeconds":1}""")
                    then("POST /token", CONNECTED)
                    on("POST /heartbeat", beat(accepted = false))
                    on("GET /consent", CONSENT)
                    on("POST /consent", """{"error":"Type your name.","code":"invalid","fields":{"name":"Type it."}}""", 422)
                    on("GET /projects", PROJECTS)
                    on("GET /attendance", ATTENDANCE)
                }
            val platform = FakePlatform(portal.engine)
            val m = AppModel(platform)
            m.start()
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertEquals(setOf("login"), m.signIn("a b").keys)
            assertEquals(emptyMap(), m.signIn(" Acme "))
            assertEquals(listOf("https://app.dashapp.cloud/login/acme?next=x"), platform.opened)
            assertEquals("dtk_abc", platform.store[SecureStore.TOKEN])
            assertEquals("acme-team", m.savedLogin, "the organization's own link is kept for the next sign-in")
            val pair = portal.bodyOf("POST /pair")
            assertTrue(""""login":"acme"""" in pair && """"platform":"android"""" in pair && "machineId" in pair, pair)
            assertTrue(portal.seen.first().headers["x-tracker-platform"] == "android" && portal.seen.first().headers["x-device-api"] == "1")
            assertTrue(""""codeVerifier"""" in portal.bodyOf("POST /token"))
            val consent = m.phase.value as Phase.Consent
            assertEquals(listOf("1 screenshot every 10 minutes."), consent.doc.facts.map { it.text })
            assertEquals(setOf("name"), m.accept(" ").keys, "a name is required")
            assertEquals(mapOf("name" to "Type it."), m.accept("Ana Silva"))
            portal.on("POST /consent", """{"error":"Changed","code":"consent-changed"}""", 409)
            assertEquals(emptyMap(), m.accept("Ana Silva"))
            assertEquals("The text changed while you read it. Read the new one.", (m.phase.value as Phase.Consent).problem)
            portal.on("POST /consent", """{"error":"Nope","code":"off"}""", 403)
            assertEquals(mapOf("form" to "Nope"), m.accept("Ana Silva"))
            portal.on("POST /consent", """{"accepted":false}""")
            m.decline()
            assertTrue((m.phase.value as Phase.Consent).problem!!.startsWith("You declined."))
            portal.on("POST /consent", """{"accepted":true,"acceptedAt":1}""")
            portal.on("POST /heartbeat", beat())
            assertEquals(emptyMap(), m.accept("Ana Silva"))
            assertEquals(Phase.Ready, m.phase.value)
            assertEquals("Website", m.projects.value.projects.single().name)
            assertTrue(m.attendance.value!!.asked)
            assertEquals(emptyMap(), m.accept("x"), "nothing to accept once ready")
            m.decline()
        }

    @Test
    fun aSignInCanBeRefusedRunOutOrCancelled() =
        runTest {
            val portal = FakePortal().apply { on("POST /pair", PAIRED, 201) }
            val m = AppModel(FakePlatform(portal.engine))
            portal.on("POST /token", """{"error":"No.","code":"denied"}""", 403)
            m.signIn("")
            assertEquals(Phase.SignedOut("This phone was not allowed. Start again if that was a mistake."), m.phase.value)
            portal.on("POST /token", """{"error":"Gone.","code":"expired"}""", 410)
            m.signIn("")
            assertEquals(Phase.SignedOut("The code ran out. Start again."), m.phase.value)
            portal.on("POST /token", """{"error":"Bad verifier.","code":"bad-verifier"}""", 400)
            m.signIn("")
            assertEquals(Phase.SignedOut("Bad verifier."), m.phase.value)
            portal.on("POST /pair", """{"error":"Update the app.","code":"update-required"}""", 426)
            assertEquals(mapOf("login" to "Update the app."), m.signIn(""))
            m.cancelPairing()
            assertEquals(Phase.SignedOut(), m.phase.value)
        }

    @Test
    fun aPausedPollStopsWhenCancelled() =
        runTest {
            val portal =
                FakePortal().apply {
                    on("POST /pair", PAIRED, 201)
                    on("POST /token", """{"error":"Busy"}""", 503)
                }
            val m = AppModel(FakePlatform(portal.engine))
            val job = backgroundScope.launch { m.signIn("") }
            testScheduler.advanceTimeBy(3_500)
            assertEquals("BCDF-2345", (m.phase.value as Phase.Pairing).userCode)
            m.cancelPairing()
            job.join()
            assertTrue(portal.count("POST /token") >= 2, "a 503 is tried again until cancelled")
            assertEquals(Phase.SignedOut(), m.phase.value)
        }

    @Test
    fun recordingStartsWithTheCapturePromptAndSendsItsWork() =
        runTest {
            val portal =
                ready {
                    on("POST /screenshots", """{"id":"x","partBytes":128,"missing":[0,1,2],"done":false}""")
                }
            val platform = FakePlatform(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")))
            val m = model(portal, platform)
            m.start()
            assertEquals(Phase.Ready, m.phase.value)
            platform.allowCapture = false
            m.startTracking("p1", "t1")
            assertTrue(m.status.value!!.startsWith("Tracking did not start"))
            assertEquals(RecState.Stopped, m.tracking.value.state)
            platform.allowCapture = true
            m.startTracking("p1", "t1")
            assertEquals(RecState.Recording, m.tracking.value.state)
            assertEquals(listOf("on Tracking time on Website"), platform.alive)
            assertTrue(""""project":"p1"""" in portal.bodyOf("POST /sync"))
            // Five minutes in: the screenshot moment, in pieces of 128 bytes.
            portal.then("POST /screenshots/x/parts/0", """{"id":"x","partBytes":128,"missing":[1,2],"done":false}""")
            for (i in 1..300) {
                platform.clock += Recorder.SECOND
                m.step()
            }
            assertEquals(listOf(ShotSpec(1280, 80, false, "bottom-right")), platform.specs)
            assertEquals(listOf(true), platform.announced)
            assertTrue(""""webcam":true""" in portal.bodyOf("POST /screenshots"))
            assertEquals(1, portal.count("POST /screenshots/x/parts/0"))
            assertEquals(1, portal.count("POST /screenshots/x/parts/1"), "a refused piece ends the upload")
            assertTrue(portal.count("POST /heartbeat") >= 2, "a heartbeat every minute")
            m.setSound(false)
            assertFalse(m.sound.value)
            assertEquals("off", platform.store[SecureStore.SOUND])
            m.setSound(true)
            // The screen capture stopped (the person stopped sharing): recording pauses and says why.
            platform.shot = null
            for (i in 1..600) {
                platform.clock += Recorder.SECOND
                m.step()
            }
            assertEquals(RecState.Paused, m.tracking.value.state)
            assertTrue(m.status.value!!.startsWith("A screenshot could not be taken"))
            m.resume()
            assertEquals(RecState.Recording, m.tracking.value.state)
            m.switchTo(null, null)
            assertNull(m.tracking.value.project)
            m.stopTracking()
            assertEquals(RecState.Stopped, m.tracking.value.state)
            assertEquals("off", platform.alive.last())
            m.switchTo("p1", null)
            assertEquals(RecState.Stopped, m.tracking.value.state, "choosing a project does not start recording")
        }

    @Test
    fun theHeartbeatDecidesWhetherToRecord() =
        runTest {
            val portal = ready()
            val platform =
                FakePlatform(
                    portal.engine,
                    MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")),
                    Capabilities(background = false, screenshots = false, webcam = false),
                )
            val m = model(portal, platform)
            m.start()
            m.startTracking(null, null)
            assertEquals(RecState.Recording, m.tracking.value.state, "no capture prompt where the system has none")
            assertTrue(platform.specs.isEmpty())
            // Another device started: this one stops and says so.
            val id = m.recorder.session!!.id
            portal.on("POST /heartbeat", beat(extra = ""","session":{"id":"$id","endedAt":5,"endReason":"other-device"}"""))
            m.heartbeat()
            assertEquals(RecState.Stopped, m.tracking.value.state)
            assertEquals("You started on another device, so this phone stopped.", m.status.value)
            portal.on("POST /heartbeat", beat())
            m.heartbeat()
            m.startTracking(null, null)
            val other = m.recorder.session!!.id
            portal.on("POST /heartbeat", beat(extra = ""","session":{"id":"$other","endedAt":5,"endReason":"access"}"""))
            m.heartbeat()
            assertEquals("The tracker ended this session.", m.status.value)
            // Not allowed (attendance first): recording does not start, and stops when running.
            portal.on("POST /heartbeat", beat())
            m.heartbeat()
            m.startTracking(null, null)
            portal.on("POST /heartbeat", beat(ok = false))
            m.heartbeat()
            assertEquals(RecState.Stopped, m.tracking.value.state)
            assertEquals("Mark your attendance first.", m.status.value)
            m.startTracking(null, null)
            assertEquals("Mark your attendance first.", m.status.value)
            // Offline for a day: recording pauses, and goes on with the next heartbeat that allows it.
            portal.on("POST /heartbeat", beat())
            m.heartbeat()
            m.startTracking(null, null)
            portal.offline = true
            platform.clock += 25 * 60 * 60_000L
            m.step()
            assertEquals(RecState.Paused to "offline", m.tracking.value.state to m.tracking.value.pauseReason)
            portal.offline = false
            m.heartbeat()
            assertEquals(RecState.Recording, m.tracking.value.state)
            // A long time out of use pauses by itself.
            platform.using = false
            repeat(16) {
                platform.clock += 60_000
                m.step()
            }
            assertTrue(m.status.value!!.startsWith("Paused: the phone was not used"))
        }

    @Test
    fun presenceAttendanceAndTheTabs() =
        runTest {
            val portal =
                ready {
                    on("POST /presence", """{"presence":{"state":"lunch","note":"","since":1}}""")
                    on("POST /attendance", ATTENDANCE.replace(""""marked":false""", """"marked":true"""))
                    on("GET /day?day=$TODAY", DAY)
                    on("POST /screenshots/sh1/delete", """{"deleted":true}""")
                    on("GET /days?from=2026-09-01&to=2026-09-30", DAYS)
                    on("GET /days?from=2026-08-01&to=2026-08-31", DAYS)
                    on("GET /earnings", EARNINGS)
                    on("GET /messages", MESSAGES)
                    on("POST /messages/read", "{}")
                    on("GET /notices", """{"notices":[{"id":"n1","title":"Maintenance","text":"Tonight.","at":1}]}""")
                    on("POST /notices/n1/seen", "{}")
                    on("POST /messages", """{"message":{"id":"m2","text":"Hi"}}""")
                    on("GET /claims", CLAIMS)
                    on("POST /claims", """{"claim":{"id":"c2"}}""")
                    on("POST /claims/c1/withdraw", """{"error":"Already decided.","code":"decided"}""", 409)
                    on("POST /time-zone", """{"timeZone":"Europe/Lisbon"}""")
                    on("GET /update?platform=android&arch=universal&version=1.0.0", """{"available":true,"version":"1.1.0","file":{"url":"https://x/app.apk"}}""")
                    on("POST /sign-out", "{}")
                }
            val platform = FakePlatform(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")))
            val m = model(portal, platform)
            val h = m.history
            h.loadDay()
            assertNull(h.day.value, "no day before the first heartbeat")
            h.stepDay(1)
            h.loadMonth()
            assertNull(h.month.value)
            h.loadRecent()
            h.loadToday()
            m.shareMonth()
            assertTrue(platform.shared.isEmpty())
            m.start()
            m.startTracking("p1", null)
            assertEquals(setOf("note"), m.setPresence("lunch", "x".repeat(141)).keys)
            assertEquals(emptyMap(), m.setPresence("lunch", "Back at 2"))
            assertEquals(RecState.Paused to "presence", m.tracking.value.state to m.tracking.value.pauseReason)
            assertEquals("lunch", m.beat.value!!.presence.state)
            assertEquals(emptyMap(), m.setPresence(AppModel.WORKING, ""))
            assertEquals(RecState.Recording, m.tracking.value.state)
            portal.on("POST /presence", """{"error":"Off","code":"off"}""", 403)
            assertEquals(mapOf("form" to "Off"), m.setPresence("away", ""))
            assertEquals(setOf("status"), m.markAttendance("", "").keys)
            assertEquals(emptyMap(), m.markAttendance("remote", "Back at noon"))
            assertTrue(m.attendance.value!!.marked)
            portal.on("POST /attendance", """{"error":"Not today","code":"day-off"}""", 403)
            assertEquals(mapOf("form" to "Not today"), m.markAttendance("remote", ""))
            h.loadDay()
            assertEquals(TODAY, h.recordsDay)
            assertEquals("Homepage", h.day.value!!.sessions.single().task)
            m.deleteShot("sh1")
            assertTrue(h.day.value!!.screenshots.isEmpty())
            m.deleteShot("sh2")
            assertTrue(m.status.value!!.startsWith("No route"))
            h.loadMonth()
            assertEquals("2026-09-01", h.reportMonth)
            assertEquals(92, h.month.value!!.total.activity)
            assertEquals(20.0, h.earnings.value!!.today.amount)
            m.shareMonth()
            assertEquals("time-2026-09.csv", platform.shared.single().first)
            assertTrue("$TODAY,short,,2.00,2.00,0.00,0.00,8.00,92" in platform.shared.single().second, platform.shared.single().second)
            h.loadMonth(-1)
            assertEquals("2026-08-01", h.reportMonth)
            h.showMonth(TODAY)
            assertEquals("2026-09-01", h.reportMonth)
            m.loadMessages()
            assertEquals("Hello", m.messages.value.messages.single().text)
            assertEquals(1, portal.count("POST /messages/read"))
            m.seen("n1")
            assertTrue(m.notices.value.single().seen)
            assertEquals(setOf("text"), m.sendMessage(" ").keys)
            assertEquals(emptyMap(), m.sendMessage("Hi"))
            portal.on("POST /messages", """{"error":"Too long"}""", 422)
            assertEquals(mapOf("text" to "Too long"), m.sendMessage("Hi"))
            m.loadClaims()
            assertEquals("Visit", m.claims.value.single().note)
            assertEquals(setOf("note"), m.addClaim(TODAY, "", "30", "meeting", "ab").keys)
            assertEquals(emptyMap(), m.addClaim(TODAY, "09:00", "30", "meeting", "Visit at Globex"))
            assertTrue(""""minutes":30""" in portal.bodyOf("POST /claims"))
            portal.on("POST /claims", """{"error":"Too much","fields":{"minutes":"At most 16 hours a day."}}""", 422)
            assertEquals(mapOf("minutes" to "At most 16 hours a day."), m.addClaim(TODAY, "", "30", "meeting", "Visit"))
            m.withdrawClaim("c1")
            assertEquals("Already decided.", m.status.value)
            assertEquals(setOf("timeZone"), m.setTimeZone("no zone").keys)
            assertEquals(emptyMap(), m.setTimeZone("Europe/Lisbon"))
            portal.on("POST /time-zone", """{"error":"Unknown"}""", 422)
            assertEquals(mapOf("timeZone" to "Unknown"), m.setTimeZone("Mars/Base"))
            m.checkUpdate()
            assertEquals("1.1.0", m.update.value!!.version)
            m.setTheme(ThemeMode.Dark)
            assertEquals("Dark", platform.store[SecureStore.THEME])
            assertEquals(ThemeMode.Dark, AppModel(platform).theme.value)
            m.setLook(Look.Ocean)
            assertEquals(Look.Ocean, AppModel(platform).look.value)
            m.setProgressBar(true)
            assertTrue(AppModel(platform).progressBar.value)
            m.setProgressBar(false)
            assertNull(platform.store[SecureStore.PROGRESS])
            m.select(Tab.Report)
            assertEquals(Tab.Report, m.tab.value)
            m.openPortal()
            assertEquals("https://tracker.dashapp.cloud/o/acme/my-time", platform.opened.last())
            m.signOut()
            assertEquals(Phase.SignedOut(), m.phase.value)
            assertNull(platform.store[SecureStore.TOKEN])
            assertEquals(Tab.Today, m.tab.value)
            assertNull(h.month.value, "the next person sees nothing of this one")
            assertEquals("", h.recordsDay)
            m.openPortal()
            assertEquals("https://tracker.dashapp.cloud", platform.opened.last())
            assertEquals(1, portal.count("POST /sign-out"))
        }

    @Test
    fun aPersonPausesAndIsToldBeforeRecordingPausesItself() =
        runTest {
            val portal = ready()
            val platform = FakePlatform(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")))
            val m = model(portal, platform)
            m.start()
            m.startTracking("p1", null)
            assertEquals(platform.clock, m.lastSent.value)
            platform.clock += 60_000
            portal.offline = true
            m.pauseTracking()
            assertEquals(RecState.Paused to "you", m.tracking.value.state to m.tracking.value.pauseReason)
            assertEquals("off", platform.alive.last())
            assertEquals(1, m.waiting.value, "the minute waits until the portal answers")
            portal.offline = false
            m.resume()
            assertEquals(RecState.Recording to "p1", m.tracking.value.state to m.tracking.value.project)
            assertEquals(0, m.waiting.value)
            platform.using = false
            repeat(15) {
                platform.clock += 60_000
                m.step()
            }
            assertEquals(listOf("Recording pauses in a minute, because the phone is not in use."), platform.reminders)
            assertEquals(RecState.Paused, m.tracking.value.state)
        }

    @Test
    fun anEndedTokenSignsOutAndConsentCanBeWithdrawn() =
        runTest {
            val portal =
                ready {
                    on("POST /consent", """{"accepted":false}""")
                    on("GET /consent", CONSENT)
                }
            val m = model(portal)
            m.start()
            m.withdraw()
            assertTrue(m.phase.value is Phase.Consent)
            portal.on("POST /heartbeat", """{"error":"This device was removed.","code":"revoked"}""", 401)
            m.heartbeat()
            assertEquals(Phase.SignedOut("This device was removed."), m.phase.value)
            m.heartbeat()
            m.withdraw()
            // Offline at start: the saved sign-in stays, the dashboard says so.
            val offline = FakePortal().apply { offline = true }
            val o = model(offline)
            o.start()
            assertEquals(Phase.Ready, o.phase.value)
            o.start()
            o.startTracking(null, null)
            assertEquals("The tracker could not be reached. Check your connection.", o.status.value)
            o.loadMessages()
            o.loadClaims()
            o.loadProjects()
            // A consent text that cannot be read signs out with the reason.
            val broken =
                FakePortal().apply {
                    on("POST /heartbeat", beat(accepted = false))
                    on("GET /consent", """{"error":"Not now"}""", 500)
                }
            val b = model(broken)
            b.start()
            assertEquals(Phase.SignedOut("Not now"), b.phase.value)
            // An answer the app cannot read is a problem of its own.
            val odd = FakePortal().apply { on("POST /heartbeat", """{"serverNow":"soon"}""") }
            val api = DeviceApi(odd.engine, MemoryStore(), "1.0.0", "android")
            assertEquals("bad-answer", (api.heartbeat(BeatBody(1, "stopped")) as Res.Fail).code)
            api.close()
        }
}
