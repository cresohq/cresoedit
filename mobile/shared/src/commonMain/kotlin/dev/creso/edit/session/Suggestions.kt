package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.FileMatch
import dev.creso.edit.api.PromptCommands
import dev.creso.edit.logic.Mentions
import dev.creso.edit.logic.Suggestion
import dev.creso.edit.logic.TypedWord
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The list for `/` and `@` above the message field of [chat]. It asks the computer for nothing
 * before one of them is typed.
 */
class Suggestions(private val session: ComputerSession, private val chat: OpenChat) {
    private class Found(val query: String, val files: List<FileMatch>)

    /** The word being typed, when the computer can offer something for it. */
    val word: TypedWord?
        get() = chat.composer.typedWord?.takeIf {
            when (it.kind) {
                TypedWord.Kind.Command -> session.offersCommands
                TypedWord.Kind.File -> session.offersFiles
            }
        }

    /** Kept from the last time while they are read again. */
    private var commands by mutableStateOf<PromptCommands?>(null)
    private var found by mutableStateOf<Found?>(null)
    private var problem by mutableStateOf<String?>(null)

    /** Where the word is that the user closed the list for. */
    private var closedAt by mutableStateOf<Int?>(null)
    val isClosed: Boolean get() = closedAt != null

    /** The word that [follow] saw last. */
    private var followed: TypedWord? = null
    private var loading: Job? = null

    /** What can be picked now, best first. */
    val rows: List<Suggestion>
        get() {
            val word = word?.takeIf { it.start != closedAt } ?: return emptyList()
            return when (word.kind) {
                TypedWord.Kind.Command -> commands?.let { Mentions.commands(word, it) }.orEmpty()
                TypedWord.Kind.File -> found?.files?.map(Suggestion::File).orEmpty()
            }
        }

    /** Shown when there is nothing to pick. Ordinary text that starts with a sign gets none. */
    val note: String?
        get() {
            val word = word?.takeIf { it.start != closedAt } ?: return null
            if (rows.isNotEmpty()) return null
            problem?.let { return it }
            val isEmpty = if (word.kind == TypedWord.Kind.Command) commands != null else found?.query == ""
            return when {
                word.query.isNotEmpty() || !isEmpty -> null
                word.kind == TypedWord.Kind.Command -> "This chat has no commands or skills now."
                else -> "No files found."
            }
        }

    val isOpen: Boolean get() = rows.isNotEmpty() || note != null

    /** The row that Enter on a keyboard picks; `null` while the rows are for an earlier word. */
    val first: Suggestion?
        get() = rows.firstOrNull()?.takeIf { it !is Suggestion.File || found?.query == word?.query }

    /** Whether [rows] for the word may still come. */
    val isLooking: Boolean
        get() {
            val word = word?.takeIf { it.start != closedAt } ?: return false
            return when {
                word != followed -> true
                word.kind == TypedWord.Kind.Command -> loading?.isActive == true
                else -> problem == null && found?.query != word.query
            }
        }

    /** Looks up what fits [word]. Another call, which cancels this one, follows with every change. */
    suspend fun follow(word: TypedWord?) {
        val before = followed
        followed = word
        if (word == null || before?.kind != word.kind || before.start != word.start) {
            closedAt = null
            problem = null
            found = null
            if (word?.kind == TypedWord.Kind.Command) loadCommands()
        }
        if (word?.kind == TypedWord.Kind.File && word.start != closedAt) findFiles(word.query)
    }

    /** Not tied to one word: the next letter must not start it again. */
    private fun loadCommands() {
        loading?.cancel()
        loading = session.env.scope.launch {
            report(TypedWord.Kind.Command) { commands = session.api.promptCommands(chat.ref.workspaceId, chat.ref.chatId) }
        }
    }

    private suspend fun findFiles(query: String) {
        // The whole list opens at once; while somebody types, only the last word counts.
        if (query.isNotEmpty()) delay(TYPING_PAUSE)
        report(TypedWord.Kind.File) {
            found = Found(query, session.api.findFiles(chat.ref.workspaceId, query))
            problem = null
        }
    }

    private suspend fun report(kind: TypedWord.Kind, block: suspend () -> Unit) {
        try {
            block()
        } catch (error: ApiException) {
            if (error.status == 401) return session.markRevoked()
            if (followed?.kind != kind) return
            found = null
            problem = error.message
        }
    }

    /** Puts [row] into the message instead of the typed word. */
    fun pick(row: Suggestion) {
        val word = word ?: return
        chat.composer.pick(word, row)?.let(session.env.toasts::error)
    }

    /** Opens the list for files or commands without typing. */
    fun open(kind: TypedWord.Kind) {
        closedAt = null
        when (kind) {
            TypedWord.Kind.Command -> chat.composer.startCommand()
            TypedWord.Kind.File -> chat.composer.startFile()
        }
    }

    /** Closes the list until another word is typed. */
    fun close() {
        closedAt = word?.start
    }

    internal companion object {
        const val TYPING_PAUSE = 150L
    }
}
