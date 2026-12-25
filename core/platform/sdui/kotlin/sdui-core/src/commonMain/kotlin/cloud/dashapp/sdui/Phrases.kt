package cloud.dashapp.sdui

/**
 * What the renderer says by itself; everything else on a screen comes from the server. An app that speaks other languages
 * gives a [Phrasebook] for these.
 */
enum class Phrase(
    val text: String,
) {
    TryAgain("Try again"),
    Cancel("Cancel"),
    LoadMore("Load more"),
    Search("Search"),
    Send("Send"),
    Clear("Clear"),
    UseSignature("Use this signature"),
    NothingHere("Nothing here yet."),
    NoMessages("No messages yet."),
    WriteMessage("Write a message"),
    Team("DashApp team"),
    PictureNotSent("The picture was not sent. Try again."),
    ListUnreadable("This list could not be read."),
    ListNotLoaded("This list could not be loaded."),
    PageUnreadable("This page could not be read."),
    UpdateToOpen("Update the app to open this page."),
    Offline("You seem to be offline. Try again in a moment."),
    SignInEnded("Your sign-in has ended. Sign in again."),
    NoAccess("You do not have access to this."),
    Gone("This no longer exists."),
    ChangedMeanwhile("Someone changed this a moment ago. Reload and try again."),
    CheckFields("Check the highlighted fields."),
    WentWrong("Something went wrong. Try again."),
    ;

    companion object {
        /** What to say of an answer with [status] that has no words of its own; 0 is no answer at all. */
        @Suppress("MagicNumber") // HTTP
        fun of(status: Int): Phrase =
            when (status) {
                0 -> Offline
                401 -> SignInEnded
                403 -> NoAccess
                404 -> Gone
                409 -> ChangedMeanwhile
                422 -> CheckFields
                else -> WentWrong
            }
    }
}

/** How an app says a [Phrase]. */
typealias Phrasebook = (Phrase) -> String

/** The words as they are here. */
val InEnglish: Phrasebook = { it.text }
