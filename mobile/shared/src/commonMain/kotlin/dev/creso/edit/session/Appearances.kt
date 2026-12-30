package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.HostTheme
import dev.creso.edit.logic.Appearance
import dev.creso.edit.logic.ThemeMode
import dev.creso.edit.platform.KeyValueStore
import kotlinx.serialization.SerializationException

/** The app's own settings: theme, message times, and spoken replies. */
class Appearances(private val store: KeyValueStore) {
    var mode by mutableStateOf(ThemeMode.entries.find { it.name == store.get(MODE) } ?: ThemeMode.Desktop)
        private set

    /** The theme picked under "Choose", with its colors, so it works without a connection. */
    var chosen by mutableStateOf(readTheme(store.get(CHOSEN)))
        private set
    var messageTimes by mutableStateOf(store.get(MESSAGE_TIMES) != "off")
        private set

    /** Whether the answers to dictated messages are read aloud. */
    var readReplies by mutableStateOf(store.get(READ_REPLIES) != "off")
        private set

    fun follow(next: ThemeMode) {
        mode = next
        store.set(MODE, next.name)
    }

    fun choose(theme: HostTheme) {
        remember(theme)
        follow(ThemeMode.Chosen)
    }

    /** Takes over new colors of the picked theme. */
    fun refresh(themes: List<HostTheme>) {
        Appearance.refreshed(chosen, themes)?.takeIf { it != chosen }?.let(::remember)
    }

    fun showMessageTimes(show: Boolean) {
        messageTimes = show
        store.set(MESSAGE_TIMES, if (show) "on" else "off")
    }

    fun readReplies(read: Boolean) {
        readReplies = read
        store.set(READ_REPLIES, if (read) "on" else "off")
    }

    private fun remember(theme: HostTheme) {
        chosen = theme
        store.set(CHOSEN, CresoJson.encodeToString(HostTheme.serializer(), theme))
    }

    private fun readTheme(json: String?): HostTheme? = try {
        json?.let { CresoJson.decodeFromString(HostTheme.serializer(), it) }
    } catch (_: SerializationException) {
        null
    }

    private companion object {
        const val MODE = "theme_mode"
        const val CHOSEN = "chosen_theme"
        const val MESSAGE_TIMES = "message_times"
        const val READ_REPLIES = "read_dictated_replies"
    }
}
