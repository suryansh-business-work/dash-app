package cloud.dashapp.mobile

import androidx.compose.runtime.staticCompositionLocalOf
import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.Phrasebook
import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode

/** A language the app speaks. */
enum class Language(
    /** What servers hear in `Accept-Language`, and what the Customers portal keeps. */
    val tag: String,
    /** Its name in the language itself, so that everybody finds their own. */
    val label: String,
) {
    English("en", "English"),
    Hindi("hi", "हिन्दी"),
    ;

    companion object {
        /** The language with exactly this [tag]. */
        fun named(tag: String?): Language? = entries.firstOrNull { it.tag == tag }

        /** What the app speaks on a phone set to [phone], such as `hi-IN`: English when it does not speak that. */
        fun of(phone: String): Language = named(phone.lowercase().split('-', '_').first()) ?: English
    }
}

/**
 * Every word of the app itself, in each language. `{0}`, `{1}` stand for what is filled in. The words of a screen are the
 * servers'; what the renderer adds to them is under "On screens" with the same English as in [Phrase].
 */
enum class Word(
    val en: String,
    val hi: String,
) {
    // Signing in
    Email("Email", "ईमेल"),
    Password("Password", "पासवर्ड"),
    Show("Show", "दिखाएँ"),
    Hide("Hide", "छिपाएँ"),
    SignIn("Sign in", "साइन इन करें"),
    SignOut("Sign out", "साइन आउट करें"),
    WithAccount("{0} Sign in with your DashApp account.", "{0} अपने DashApp खाते से साइन इन करें।"),
    BusinessCode("Code of the business", "दुकान या कंपनी का कोड"),
    WhereCodeIs("It is on your bill and in every message you got.", "यह आपके बिल पर और आपको मिले हर मैसेज में लिखा है।"),
    PhoneNumber("Phone number", "फ़ोन नंबर"),
    SendCode("Send me a code", "मुझे कोड भेजें"),
    CodeSent("We sent a 6-digit code to {0}.", "हमने {0} पर 6 अंकों का कोड भेजा है।"),
    Code("Code", "कोड"),
    SendAgain("Send a new code", "नया कोड भेजें"),
    OtherNumber("Use another number or email", "दूसरा नंबर या ईमेल डालें"),
    UseEmail("Use my email", "ईमेल से साइन इन करें"),
    UsePhone("Use my phone number", "फ़ोन नंबर से साइन इन करें"),
    EmailBefore("The one you confirmed in the app before.", "वही ईमेल जो आपने ऐप में पहले पक्का किया था।"),
    FriendCode("A friend's code (optional)", "दोस्त का कोड (ज़रूरी नहीं)"),
    OtherRestaurants("Other restaurants", "दूसरे रेस्टोरेंट"),
    AskName("Welcome! What is your name?", "स्वागत है! आपका नाम क्या है?"),
    YourName("Your name", "आपका नाम"),
    Continue("Continue", "आगे बढ़ें"),

    // What is wrong with it
    NeedEmail("Enter your email address.", "अपना ईमेल पता लिखें।"),
    WrongEmail("Enter a valid email address, like name@company.com.", "सही ईमेल पता लिखें, जैसे name@company.com।"),
    NeedPassword("Enter your password.", "अपना पासवर्ड लिखें।"),
    NeedBusiness("Enter the code of the business.", "दुकान या कंपनी का कोड लिखें।"),
    WrongBusiness("A business's code has only letters, digits and dashes.", "इस कोड में सिर्फ़ अंग्रेज़ी अक्षर, अंक और डैश (-) होते हैं।"),
    NeedPhone("Enter your phone number or email.", "अपना फ़ोन नंबर या ईमेल लिखें।"),
    NewCodeSent("We sent a new code.", "हमने नया कोड भेज दिया है।"),
    NeedCode("Enter the code we sent.", "हमारा भेजा हुआ कोड लिखें।"),
    NeedName("Tell us your name.", "अपना नाम बताएँ।"),
    NeedNewCode("Enter the new code we sent to finish.", "काम पूरा करने के लिए हमारा भेजा हुआ नया कोड लिखें।"),
    SignInFailed("Sign-in failed. Try again.", "साइन इन नहीं हुआ। फिर से कोशिश करें।"),
    NoAccount(
        "{0} cannot open {1} yet. Ask your manager to give you access.",
        "{0} से {1} अभी नहीं खुल सकता। अपने मैनेजर से अनुमति माँगें।",
    ),

    // Errors and notices
    Unreachable(
        "DashApp could not be reached. Check your connection and try again.",
        "DashApp से संपर्क नहीं हो पाया। अपना इंटरनेट देखें और फिर से कोशिश करें।",
    ),
    ServerAnswered("The server answered {0}.", "सर्वर का जवाब आया: {0}।"),
    FileFailed("The file could not be opened. Try again.", "फ़ाइल नहीं खुल पाई। फिर से कोशिश करें।"),
    NoAppForIt("No app on this phone opens it.", "इस फ़ोन में इसे खोलने वाला कोई ऐप नहीं है।"),
    Report("Report this problem", "इस समस्या की जानकारी दें"),
    Reported("Thank you. The problem was reported.", "धन्यवाद। समस्या की जानकारी हमें मिल गई।"),
    NotReported("The report could not be sent. Try again later.", "जानकारी नहीं भेजी जा सकी। बाद में फिर कोशिश करें।"),
    MayBeOld("You seem to be offline. This may not be the latest.", "लगता है इंटरनेट नहीं है। यह जानकारी पुरानी हो सकती है।"),
    TooOld("This version is too old. Update the app to go on.", "ऐप का यह वर्ज़न बहुत पुराना है। आगे बढ़ने के लिए ऐप अपडेट करें।"),
    NewerVersion("There is a newer version.", "ऐप का नया वर्ज़न आ गया है।"),
    Update("Update", "अपडेट करें"),
    Later("Later", "बाद में"),
    Open("Open", "खोलें"),
    Close("Close", "बंद करें"),

    // The shell and the settings
    Messages("Messages", "मैसेज"),
    NewMessages("Messages, {0} new", "मैसेज, {0} नए"),
    Help("Help", "मदद"),
    Settings("Settings", "सेटिंग"),
    LanguageTitle("Language", "भाषा"),
    AsPhone("As on this phone", "जैसी फ़ोन में है"),
    Appearance("Appearance", "रूप"),
    System("System", "फ़ोन के अनुसार"),
    Light("Light", "उजला"),
    Dark("Dark", "गहरा"),
    Theme("Theme", "थीम"),
    ColourOf("{0}'s colour", "{0} का रंग"),
    Ocean("Ocean", "समुद्र"),
    Forest("Forest", "जंगल"),
    Violet("Violet", "बैंगनी"),
    Amber("Amber", "सुनहरा"),
    Graphite("Graphite", "स्लेटी"),
    About("About", "ऐप के बारे में"),
    Version("Version {0}", "वर्ज़न {0}"),

    // The tour
    TourStep("{0} of {1}", "{1} में से {0}"),
    TourWelcome("Welcome to {0}", "{0} में आपका स्वागत है"),
    TourTabs("Find your way", "क्या कहाँ है"),
    TourTabsText("These are always at the bottom of the screen:", "ये हमेशा स्क्रीन पर सबसे नीचे मिलेंगे:"),
    TourNews("News and help", "ख़बर और मदद"),
    TourNewsText(
        "The bell at the top shows what is new for you. Help and your settings are in the menu next to it.",
        "ऊपर की घंटी में आपके लिए नई ख़बरें मिलेंगी। मदद और सेटिंग उसके पास वाले मेनू में हैं।",
    ),
    TourMenu("Make it yours", "अपने हिसाब से बदलें"),
    TourMenuText(
        "The menu at the top right has the settings: the language, light or dark, and the colours. ↻ loads a page again.",
        "ऊपर दाईं ओर के मेनू में सेटिंग हैं: भाषा, उजला या गहरा रूप, और रंग। ↻ दबाने से पेज फिर से खुलता है।",
    ),
    TourOffline("No network? Go on working", "नेटवर्क नहीं है? काम करते रहें"),
    TourOfflineText(
        "What you do at a stop is kept on this phone, and sent when there is a network again.",
        "डिलीवरी पर आप जो भी दर्ज करेंगे वह इसी फ़ोन में रहेगा, और नेटवर्क आते ही भेज दिया जाएगा।",
    ),
    Next("Next", "आगे"),
    Skip("Skip", "छोड़ें"),
    Start("Start", "शुरू करें"),

    // Tabs
    Home("Home", "होम"),
    Today("Today", "आज"),
    Profile("Profile", "प्रोफ़ाइल"),
    Book("Book", "बुक करें"),
    Visits("Visits", "विज़िट"),
    Clients("Clients", "ग्राहक"),
    Earnings("Earnings", "कमाई"),
    Menu("Menu", "मेन्यू"),
    Cart("Cart", "कार्ट"),
    Orders("Orders", "ऑर्डर"),
    Kitchen("Kitchen", "किचन"),
    Tables("Tables", "टेबल"),
    Pickup("Pickup", "पिकअप"),
    Plans("Plans", "प्लान"),
    Scan("Scan", "स्कैन"),
    Trip("Trip", "ट्रिप"),
    Jobs("Jobs", "काम"),
    Documents("Documents", "काग़ज़ात"),
    Bookings("Bookings", "बुकिंग"),
    Attendance("Attendance", "हाज़िरी"),
    Leave("Leave", "छुट्टी"),
    Pay("Pay", "वेतन"),
    Leads("Leads", "लीड"),
    Calendar("Calendar", "कैलेंडर"),
    More("More", "और"),

    // What each app is for
    ForSalon("Book your visit, and see your packages and membership.", "अपना समय बुक करें, और अपने पैकेज और मेंबरशिप देखें।"),
    ForSalonTeam("Your appointments, clients and commission.", "आपके अपॉइंटमेंट, ग्राहक और कमीशन।"),
    ForFood("Order food, book a table and follow your delivery.", "खाना ऑर्डर करें, टेबल बुक करें और देखें कि डिलीवरी कहाँ पहुँची।"),
    ForFoodTeam("Orders, kitchen and tables of your restaurant.", "आपके रेस्टोरेंट के ऑर्डर, किचन और टेबल।"),
    ForLaundry(
        "Book pickups, follow your clothes and see your plan.",
        "पिकअप बुक करें, देखें कि कपड़े कहाँ तक पहुँचे, और अपना प्लान देखें।",
    ),
    ForLaundryTeam("Scan garments, see your queue and your earnings.", "कपड़े स्कैन करें, अपना काम और अपनी कमाई देखें।"),
    ForRider("Your jobs, the cash you carry and your earnings.", "आपके काम, आपके पास जमा कैश और आपकी कमाई।"),
    ForRealEstate("Your home: visits, payments and documents.", "आपका घर: विज़िट, भुगतान और काग़ज़ात।"),
    ForShop("Shop, pay and follow your orders.", "ख़रीदें, पैसे दें और अपने ऑर्डर देखते रहें।"),
    ForBookings("Find a time, book it and see what is next.", "समय चुनें, बुक करें और देखें कि आगे क्या है।"),
    ForEmployee("Attendance, leave and payslips.", "हाज़िरी, छुट्टी और वेतन पर्ची।"),
    ForCrm("Your leads, calls, meetings and follow-ups.", "आपकी लीड, कॉल, मीटिंग और फ़ॉलो-अप।"),

    // On screens
    TryAgain("Try again", "फिर से कोशिश करें"),
    Cancel("Cancel", "रद्द करें"),
    LoadMore("Load more", "और दिखाएँ"),
    Search("Search", "खोजें"),
    Send("Send", "भेजें"),
    Clear("Clear", "मिटाएँ"),
    UseSignature("Use this signature", "यही हस्ताक्षर रखें"),
    NothingHere("Nothing here yet.", "यहाँ अभी कुछ नहीं है।"),
    NoMessages("No messages yet.", "अभी कोई मैसेज नहीं है।"),
    WriteMessage("Write a message", "मैसेज लिखें"),
    Team("DashApp team", "DashApp टीम"),
    PictureNotSent("The picture was not sent. Try again.", "फ़ोटो नहीं भेजी जा सकी। फिर से कोशिश करें।"),
    ListUnreadable("This list could not be read.", "यह सूची पढ़ी नहीं जा सकी।"),
    ListNotLoaded("This list could not be loaded.", "यह सूची नहीं खुल पाई।"),
    PageUnreadable("This page could not be read.", "यह पेज पढ़ा नहीं जा सका।"),
    UpdateToOpen("Update the app to open this page.", "यह पेज खोलने के लिए ऐप अपडेट करें।"),
    Offline("You seem to be offline. Try again in a moment.", "लगता है इंटरनेट नहीं है। थोड़ी देर में फिर कोशिश करें।"),
    SignInEnded("Your sign-in has ended. Sign in again.", "आप साइन आउट हो गए हैं। फिर से साइन इन करें।"),
    NoAccess("You do not have access to this.", "आपको इसे देखने की अनुमति नहीं है।"),
    Gone("This no longer exists.", "यह अब मौजूद नहीं है।"),
    ChangedMeanwhile(
        "Someone changed this a moment ago. Reload and try again.",
        "किसी ने अभी-अभी इसे बदला है। पेज फिर से खोलें और कोशिश करें।",
    ),
    CheckFields("Check the highlighted fields.", "लाल निशान वाली जगहें देखें।"),
    WentWrong("Something went wrong. Try again.", "कुछ गड़बड़ हो गई। फिर से कोशिश करें।"),
    ;

    companion object {
        /** The word for what the renderer says, by its name; every [Phrase] has one. */
        fun of(phrase: Phrase): Word? = entries.firstOrNull { it.name == phrase.name }

        fun of(mode: ThemeMode): Word =
            when (mode) {
                ThemeMode.System -> System
                ThemeMode.Light -> Light
                ThemeMode.Dark -> Dark
            }

        /** The name of a theme, or null for DashApp's own, which is a name in every language. */
        fun of(look: Look): Word? =
            when (look) {
                Look.Brand -> ColourOf
                Look.Dash -> null
                Look.Ocean -> Ocean
                Look.Forest -> Forest
                Look.Violet -> Violet
                Look.Amber -> Amber
                Look.Graphite -> Graphite
            }
    }
}

/** The table of [Word]s as one [language] reads it. */
class Words private constructor(
    val language: Language,
) {
    /** What the renderer of the screens says. */
    val phrases: Phrasebook = { p -> Word.of(p)?.let { invoke(it) } ?: p.text }

    /** [word] with [parts] in their places. */
    operator fun invoke(
        word: Word,
        vararg parts: Any,
    ): String {
        val text = if (language == Language.Hindi) word.hi else word.en
        return PLACE.replace(text) { parts.getOrNull(it.groupValues[1].toInt())?.toString().orEmpty() }
    }

    companion object {
        private val PLACE = Regex("\\{(\\d)\\}")
        private val all = Language.entries.associateWith { Words(it) }
        val English: Words = Words.of(Language.English)

        fun of(language: Language): Words = all.getValue(language)
    }
}

/** The words of the chosen language, for everything the app draws. */
val LocalWords = staticCompositionLocalOf { Words.English }
