package cloud.dashapp.tracker

import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

sealed interface Phase {
    data object Starting : Phase

    /** Signed out; [message] says why when it was not the person's choice. */
    data class SignedOut(
        val message: String? = null,
    ) : Phase

    /** Waiting for the person to allow this phone in the browser; [userCode] is shown in large letters. */
    data class Pairing(
        val userCode: String,
        val portalUrl: String,
    ) : Phase

    /** The workspace's consent text, shown before anything is recorded; [problem] when the answer failed. */
    data class Consent(
        val doc: ConsentDoc,
        val problem: String? = null,
    ) : Phase

    data object Ready : Phase
}

/** The bottom bar. */
enum class Tab(
    val label: String,
) {
    Today("Today"),
    Records("Records"),
    Report("Report"),
    Messages("Messages"),
    Settings("Settings"),
}

/** What the dashboard shows about recording. */
data class Tracking(
    val state: RecState = RecState.Stopped,
    val pauseReason: String? = null,
    val project: String? = null,
    val task: String? = null,
    val startedAt: Long? = null,
    val openActiveMs: Long = 0,
)

/**
 * The app's state: sign-in, consent, recording and every tab. Plain logic over [DeviceApi], a [Recorder] and the
 * [Platform], so every rule is unit-tested; the composables only draw it and call these functions.
 */
@Suppress("TooManyFunctions", "LargeClass") // one small function per thing the person can do
class AppModel(
    val platform: Platform,
    base: String = Config.BASE_URL,
) {
    private val store = platform.store
    val api = DeviceApi(platform.engine, store, platform.facts.appVersion, platform.facts.platform, ::expired, base)
    val recorder = Recorder(store, ::newId) { bound -> randomInt(bound) }

    /** The person's own recorded time, for the dashboard, the records and the report. */
    val history = History(api) { beatFlow.value?.today?.day.orEmpty() }

    /** Where the person is while they record, when the organization asks for it. */
    val places = Places(api, platform, ::newId)

    private val phaseFlow = MutableStateFlow<Phase>(Phase.Starting)
    val phase: StateFlow<Phase> = phaseFlow.asStateFlow()

    private val tabFlow = MutableStateFlow(Tab.Today)
    val tab: StateFlow<Tab> = tabFlow.asStateFlow()

    private val beatFlow = MutableStateFlow<Beat?>(null)
    val beat: StateFlow<Beat?> = beatFlow.asStateFlow()

    private val trackingFlow = MutableStateFlow(Tracking())
    val tracking: StateFlow<Tracking> = trackingFlow.asStateFlow()

    /** One line for the person: why recording stopped or did not start, a capture refused, a sync problem. */
    private val statusFlow = MutableStateFlow<String?>(null)
    val status: StateFlow<String?> = statusFlow.asStateFlow()

    private val projectsFlow = MutableStateFlow(Projects())
    val projects: StateFlow<Projects> = projectsFlow.asStateFlow()

    private val attendanceFlow = MutableStateFlow<Attendance?>(null)
    val attendance: StateFlow<Attendance?> = attendanceFlow.asStateFlow()

    private val messagesFlow = MutableStateFlow(Messages())
    val messages: StateFlow<Messages> = messagesFlow.asStateFlow()

    private val noticesFlow = MutableStateFlow<List<Notice>>(emptyList())
    val notices: StateFlow<List<Notice>> = noticesFlow.asStateFlow()

    private val claimsFlow = MutableStateFlow<List<Claim>>(emptyList())
    val claims: StateFlow<List<Claim>> = claimsFlow.asStateFlow()

    private val updateFlow = MutableStateFlow<Update?>(null)
    val update: StateFlow<Update?> = updateFlow.asStateFlow()

    private val themeFlow =
        MutableStateFlow(store[SecureStore.THEME]?.let { t -> ThemeMode.entries.firstOrNull { it.name == t } } ?: ThemeMode.System)
    val theme: StateFlow<ThemeMode> = themeFlow.asStateFlow()

    private val lookFlow = MutableStateFlow(Look.entries.firstOrNull { it.id == store[SecureStore.LOOK] } ?: Look.Dash)

    /** The colours the person chose: DashApp's own, or the same pages in another colour. */
    val look: StateFlow<Look> = lookFlow.asStateFlow()

    private val soundFlow = MutableStateFlow(store[SecureStore.SOUND] != "off")
    val sound: StateFlow<Boolean> = soundFlow.asStateFlow()

    private val barFlow = MutableStateFlow(store[SecureStore.PROGRESS] == "bar")

    /** The day's progress as a bar in place of a ring. */
    val progressBar: StateFlow<Boolean> = barFlow.asStateFlow()

    private val sentFlow = MutableStateFlow<Long?>(null)

    /** When recorded time last reached the portal. */
    val lastSent: StateFlow<Long?> = sentFlow.asStateFlow()

    private val waitingFlow = MutableStateFlow(0)

    /** Pieces of time that still wait to be sent. */
    val waiting: StateFlow<Int> = waitingFlow.asStateFlow()

    private var pairingAttempt = 0
    private var lastAllowed = 0L
    private var lastBeat = 0L

    // Sign-in

    /** Restores the saved sign-in, if any. */
    suspend fun start() {
        // A new screen over a model that already runs (Android keeps one per process) changes nothing.
        if (phaseFlow.value != Phase.Starting) return
        if (store[SecureStore.TOKEN] == null) {
            phaseFlow.value = Phase.SignedOut()
        } else {
            afterSignIn()
        }
    }

    /**
     * Starts the browser sign-in (device API section 3): the phone gets a code, the browser opens the organization's
     * login page, and the app asks for its token until the person allowed this phone there. Answers field errors.
     */
    suspend fun signIn(link: String): FieldErrors {
        val errors = Forms.login(link)
        if (errors.isNotEmpty()) return errors
        val login = link.trim().lowercase().ifEmpty { null }
        val verifier = Ids.verifier(platform::randomBytes)
        val f = platform.facts
        val facts = DeviceFacts(f.name, f.platform, f.appVersion, machineId(), f.osName, f.osVersion, f.locale, f.timeZone)
        val pairing =
            when (val r = api.pair(PairBody(Ids.challenge(verifier), login = login, device = facts))) {
                is Res.Fail -> return mapOf("login" to r.message)
                is Res.Ok -> r.value
            }
        if (login != null) store[SecureStore.LOGIN] = login
        val attempt = ++pairingAttempt
        phaseFlow.value = Phase.Pairing(pairing.userCode, pairing.portalUrl)
        platform.openUrl(pairing.verifyUrl)
        poll(attempt, pairing, verifier)
        return emptyMap()
    }

    /** The saved organization link, to fill the sign-in form. */
    val savedLogin: String get() = store[SecureStore.LOGIN].orEmpty()

    private suspend fun poll(
        attempt: Int,
        pairing: Pairing,
        verifier: String,
    ) {
        var wait = pairing.pollSeconds
        while (attempt == pairingAttempt) {
            delay(wait.coerceAtLeast(1) * Recorder.SECOND)
            if (attempt != pairingAttempt) return
            when (val r = api.token(pairing.pairId, verifier)) {
                is Res.Ok ->
                    if (r.value.status == "connected" && r.value.token.isNotEmpty()) {
                        store[SecureStore.TOKEN] = r.value.token
                        if (r.value.org.login.isNotEmpty()) store[SecureStore.LOGIN] = r.value.org.login
                        pairingAttempt++
                        afterSignIn()
                        return
                    } else {
                        wait = r.value.pollSeconds
                    }
                is Res.Fail ->
                    if (!r.retry) {
                        pairingAttempt++
                        phaseFlow.value =
                            Phase.SignedOut(
                                when (r.status) {
                                    FORBIDDEN -> "This phone was not allowed. Start again if that was a mistake."
                                    GONE -> "The code ran out. Start again."
                                    else -> r.message
                                },
                            )
                        return
                    }
            }
        }
    }

    /** Stops waiting for the browser. */
    fun cancelPairing() {
        pairingAttempt++
        phaseFlow.value = Phase.SignedOut()
    }

    /** First heartbeat after sign-in: consent first, then the dashboard. */
    private suspend fun afterSignIn() {
        heartbeat()
        if (store[SecureStore.TOKEN] == null) return
        val b = beatFlow.value
        if (b == null) {
            // Offline at start: the saved sign-in stays, the dashboard says so.
            phaseFlow.value = Phase.Ready
            return
        }
        if (!b.consent.accepted) {
            loadConsent(null)
            return
        }
        phaseFlow.value = Phase.Ready
        loadProjects()
        loadAttendance()
    }

    // Consent

    private suspend fun loadConsent(problem: String?) {
        when (val r = api.consent()) {
            is Res.Ok -> phaseFlow.value = Phase.Consent(r.value, problem)
            is Res.Fail -> if (!r.signedOut) phaseFlow.value = Phase.SignedOut(r.message)
        }
    }

    /** Accepts the consent text shown; answers field errors (the name). */
    suspend fun accept(name: String): FieldErrors {
        val c = phaseFlow.value as? Phase.Consent ?: return emptyMap()
        val errors = Forms.consent(name, c.doc.nameRequired)
        if (errors.isNotEmpty()) return errors
        val r = api.answerConsent(ConsentBody(c.doc.version, "accept", name.trim().ifEmpty { null }))
        return when {
            r is Res.Fail && r.code == "consent-changed" -> {
                loadConsent("The text changed while you read it. Read the new one.")
                emptyMap()
            }
            r is Res.Fail -> r.fields.ifEmpty { mapOf("form" to r.message) }
            else -> {
                afterSignIn()
                emptyMap()
            }
        }
    }

    /** Declines: nothing is recorded; the person may accept later or sign out. */
    suspend fun decline() {
        val c = phaseFlow.value as? Phase.Consent ?: return
        api.answerConsent(ConsentBody(c.doc.version, "decline"))
        phaseFlow.value = c.copy(problem = "You declined. Nothing is recorded. You can accept later or sign out.")
    }

    /** Withdraws an accepted consent from Settings: recording stops at once, the text is asked again. */
    suspend fun withdraw() {
        val version = beatFlow.value?.consent?.version ?: return
        stopTracking("other")
        api.answerConsent(ConsentBody(version, "withdraw"))
        loadConsent(null)
    }

    // Heartbeat and the run loop

    /** Every second: counts time, takes due screenshots, syncs; every minute a heartbeat. Runs while the app runs. */
    suspend fun run() {
        while (true) {
            step()
            delay(Recorder.SECOND)
        }
    }

    /** One step of [run]. */
    suspend fun step() {
        val now = platform.now()
        if (phaseFlow.value != Phase.Ready) return
        if (now - lastBeat >= HEARTBEAT_MS) heartbeat()
        val tick = recorder.tick(now, platform.inUse())
        if (tick.autoPaused) statusFlow.value = "Paused: the phone was not used for a while. Start again when you are back."
        if (tick.pauseSoon) platform.remind("Recording pauses in a minute, because the phone is not in use.")
        if (recorder.state == RecState.Recording && lastAllowed > 0 && now - lastAllowed > OFFLINE_LIMIT_MS) {
            recorder.pause(now, "offline", "other")
            statusFlow.value = "Paused: no connection for 24 hours. Recording goes on once the tracker is reached."
        }
        if (tick.shot) takeShot(now)
        if (recorder.state == RecState.Recording) places.step(now, recorder.settings.location)
        if (tick.sync || tick.autoPaused) sync()
        refreshTracking()
    }

    /** Asks the server what is allowed and applies it (device API section 4). */
    suspend fun heartbeat() {
        val now = platform.now()
        lastBeat = now
        val body = BeatBody(now, recorder.state.wire, recorder.session?.id, recorder.waiting)
        val b = api.heartbeat(body).orNull() ?: return
        beatFlow.value = b
        recorder.apply(b.settings, b.today.endsAt)
        noticesFlow.value = b.notices
        if (b.mayRecord.ok) lastAllowed = now
        if (recorder.state != RecState.Stopped) obey(b, now)
        if (recorder.hasWaiting) sync()
        refreshTracking()
    }

    private fun obey(
        b: Beat,
        now: Long,
    ) {
        val ended = b.session?.takeIf { it.id == recorder.session?.id && it.endedAt != null }
        when {
            !b.mayRecord.ok -> {
                stopTracking("other", now)
                statusFlow.value = b.mayRecord.message ?: "Recording is not allowed right now."
            }
            ended != null -> {
                stopTracking("other", now)
                statusFlow.value =
                    if (ended.endReason == "other-device") "You started on another device, so this phone stopped." else "The tracker ended this session."
            }
            recorder.state == RecState.Paused && recorder.pauseReason == "offline" -> recorder.resume(now)
        }
    }

    /** Sends what is waiting; refused items are dropped (their answer is final) and said. */
    suspend fun sync() {
        val body = recorder.pending(platform.now()) ?: return
        val answer = api.sync(body).orNull() ?: return
        sentFlow.value = platform.now()
        val refused = recorder.settle(answer)
        refused.firstOrNull()?.message?.let { statusFlow.value = it }
        answer.today?.let { t -> beatFlow.value = beatFlow.value?.copy(today = t) }
    }

    // Recording

    /**
     * Starts tracking on the chosen project and task. With screenshots asked for, the system's capture prompt comes
     * first, every session: declined, tracking does not start and the app says why (as the desktop app would refuse to
     * record without the screen permission).
     */
    suspend fun startTracking(
        project: String?,
        task: String?,
    ) {
        val b = beatFlow.value
        if (b == null || !b.mayRecord.ok) {
            statusFlow.value = b?.mayRecord?.message ?: "The tracker could not be reached. Check your connection."
            return
        }
        val wantsShots = b.settings.screenshots.perInterval > 0 && platform.capabilities.screenshots
        if (wantsShots && !platform.allowScreenCapture()) {
            statusFlow.value = "Tracking did not start: your organization takes screenshots, and the screen capture was not allowed."
            return
        }
        recorder.shotsAllowed = wantsShots
        // Refusing the place does not stop the work: the organization's page then simply shows none.
        if (b.settings.location.enabled) platform.allowPlace()
        recorder.start(platform.now(), project, task)
        places.begin()
        statusFlow.value = null
        platform.keepAlive(true, "Tracking time" + (projectName(project)?.let { " on $it" } ?: ""))
        sync()
        refreshTracking()
    }

    /** Stops tracking (the person's choice, or [reason] given by the app). */
    suspend fun stopTracking(reason: String = "stopped") {
        stopTracking(reason, platform.now())
        sync()
    }

    private fun stopTracking(
        reason: String,
        now: Long,
    ) {
        recorder.stop(now, reason)
        platform.keepAlive(false, "")
        refreshTracking()
    }

    /** Pauses until the person presses Resume; the project and task stay. */
    suspend fun pauseTracking() {
        recorder.pause(platform.now(), "you", "other")
        platform.keepAlive(false, "")
        refreshTracking()
        sync()
    }

    /** Goes on after a pause. After a stopped screen capture the system prompt comes again. */
    suspend fun resume() {
        val paused = recorder.session
        if (recorder.pauseReason == "capture" && paused != null) {
            recorder.stop(platform.now(), "other")
            startTracking(paused.project, paused.task)
            return
        }
        if (recorder.resume(platform.now())) {
            platform.keepAlive(true, "Tracking time")
            statusFlow.value = null
            sync()
        }
        refreshTracking()
    }

    /** Another project or task ends the session and starts a new one. */
    suspend fun switchTo(
        project: String?,
        task: String?,
    ) {
        if (recorder.state == RecState.Recording) {
            recorder.start(platform.now(), project, task)
            sync()
        }
        refreshTracking()
    }

    private suspend fun takeShot(now: Long) {
        val b = beatFlow.value ?: return
        val s = b.settings
        val corner = if (s.webcam.enabled && platform.capabilities.webcam) s.webcam.corner else null
        val shot = platform.capture(ShotSpec(s.screenshots.maxWidth, s.screenshots.quality, s.screenshots.blur, corner))
        if (shot == null) {
            statusFlow.value = "A screenshot could not be taken: the screen capture was stopped. Start tracking again to allow it."
            recorder.pause(now, "capture", "other")
            platform.keepAlive(false, "")
            return
        }
        platform.announceCapture(s.screenshots.sound && soundFlow.value)
        upload(now, shot)
    }

    /** Announces the picture, then sends the missing pieces (device API section 7). */
    private suspend fun upload(
        now: Long,
        shot: Shot,
    ) {
        val session = recorder.session ?: return
        val body =
            ShotBody(
                clientNow = platform.now(),
                id = newId(),
                session = session.id,
                takenAt = now,
                width = shot.width,
                height = shot.height,
                size = shot.bytes.size,
                sha256 = Sha256.hex(shot.bytes),
                blurred = shot.blurred,
                webcam = shot.webcam,
                thumb = shot.thumb?.let(Ids::base64),
            )
        var state = api.announceShot(body).orNull() ?: return
        val id = state.id.ifEmpty { body.id }
        while (!state.done && state.missing.isNotEmpty()) {
            val n = state.missing.first()
            val from = n * state.partBytes
            val part = shot.bytes.copyOfRange(from, minOf(shot.bytes.size, from + state.partBytes))
            state = api.shotPart(id, n, part).orNull() ?: return
        }
    }

    // Presence and attendance

    /** Working, lunch, break, meeting or away. Anything but working pauses recording; working resumes it. */
    suspend fun setPresence(
        state: String,
        note: String,
    ): FieldErrors {
        val errors = Forms.presence(note)
        if (errors.isNotEmpty()) return errors
        val r = api.presence(state, note.trim())
        if (r is Res.Fail) return r.fields.ifEmpty { mapOf("form" to r.message) }
        val now = platform.now()
        if (state != WORKING && recorder.state == RecState.Recording) recorder.pause(now, "presence", "other")
        if (state == WORKING && recorder.pauseReason == "presence") recorder.resume(now)
        beatFlow.value = beatFlow.value?.copy(presence = Presence(state, note.trim(), now))
        refreshTracking()
        return emptyMap()
    }

    suspend fun loadAttendance() {
        attendanceFlow.value = api.attendance().orNull()
    }

    /**
     * Marks today's attendance; the heartbeat then says whether recording may start. [withPlace] adds where the phone is:
     * when it does not say, the answer is under `place` and the person may mark without it.
     */
    suspend fun markAttendance(
        status: String,
        note: String,
        withPlace: Boolean = false,
    ): FieldErrors {
        val errors = Forms.attendance(status, note, attendanceFlow.value?.statuses.orEmpty())
        if (errors.isNotEmpty()) return errors
        val place =
            when {
                !withPlace -> null
                !platform.allowPlace() -> return mapOf("place" to "This phone does not let the app see your place.")
                else -> platform.place() ?: return mapOf("place" to "The phone does not know where it is. Is location switched on?")
            }
        return when (val r = api.markAttendance(AttendanceBody(status, note.trim().ifEmpty { null }, place))) {
            is Res.Fail -> r.fields.ifEmpty { mapOf("form" to r.message) }
            is Res.Ok -> {
                attendanceFlow.value = r.value
                heartbeat()
                if (place != null) places.load()
                emptyMap()
            }
        }
    }

    suspend fun loadProjects() {
        api.projects().orNull()?.let { projectsFlow.value = it }
    }

    private fun projectName(id: String?): String? = projectsFlow.value.projects.firstOrNull { it.id == id }?.name

    // Records, report

    /** Deletes one of the person's own screenshots while the organization allows it. */
    suspend fun deleteShot(id: String) {
        history.deleteShot(id)?.let { statusFlow.value = it }
    }

    /** Hands the days of the month shown to the phone's share sheet, as a table for a spreadsheet. */
    fun shareMonth() {
        val days = history.month.value?.days.orEmpty().filter { it.status != FUTURE }
        if (days.isNotEmpty()) platform.share("time-${history.reportMonth.take(MONTH_TEXT)}.csv", Figures.csv(days))
    }

    // Messages, notices, off-computer time

    suspend fun loadMessages() {
        api.messages().orNull()?.let { m ->
            messagesFlow.value = m
            m.messages.lastOrNull()?.let { if (m.unread > 0) api.read(it.at) }
        }
        api.notices().orNull()?.let { noticesFlow.value = it.notices }
    }

    suspend fun sendMessage(text: String): FieldErrors {
        val errors = Forms.message(text)
        if (errors.isNotEmpty()) return errors
        val r = api.send(newId(), text.trim())
        if (r is Res.Fail) return r.fields.ifEmpty { mapOf("text" to r.message) }
        loadMessages()
        return emptyMap()
    }

    /** The notice was shown: it leaves the heartbeat. */
    suspend fun seen(id: String) {
        api.seen(id)
        noticesFlow.value = noticesFlow.value.map { if (it.id == id) it.copy(seen = true) else it }
    }

    suspend fun loadClaims() {
        api.claims().orNull()?.let { claimsFlow.value = it.claims }
    }

    @Suppress("LongParameterList")
    suspend fun addClaim(
        day: String,
        from: String,
        minutes: String,
        reason: String,
        note: String,
        project: String? = null,
        task: String? = null,
    ): FieldErrors {
        val settings = beatFlow.value?.settings ?: Settings()
        val today = beatFlow.value?.today?.day.orEmpty()
        val errors = Forms.claim(day, from, minutes, reason, note, today, settings.offComputer.reasons)
        if (errors.isNotEmpty()) return errors
        val body = ClaimBody(newId(), day.trim(), from.trim(), minutes.trim().toInt(), reason, note.trim(), project, task)
        val r = api.claim(body)
        if (r is Res.Fail) return r.fields.ifEmpty { mapOf("form" to r.message) }
        loadClaims()
        return emptyMap()
    }

    suspend fun withdrawClaim(id: String) {
        val r = api.withdraw(id)
        if (r is Res.Fail) statusFlow.value = r.message
        loadClaims()
    }

    // Settings

    suspend fun setTimeZone(zone: String): FieldErrors {
        val errors = Forms.timeZone(zone)
        if (errors.isNotEmpty()) return errors
        val r = api.timeZone(zone.trim())
        if (r is Res.Fail) return r.fields.ifEmpty { mapOf("timeZone" to r.message) }
        heartbeat()
        return emptyMap()
    }

    suspend fun checkUpdate() {
        updateFlow.value = api.update(platform.facts.appVersion).orNull()
    }

    fun setTheme(mode: ThemeMode) {
        themeFlow.value = mode
        store[SecureStore.THEME] = mode.name
    }

    fun setLook(look: Look) {
        lookFlow.value = look
        store[SecureStore.LOOK] = look.id
    }

    /** This phone's own mute of the capture sound; the notification shows either way. */
    fun setSound(on: Boolean) {
        soundFlow.value = on
        store[SecureStore.SOUND] = if (on) null else "off"
    }

    fun setProgressBar(on: Boolean) {
        barFlow.value = on
        store[SecureStore.PROGRESS] = if (on) "bar" else null
    }

    fun select(tab: Tab) {
        tabFlow.value = tab
    }

    /** Opens the person's own page in the portal (reports, who looked at them). */
    fun openPortal() {
        val org = beatFlow.value?.org?.slug.orEmpty()
        platform.openUrl(if (org.isEmpty()) Config.BASE_URL else "${Config.BASE_URL}/o/$org/my-time")
    }

    /** Sends what is waiting, ends the session and the token, and forgets the token even when offline. */
    suspend fun signOut() {
        stopTracking("quit", platform.now())
        sync()
        api.signOut()
        clear(null)
    }

    private fun clear(message: String?) {
        store[SecureStore.TOKEN] = null
        recorder.stop(platform.now(), "quit")
        platform.keepAlive(false, "")
        beatFlow.value = null
        tabFlow.value = Tab.Today
        history.forget()
        places.forget()
        refreshTracking()
        phaseFlow.value = Phase.SignedOut(message)
    }

    /** A 401: the token ended. What is waiting stays queued for the same person's next sign-in. */
    private fun expired(message: String) {
        if (phaseFlow.value !is Phase.SignedOut) clear(message)
    }

    private fun refreshTracking() {
        val s = recorder.session
        waitingFlow.value = recorder.waiting.intervals
        trackingFlow.value =
            Tracking(recorder.state, recorder.pauseReason, s?.project, s?.task, s?.startedAt, recorder.openActiveMs)
    }

    private fun machineId(): String = store[SecureStore.MACHINE] ?: newId().also { store[SecureStore.MACHINE] = it }

    private fun newId(): String = Ids.uuid(platform::randomBytes)

    @Suppress("MagicNumber")
    private fun randomInt(bound: Int): Int {
        if (bound <= 0) return 0
        val b = platform.randomBytes(4)
        val n = (b[0].toInt() and 0x7f shl 24) or (b[1].toInt() and 0xff shl 16) or (b[2].toInt() and 0xff shl 8) or (b[3].toInt() and 0xff)
        return n % bound
    }

    companion object {
        const val WORKING = "working"

        /** The status of a day that has not come yet. */
        const val FUTURE = "future"
        private const val MONTH_TEXT = 7
        val PRESENCE = listOf("working", "lunch", "break", "meeting", "away")
        private const val FORBIDDEN = 403
        private const val GONE = 410
        private const val HEARTBEAT_MS = 60_000L
        private const val OFFLINE_LIMIT_MS = 24 * 60 * 60_000L
    }
}
