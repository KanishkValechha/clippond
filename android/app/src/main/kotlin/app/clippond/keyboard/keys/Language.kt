package app.clippond.keyboard.keys

import java.util.Locale
import kotlinx.serialization.Serializable

/** Where the letters are. A new line starts a new row. */
@Serializable
enum class Arrangement(val label: String, val rows: String) {
    QWERTY("QWERTY", "qwertyuiop\nasdfghjkl\nzxcvbnm"),
    QWERTZ("QWERTZ", "qwertzuiop\nasdfghjkl\nyxcvbnm"),
    AZERTY("AZERTY", "azertyuiop\nqsdfghjklm\nwxcvbn'"),
    QWERTZ_UMLAUTS("QWERTZ, ü ö ä", "qwertzuiopü\nasdfghjklöä\nyxcvbnm"),
    QWERTY_SPANISH("QWERTY, ñ", "qwertyuiop\nasdfghjklñ\nzxcvbnm"),
    QWERTY_PORTUGUESE("QWERTY, ç", "qwertyuiop\nasdfghjklç\nzxcvbnm"),
    QWERTY_NORDIC("QWERTY, å ä ö", "qwertyuiopå\nasdfghjklöä\nzxcvbnm"),
    QWERTY_DANISH("QWERTY, å æ ø", "qwertyuiopå\nasdfghjklæø\nzxcvbnm"),
    QWERTY_NORWEGIAN("QWERTY, å ø æ", "qwertyuiopå\nasdfghjkløæ\nzxcvbnm"),
    QWERTY_TURKISH("QWERTY, ğ ü ş", "qwertyuıopğü\nasdfghjklşi\nzxcvbnmöç"),
    DVORAK("Dvorak", "'qpyfgcrl\naoeuidhtns\njkxbmwvz"),
    COLEMAK("Colemak", "qwfpgjluy'\narstdhneio\nzxcvbkm"),
    CYRILLIC_RUSSIAN("ЙЦУКЕН", "йцукенгшщзх\nфывапролджэ\nячсмитьбю"),
    CYRILLIC_UKRAINIAN("ЙЦУКЕН", "йцукенгшщзхї\nфівапролджє\nячсмитьбю"),
    GREEK("Ελληνικό", "ςερτυθιοπ\nασδφγηξκλ\nζχψωβνμ"),
    ;

    /** The rows as single letters. */
    val letters by lazy { rows.split('\n').map { row -> row.map(Char::toString) } }

    companion object {
        val LATIN = listOf(QWERTY, QWERTZ, AZERTY, DVORAK, COLEMAK)
    }
}

/** `accents` has a letter and what a long press on it offers, the most common one first. */
@Serializable
enum class Language(
    val tag: String,
    val ownName: String,
    val usual: Arrangement,
    /** Whether there is a word list for suggestions, autocorrect and swiping. */
    val hasWords: Boolean,
    accents: String,
) {
    ENGLISH("en", "English", Arrangement.QWERTY, true, "eéèêë aàáâäæãå oóòôöœõø uúùûü iíìîï cç nñ sß"),
    SPANISH("es", "Español", Arrangement.QWERTY_SPANISH, true, "aáàäâãªå eéèëê iíïìî oóòöôõº uúüùû nñ cç"),
    FRENCH("fr", "Français", Arrangement.AZERTY, true, "eéèêë aàâæáä uùûüú iîïíì oôœöóò cç yÿ nñ"),
    GERMAN("de", "Deutsch", Arrangement.QWERTZ_UMLAUTS, true, "aäàáâæ oöòóôœ uüùúû sß eéèêë iíìîï cç nñ"),
    ITALIAN("it", "Italiano", Arrangement.QWERTY, true, "aàáâä eèéêë iìíîï oòóôö uùúûü cç nñ"),
    PORTUGUESE("pt", "Português", Arrangement.QWERTY_PORTUGUESE, true, "aãáàâä oõóôòö eéêèë iíìîï uúüùû cç nñ"),
    HINGLISH("hi-Latn", "Hinglish", Arrangement.QWERTY, true, "aàáâäæãå eéèêë iíìîï oóòôöœõø uúùûü cç nñ sß"),
    DUTCH("nl", "Nederlands", Arrangement.QWERTY, false, "eëéèê iïíìî oóöòô aáäàâ uüúùû"),
    SWEDISH("sv", "Svenska", Arrangement.QWERTY_NORDIC, false, "aáàâæ eéèëê oøóò uüúù"),
    FINNISH("fi", "Suomi", Arrangement.QWERTY_NORDIC, false, "aáàâæ eéèëê oøõó sš zž"),
    DANISH("da", "Dansk", Arrangement.QWERTY_DANISH, false, "aáäàâ eéëèê oóöô uúüù"),
    NORWEGIAN("nb", "Norsk", Arrangement.QWERTY_NORWEGIAN, false, "aàáäâ eéèêë oòóôö uùúü"),
    POLISH("pl", "Polski", Arrangement.QWERTY, false, "aąáà cćç eęéè lł nńñ oóöô sśß zżź"),
    CZECH("cs", "Čeština", Arrangement.QWERTZ, false, "aáä cč dď eéě ií nň oóö rř sš tť uúů yý zž"),
    ROMANIAN("ro", "Română", Arrangement.QWERTY, false, "aăâá iîí sșş tțţ eéè"),
    TURKISH("tr", "Türkçe", Arrangement.QWERTY_TURKISH, false, "aâ iî uû eé"),
    RUSSIAN("ru", "Русский", Arrangement.CYRILLIC_RUSSIAN, false, "её ьъ"),
    UKRAINIAN("uk", "Українська", Arrangement.CYRILLIC_UKRAINIAN, false, "гґ ь'"),
    GREEK("el", "Ελληνικά", Arrangement.GREEK, false, "αά εέ ηή ιίϊΐ οό υύϋΰ ωώ"),
    ;

    val accents: Map<String, List<String>> =
        accents.split(' ').associate { it.take(1) to it.drop(1).map(Char::toString) }

    val locale: Locale get() = Locale.forLanguageTag(tag)

    /** The languages to take words from. Nobody writes Hinglish without English words. */
    val wordsFrom get() = if (this == HINGLISH) listOf(this, ENGLISH) else listOf(this)

    val isLatin get() = usual.rows[0] in 'a'..'z'

    val arrangements get() = if (isLatin) (listOf(usual) + Arrangement.LATIN).distinct() else listOf(usual)

    companion object {
        fun of(locale: Locale): Language? {
            val tag = if (locale.language in setOf("no", "nn")) "nb" else locale.language
            return entries.firstOrNull { it.tag == tag }
        }
    }
}
