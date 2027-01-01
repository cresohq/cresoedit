package dev.creso.edit.logic

/** A part of the app with its license; the text is `composeResources/files/licenses/<file>.txt`. */
data class Notice(val name: String, val license: String, val file: String)

/** The licenses of the app and of everything it contains. Keep it in step with the dependencies. */
object Licenses {
    const val SOURCE_URL = "https://github.com/cresohq/cresoedit"
    /** Google Play and the App Store require a link to it inside the app. */
    const val PRIVACY_URL = "https://edit.creso.dev/legal/privacy/"

    private const val APACHE = "Apache-2.0"
    private const val APACHE_FILE = "apache-2.0"

    val app = listOf(
        Notice("CresoEdit", "GPL-3.0-or-later with additional permissions", "cresoedit"),
        Notice("GNU General Public License", "Version 3", "gpl-3.0"),
    )

    /** What the app contains, by the systems it is part of. */
    val parts = listOf(
        "On Every Device" to listOf(
            Notice("Kotlin and kotlinx libraries", APACHE, APACHE_FILE),
            Notice("ThreeTen backport, in Kotlin", "BSD-3-Clause", "threetenbp"),
            Notice("Compose Multiplatform", APACHE, APACHE_FILE),
            Notice("AndroidX", APACHE, APACHE_FILE),
            Notice("Ktor", APACHE, APACHE_FILE),
            Notice("Lucide and Feather icons", "ISC and MIT", "lucide"),
        ),
        "On Android" to listOf(
            Notice("OkHttp and Okio", APACHE, APACHE_FILE),
            Notice("Public Suffix List, in OkHttp", "MPL-2.0", "public-suffix-list"),
            Notice("ZXing", APACHE, APACHE_FILE),
            Notice("libyuv, in CameraX", "BSD-3-Clause", "libyuv"),
            Notice("Dagger, Guava, AutoValue, and JSpecify", APACHE, APACHE_FILE),
            Notice("Jakarta Dependency Injection", APACHE, "jakarta-inject"),
            Notice("Checker Framework", "MIT", "checker-framework"),
            Notice("SLF4J", "MIT", "slf4j"),
            Notice("Smart Connect: iroh and other Rust libraries", "MIT, Apache-2.0, and others", "smart-connect"),
        ),
        "On the iPhone and iPad" to listOf(
            Notice("Kotlin/Native runtime", "BSD-2-Clause and BSD-3-Clause", "kotlin-native"),
            Notice("Skiko", APACHE, APACHE_FILE),
            Notice("Skia", "BSD-3-Clause", "skia"),
            Notice("Adobe DNG SDK", "DNG SDK License", "adobe-dng-sdk"),
            Notice("Expat", "MIT", "expat"),
            Notice("HarfBuzz", "Old MIT", "harfbuzz"),
            Notice("ICU", "Unicode-3.0 and others", "icu"),
            Notice("libjpeg-turbo", "IJG and BSD-3-Clause", "libjpeg-turbo"),
            Notice("libpng", "libpng-2.0", "libpng"),
            Notice("libwebp", "BSD-3-Clause", "libwebp"),
            Notice("PIEX and Wuffs", APACHE, APACHE_FILE),
            Notice("zlib", "Zlib", "zlib"),
        ),
    )

    private val rule = Regex("""[-=*_\s]{4,}""")
    private val comment = Regex("""^\s*#+""")
    private val item = Regex("""([-*•]|\.\s|\d+\.|\(?[a-z0-9]\)|Copyright|©).*""")

    /**
     * The paragraphs of a license text. License texts break their lines at about 75 characters, which
     * a phone cannot show: the lines of a paragraph are joined, except for lists and short lines.
     */
    fun paragraphs(text: String): List<String> {
        val paragraphs = mutableListOf<String>()
        var previous = ""
        var inComment = false
        for (raw in text.lines()) {
            var line = raw.replace(comment, "").trim()
            if (line.startsWith("/*")) inComment = true
            if (inComment) {
                if (line.endsWith("*/")) inComment = false
                line = line.removeSuffix("*/").removePrefix("/").trimStart('*').trim()
            }
            if (rule.matches(line)) line = ""
            when {
                line.isEmpty() -> Unit
                previous.isEmpty() -> paragraphs += line
                startsNewLine(previous, line) -> paragraphs[paragraphs.lastIndex] += "\n$line"
                else -> paragraphs[paragraphs.lastIndex] += " $line"
            }
            previous = line
        }
        return paragraphs
    }

    private fun startsNewLine(previous: String, line: String): Boolean =
        item.matches(line) || (previous.length < SHORT_LINE && !line.first().isLowerCase())

    private const val SHORT_LINE = 45
}
