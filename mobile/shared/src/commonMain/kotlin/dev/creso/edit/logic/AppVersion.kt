package dev.creso.edit.logic

/** Version of a phone release, for example `1.2.0`. */
data class AppVersion(val major: Int, val minor: Int, val patch: Int) : Comparable<AppVersion> {
    override fun compareTo(other: AppVersion): Int =
        compareValuesBy(this, other, AppVersion::major, AppVersion::minor, AppVersion::patch)

    override fun toString(): String = "$major.$minor.$patch"

    companion object {
        private val pattern = Regex("""(\d+)\.(\d+)\.(\d+)""")

        /** Reads exactly `1.2.3`; `null` for anything else. */
        fun parse(text: String): AppVersion? {
            val numbers = pattern.matchEntire(text)?.groupValues?.drop(1)?.map { it.toIntOrNull() ?: return null }
            return numbers?.let { (major, minor, patch) -> AppVersion(major, minor, patch) }
        }
    }
}
