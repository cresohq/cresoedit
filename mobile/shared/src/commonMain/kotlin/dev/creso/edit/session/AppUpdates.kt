package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.Transport
import dev.creso.edit.logic.AppVersion
import dev.creso.edit.platform.KeyValueStore
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlin.time.Duration.Companion.days

/**
 * Tells when GitHub has a newer version of the app. It asks at most once a day, only when the app
 * is opened, and only looks: installing is up to the user.
 */
class AppUpdates(
    private val store: KeyValueStore,
    /** The version of this app, or `null` where a store or the developer updates it. */
    installed: String?,
    private val nowSecs: () -> Long,
    private val github: () -> Transport,
) {
    /** `null` when this copy of the app never looks for updates. */
    val installed: AppVersion? = installed?.let(AppVersion::parse)

    var isEnabled by mutableStateOf(store.get(ENABLED) != "off")
        private set

    /** The newest version, when it is newer than this app. It is kept until that is installed. */
    var available by mutableStateOf(store.get(AVAILABLE)?.let(AppVersion::parse)?.takeIf(::isNewer))
        private set

    private var hidden by mutableStateOf(store.get(HIDDEN)?.let(AppVersion::parse))

    /** The version to point out without being asked: not one the user has already put off. */
    val announced: AppVersion? get() = available.takeIf { it != hidden }

    private var isChecking = false

    /** Turning it off also forgets what was found. The next check comes when the app is opened again. */
    fun enable(enabled: Boolean) {
        isEnabled = enabled
        store.set(ENABLED, if (enabled) "on" else "off")
        if (!enabled) {
            show(null)
            store.set(CHECKED_AT, null)
        }
    }

    /** Stops pointing out [available]; a later version is announced again. */
    fun hide() {
        hidden = available
        store.set(HIDDEN, hidden?.toString())
    }

    /** Asks GitHub, unless it was asked within the last day. */
    suspend fun checkIfDue() {
        if (installed == null || !isEnabled || isChecking || !isDue()) return
        isChecking = true
        try {
            val newest = newestRelease(github())
            // The switch may have been turned off in the meantime.
            if (!isEnabled) return
            store.set(CHECKED_AT, nowSecs().toString())
            show(newest)
        } catch (_: NoAnswerException) {
            // Offline: the next time the app is opened.
        } finally {
            isChecking = false
        }
    }

    private fun isDue(): Boolean {
        val last = store.get(CHECKED_AT)?.toLongOrNull() ?: return true
        // A clock that was set back must not stop the checks for good.
        return nowSecs() - last !in 0..<CHECK_EVERY.inWholeSeconds
    }

    private fun show(version: AppVersion?) {
        available = version
        store.set(AVAILABLE, version?.toString())
    }

    private fun isNewer(version: AppVersion): Boolean = installed != null && version > installed

    /**
     * The newest published version above this one. Tags are asked for first because the list of
     * releases is mostly about the desktop app; a tag exists for a while before its release does.
     */
    private suspend fun newestRelease(github: Transport): AppVersion? {
        val tags = github.request(ApiRequest("GET", "$REPO_PATH/git/matching-refs/tags/$TAG_PREFIX"))
        if (tags.status != 200) return available
        val newer = try {
            CresoJson.decodeFromString<List<GitRef>>(tags.body)
        } catch (_: SerializationException) {
            return available
        }.mapNotNull { AppVersion.parse(it.ref.substringAfter("refs/tags/$TAG_PREFIX", "")) }.filter(::isNewer).sortedDescending()
        for (version in newer.take(MAX_LOOKUPS)) {
            val release = try {
                github.request(ApiRequest("GET", "$REPO_PATH/releases/tags/$TAG_PREFIX$version"))
            } catch (_: NoAnswerException) {
                // GitHub was already asked today.
                return available
            }
            when (release.status) {
                200 -> return version
                404 -> continue
                // Refused, for example by the rate limit: nothing is known about this version.
                else -> return available
            }
        }
        return null
    }

    @Serializable
    private class GitRef(val ref: String = "")

    companion object {
        const val GITHUB_API = "https://api.github.com"
        private const val REPO_PATH = "/repos/cresohq/cresoedit"
        private const val TAG_PREFIX = "mobile-v"
        private const val MAX_LOOKUPS = 3
        private val CHECK_EVERY = 1.days

        private const val ENABLED = "update_check"
        private const val CHECKED_AT = "update_checked_at"
        private const val AVAILABLE = "update_available"
        private const val HIDDEN = "update_hidden"

        /** The page with the notes and the download of [version]. */
        fun pageOf(version: AppVersion): String = "https://github.com/cresohq/cresoedit/releases/tag/$TAG_PREFIX$version"
    }
}
