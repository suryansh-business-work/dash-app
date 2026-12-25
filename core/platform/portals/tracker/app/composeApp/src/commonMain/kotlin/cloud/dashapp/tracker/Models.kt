package cloud.dashapp.tracker

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** Answers ignore fields this version does not know; requests leave out what is not set (the server refuses unknown fields). */
val TrackerJson =
    Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
        coerceInputValues = true
    }

// Sign-in (device API section 3)

@Serializable
data class DeviceFacts(
    val name: String,
    val platform: String,
    val appVersion: String,
    val machineId: String,
    val osName: String? = null,
    val osVersion: String? = null,
    val locale: String? = null,
    val timeZone: String? = null,
)

@Serializable
data class PairBody(
    val codeChallenge: String,
    val codeChallengeMethod: String = "S256",
    val login: String? = null,
    val device: DeviceFacts,
)

@Serializable
data class Pairing(
    val pairId: String,
    val userCode: String,
    val verifyUrl: String,
    val portalUrl: String = "",
    val expiresAt: Long = 0,
    val pollSeconds: Int = 3,
)

@Serializable
data class Person(
    val email: String = "",
    val name: String = "",
    val timeZone: String = "",
)

@Serializable
data class Org(
    val slug: String = "",
    val name: String = "",
    val login: String = "",
)

@Serializable
data class TokenAnswer(
    val status: String = "",
    val pollSeconds: Int = 3,
    val token: String = "",
    val person: Person = Person(),
    val org: Org = Org(),
    val portalUrl: String = "",
)

// Heartbeat (section 4)

@Serializable
data class Waiting(
    val intervals: Int = 0,
    val screenshots: Int = 0,
)

@Serializable
data class BeatBody(
    val clientNow: Long,
    val state: String,
    val sessionId: String? = null,
    val waiting: Waiting = Waiting(),
)

@Serializable
data class MayRecord(
    val ok: Boolean = false,
    val code: String? = null,
    val message: String? = null,
)

@Serializable
data class ConsentState(
    val version: String = "",
    val accepted: Boolean = false,
    val acceptedAt: Long? = null,
)

@Serializable
data class ScreenshotSettings(
    val perInterval: Int = 0,
    val random: Boolean = true,
    val blur: Boolean = false,
    val maxWidth: Int = 1280,
    val quality: Int = 80,
    val sound: Boolean = true,
    val inApp: Boolean = true,
)

@Serializable
data class WebcamSettings(
    val enabled: Boolean = false,
    val corner: String = "bottom-right",
)

@Serializable
data class IdleSettings(
    val afterSeconds: Int = 300,
    val pauseMinutes: Int = 15,
)

@Serializable
data class Option(
    val value: String,
    val label: String,
)

@Serializable
data class OffComputer(
    val enabled: Boolean = false,
    val maxDaysBack: Int = 30,
    val reasons: List<Option> = emptyList(),
)

@Serializable
data class DeleteShots(
    val allowed: Boolean = false,
    val withinMinutes: Int = 0,
)

@Serializable
data class LocationSettings(
    val enabled: Boolean = false,
    val everyMinutes: Int = 15,
    val minMeters: Int = 200,
)

@Serializable
data class Settings(
    val version: Int = 0,
    val intervalMinutes: Int = 10,
    val syncMinutes: Int = 5,
    val screenshots: ScreenshotSettings = ScreenshotSettings(),
    val webcam: WebcamSettings = WebcamSettings(),
    val idle: IdleSettings = IdleSettings(),
    val location: LocationSettings = LocationSettings(),
    val offComputer: OffComputer = OffComputer(),
    val deleteScreenshots: DeleteShots = DeleteShots(),
    val askAttendance: Boolean = false,
    val consentName: Boolean = false,
)

@Serializable
data class DayOff(
    val kind: String = "",
    val name: String? = null,
)

@Serializable
data class Today(
    val day: String = "",
    val endsAt: Long = 0,
    val targetMs: Long = 0,
    val activeMs: Long = 0,
    val idleMs: Long = 0,
    val offComputerMs: Long = 0,
    val present: Boolean = false,
    val dayOff: DayOff? = null,
)

@Serializable
data class Presence(
    val state: String = "working",
    val note: String = "",
    val since: Long = 0,
)

@Serializable
data class ServerSession(
    val id: String = "",
    val endedAt: Long? = null,
    val endReason: String? = null,
)

@Serializable
data class Notice(
    val id: String,
    val title: String = "",
    val text: String = "",
    val from: String = "",
    val at: Long = 0,
    val seen: Boolean = false,
)

@Serializable
data class UpdateInfo(
    val available: Boolean = false,
    val required: Boolean = false,
    val version: String? = null,
)

@Serializable
data class Beat(
    val serverNow: Long = 0,
    val clockOffsetMs: Long = 0,
    val person: Person = Person(),
    val org: Org = Org(),
    val mayRecord: MayRecord = MayRecord(),
    val consent: ConsentState = ConsentState(),
    val settings: Settings = Settings(),
    val today: Today = Today(),
    val presence: Presence = Presence(),
    val session: ServerSession? = null,
    val projectsVersion: String = "",
    val notices: List<Notice> = emptyList(),
    val unreadMessages: Int = 0,
    val update: UpdateInfo = UpdateInfo(),
)

// Consent (section 5)

@Serializable
data class Fact(
    val key: String = "",
    val text: String,
)

@Serializable
data class ConsentDoc(
    val version: String,
    val title: String = "",
    val text: String = "",
    val facts: List<Fact> = emptyList(),
    val accepted: Boolean = false,
    val nameRequired: Boolean = false,
)

@Serializable
data class ConsentBody(
    val version: String,
    val answer: String,
    val name: String? = null,
)

// Sync (section 6)

@Serializable
data class SessionItem(
    val id: String,
    val startedAt: Long,
    val endedAt: Long? = null,
    val endReason: String? = null,
    val project: String? = null,
    val task: String? = null,
    val note: String? = null,
)

/** A closed piece of a session. A phone has no keys or mouse: the counts are always 0, never a measurement. */
@Serializable
data class IntervalItem(
    val id: String,
    val session: String,
    val startedAt: Long,
    val endedAt: Long,
    val activeMs: Long,
    val idleMs: Long,
    val keys: Int = 0,
    val clicks: Int = 0,
)

@Serializable
data class SyncBody(
    val clientNow: Long,
    val sessions: List<SessionItem> = emptyList(),
    val intervals: List<IntervalItem> = emptyList(),
)

@Serializable
data class ItemStatus(
    val id: String,
    val status: String,
    val code: String? = null,
    val message: String? = null,
)

@Serializable
data class SyncAnswer(
    val sessions: List<ItemStatus> = emptyList(),
    val intervals: List<ItemStatus> = emptyList(),
    val today: Today? = null,
)

// Screenshots (section 7)

@Serializable
data class ShotBody(
    val clientNow: Long,
    val id: String,
    val session: String,
    val takenAt: Long,
    val screen: Int = 1,
    val width: Int,
    val height: Int,
    val size: Int,
    val sha256: String,
    val blurred: Boolean,
    val webcam: Boolean,
    val thumb: String? = null,
)

@Serializable
data class ShotState(
    val id: String = "",
    val partBytes: Int = 204_800,
    val missing: List<Int> = emptyList(),
    val done: Boolean = false,
)

// Projects (section 8)

@Serializable
data class Task(
    val id: String,
    val title: String,
    val mine: Boolean = false,
)

@Serializable
data class Project(
    val id: String,
    val name: String,
    val code: String = "",
    val client: String = "",
    val tasks: List<Task> = emptyList(),
)

@Serializable
data class Projects(
    val version: String = "",
    val projects: List<Project> = emptyList(),
    val defaultProject: String? = null,
)

// My time (section 9)

@Serializable
data class DayTotals(
    val day: String = "",
    val status: String = "",
    val targetMs: Long = 0,
    val activeMs: Long = 0,
    val offComputerMs: Long = 0,
    val workedMs: Long = 0,
    val idleMs: Long = 0,
    val missingMs: Long = 0,
    val overMs: Long = 0,
    val activity: Int? = null,
    val name: String? = null,
)

@Serializable
data class Days(
    val days: List<DayTotals> = emptyList(),
    val total: DayTotals = DayTotals(),
)

@Serializable
data class DaySession(
    val id: String,
    val startedAt: Long = 0,
    val endedAt: Long? = null,
    val project: String? = null,
    val task: String? = null,
    val note: String? = null,
    val activeMs: Long = 0,
    val idleMs: Long = 0,
)

@Serializable
data class DayShot(
    val id: String,
    val takenAt: Long = 0,
    val blurred: Boolean = false,
    val webcam: Boolean = false,
    val activity: Int? = null,
    val deletableUntil: Long? = null,
)

@Serializable
data class AttendanceMark(
    val at: Long = 0,
    val status: String = "",
    val label: String = "",
    val note: String = "",
)

@Serializable
data class DayDetail(
    val day: DayTotals = DayTotals(),
    val sessions: List<DaySession> = emptyList(),
    val screenshots: List<DayShot> = emptyList(),
    val attendance: AttendanceMark? = null,
)

@Serializable
data class Money(
    val workedMs: Long = 0,
    val amount: Double = 0.0,
)

@Serializable
data class Earnings(
    val currency: String = "",
    val rate: Double? = null,
    val today: Money = Money(),
    val month: Money = Money(),
)

// Off-computer time (section 10)

@Serializable
data class Claim(
    val id: String,
    val day: String = "",
    val from: String = "",
    val minutes: Int = 0,
    val reason: String = "",
    val note: String = "",
    val status: String = "",
    val decisionNote: String? = null,
    val projectName: String? = null,
    val taskTitle: String? = null,
)

@Serializable
data class ClaimBody(
    val id: String,
    val day: String,
    val from: String,
    val minutes: Int,
    val reason: String,
    val note: String,
    val project: String? = null,
    val task: String? = null,
)

@Serializable
data class Claims(
    val claims: List<Claim> = emptyList(),
)

// Attendance (section 11a)

@Serializable
data class Attendance(
    val asked: Boolean = false,
    val day: String = "",
    val marked: Boolean = false,
    val mark: AttendanceMark? = null,
    val statuses: List<Option> = emptyList(),
    /** The app may offer to add the place. */
    val place: Boolean = false,
)

@Serializable
data class AttendanceBody(
    val status: String,
    val note: String? = null,
    val place: Place? = null,
)

// Places (section 12)

@Serializable
data class PlaceItem(
    val id: String,
    val at: Long,
    val latitude: Double,
    val longitude: Double,
    val accuracy: Double,
)

@Serializable
data class PlacesBody(
    val clientNow: Long,
    val items: List<PlaceItem>,
)

/** A place the portal keeps about the person: noted while recording (`track`) or added to the attendance. */
@Serializable
data class PlaceRow(
    val id: String = "",
    val at: Long = 0,
    val latitude: Double = 0.0,
    val longitude: Double = 0.0,
    val accuracy: Double = 0.0,
    val kind: String = "",
)

@Serializable
data class PlaceRows(
    val places: List<PlaceRow> = emptyList(),
)

// Messages (section 13)

@Serializable
data class Message(
    val id: String,
    val at: Long = 0,
    val from: String = "",
    val name: String = "",
    val text: String = "",
)

@Serializable
data class Messages(
    val messages: List<Message> = emptyList(),
    val unread: Int = 0,
)

@Serializable
data class Notices(
    val notices: List<Notice> = emptyList(),
)

// Updates (section 14)

@Serializable
data class UpdateFile(
    val url: String = "",
)

@Serializable
data class Update(
    val available: Boolean = false,
    val required: Boolean = false,
    val version: String? = null,
    val notes: String? = null,
    val file: UpdateFile? = null,
    val downloadsUrl: String = "",
)
