package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.toMutableStateList
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import dev.creso.edit.api.FileMention
import dev.creso.edit.api.SkillMention
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.logic.Mentions
import dev.creso.edit.logic.SendGuard
import dev.creso.edit.logic.SentMessage
import dev.creso.edit.logic.Suggestion
import dev.creso.edit.logic.TypedWord
import kotlinx.datetime.LocalTime
import kotlin.time.Instant

/** What is kept of a message that is not sent yet, also when the app is closed. */
data class Draft(
    val text: String = "",
    val files: List<FileMention> = emptyList(),
    val skills: List<SkillMention> = emptyList(),
) {
    val isEmpty: Boolean get() = text.isBlank() && files.isEmpty() && skills.isEmpty()
}

/** What was taken out of the message field to be sent. */
class Outgoing(
    val text: String,
    val images: List<AttachedImage>,
    val files: List<FileMention>,
    val skills: List<SkillMention>,
    /** Whether the user dictated it, or some of it. */
    val isDictated: Boolean = false,
)

/** The message field of one chat. It outlives the chat screen, so drafts and photos stay. */
class Composer(draft: Draft = Draft()) {
    /** The text with its caret. */
    var input by mutableStateOf(endingWithCaret(draft.text))
        private set
    val text: String get() = input.text
    val images = mutableStateListOf<AttachedImage>()

    /** Picked files and skills. They stay until the user removes them, whatever happens to the text. */
    val files = draft.files.toMutableStateList()
    val skills = draft.skills.toMutableStateList()

    /** Time picked under "Plan for later", `null` while messages are sent at once. */
    var planTime by mutableStateOf<LocalTime?>(null)

    /** Set while the user rejects a plan of the chat and may say why. */
    var rejection by mutableStateOf<RejectionDraft?>(null)
        internal set

    /** A recording whose text is not here yet. */
    var speech by mutableStateOf<Take?>(null)
        internal set

    /** Whether some of the text was dictated, also when the user changed it since. */
    private var isDictated = false

    /** Messages on their way that the computer has not confirmed yet. */
    var unconfirmed by mutableIntStateOf(0)

    /** The last message sent from here, to notice repeats. */
    var lastSent: SentMessage? = null

    /**
     * Set when sending emptied the field, until the next input: only then can a whole text that
     * appears at once be the keyboard writing back what was just sent.
     */
    private var clearedBySend = false

    /** What is kept when the system ends the app: also why a plan is rejected, unless that is on its way. */
    val draft: Draft
        get() {
            val reason = rejection?.takeIf { !it.sending }?.reason.orEmpty()
            return Draft(joinDraft(text, reason), files.toList(), skills.toList())
        }

    val isEmpty: Boolean get() = text.isBlank() && images.isEmpty() && files.isEmpty() && skills.isEmpty()

    /** Lets the user say why they reject the plan of [request], once an earlier rejection is through. */
    fun startRejection(request: String) {
        if (rejection?.sending != true) rejection = RejectionDraft(request)
    }

    fun cancelRejection() {
        if (rejection?.sending != true) rejection = null
    }

    /** Whether the user wrote the end of the text here; a restored draft must not open a list. */
    private var isTyped by mutableStateOf(false)

    /** The `/word` or `@word` being typed at the caret. */
    val typedWord: TypedWord?
        get() = if (isTyped && input.selection.collapsed) TypedWord.at(text, input.selection.start, pickedTexts) else null

    private val pickedTexts: List<String> get() = files.map { it.text } + skills.map { it.text }

    /** Takes over what the user typed, or where they put the caret. */
    fun edit(typed: TextFieldValue, now: Instant) {
        if (typed.text == text) {
            input = typed
            return
        }
        input = if (clearedBySend && SendGuard.isRefill(lastSent, typed.text, now)) TextFieldValue() else typed
        clearedBySend = false
        isTyped = true
        if (text.isBlank()) isDictated = false
    }

    fun edit(typed: String, now: Instant) = edit(endingWithCaret(typed), now)

    /** Puts what the user said at the caret, apart from the words around it. */
    fun insert(said: String) {
        val words = said.trim()
        if (words.isEmpty()) return
        val caret = input.selection.max
        val before = text.take(caret)
        val after = text.drop(caret)
        val start = before + (if (before.isEmpty() || before.last().isWhitespace()) "" else " ") + words
        val gap = if (after.isEmpty() || after.first().isWhitespace() || after.first() in ".,;:!?)") "" else " "
        input = TextFieldValue(start + gap + after, TextRange(start.length))
        isTyped = false
        clearedBySend = false
        isDictated = true
    }

    /** Puts [picked] into the text for [word], or returns why it does not fit. */
    fun pick(word: TypedWord, picked: Suggestion): String? {
        val words = when (picked) {
            is Suggestion.Command -> "/${picked.command.name}"
            is Suggestion.Skill -> skills.find { it.name == picked.skill.name }?.text ?: picked.text
            is Suggestion.File -> Mentions.textFor(picked.file.path, files)
        }
        when (picked) {
            is Suggestion.Command -> Unit
            is Suggestion.Skill -> if (skills.none { it.name == picked.skill.name }) {
                if (skills.size >= Mentions.MAX) return Mentions.TOO_MANY
                skills += SkillMention(picked.skill.name, words)
            }
            is Suggestion.File -> if (files.none { it.path == picked.file.path }) {
                if (files.size >= Mentions.MAX) return Mentions.TOO_MANY
                files += FileMention(picked.file.path, words)
            }
        }
        val after = text.drop(word.end).removePrefix(" ")
        val before = text.take(word.start) + words + " "
        input = TextFieldValue(before + after, TextRange(before.length))
        return null
    }

    fun remove(file: FileMention) {
        files.remove(file)
        removeText(file.text)
    }

    fun remove(skill: SkillMention) {
        skills.remove(skill)
        removeText(skill.text)
    }

    private fun removeText(words: String) {
        // Still picked, for a file with the same name.
        if (words in pickedTexts) return
        val rest = Mentions.without(text, words, pickedTexts)
        if (rest != text) input = endingWithCaret(rest)
    }

    /** Starts a word for the list of files at the caret. */
    fun startFile() {
        isTyped = true
        if (typedWord?.kind == TypedWord.Kind.File) return
        val caret = input.selection.max
        val before = text.take(caret)
        val isApart = before.isEmpty() || before.last().isWhitespace()
        val after = text.drop(caret)
        val typed = before + (if (isApart) "@" else " @")
        val gap = if (after.isEmpty() || after.first().isWhitespace()) "" else " "
        input = TextFieldValue(typed + gap + after, TextRange(typed.length))
    }

    /** Starts a word for the list of commands: on the empty line of the caret, or before the message. */
    fun startCommand() {
        isTyped = true
        if (typedWord?.kind == TypedWord.Kind.Command) return
        val caret = input.selection.max
        val before = text.take(caret)
        val after = text.drop(caret)
        val isEmptyLine = before.substringAfterLast('\n').isBlank() && after.substringBefore('\n').isBlank()
        input = if (isEmptyLine) {
            TextFieldValue("$before/$after", TextRange(caret + 1))
        } else {
            TextFieldValue("/\n$text", TextRange(1))
        }
    }

    /** Adds pictures, or returns why they cannot be added. */
    fun attach(incoming: List<AttachedImage>): String? {
        val problem = ImageLimits.problem(images, incoming)
        if (problem == null) images.addAll(incoming)
        return problem
    }

    /** Adds content from outside after the draft, or returns why it does not fit; then nothing changes. */
    fun add(more: String, incoming: List<AttachedImage>): String? {
        attach(incoming)?.let { return it }
        input = endingWithCaret(joinDraft(text, more))
        isTyped = false
        clearedBySend = false
        return null
    }

    fun peek() = Outgoing(text.trim(), images.toList(), files.toList(), skills.toList(), isDictated)

    /** Empties the field while its message is on the way. */
    fun take(): Outgoing {
        val outgoing = peek()
        input = TextFieldValue()
        images.clear()
        files.clear()
        skills.clear()
        isDictated = false
        clearedBySend = true
        return outgoing
    }

    /** Puts a message back that was not sent, in front of what was typed meanwhile. */
    fun restore(outgoing: Outgoing) {
        isDictated = isDictated || outgoing.isDictated
        clearedBySend = false
        isTyped = false
        var typed = text
        val earlier = outgoing.files.filter { it !in files }
        // Meanwhile another file with the same name may have been picked.
        for ((index, file) in files.withIndex()) {
            if (earlier.none { it.text == file.text }) continue
            val renamed = file.copy(text = Mentions.textFor(file.path, earlier + files.filter { it != file }))
            typed = Mentions.replace(typed, file.text, renamed.text, pickedTexts)
            files[index] = renamed
        }
        input = endingWithCaret(joinDraft(outgoing.text, typed))
        files.addAll(0, earlier.filter { file -> files.none { it.path == file.path } })
        skills.addAll(0, outgoing.skills.filter { it !in skills })
        val restored = ImageLimits.restored(outgoing.images, images)
        images.clear()
        images.addAll(restored)
    }
}

private fun endingWithCaret(text: String) = TextFieldValue(text, TextRange(text.length))

/** Two parts of a message, with an empty line between them. */
internal fun joinDraft(first: String, second: String): String =
    listOf(first, second).filter { it.isNotBlank() }.joinToString("\n\n")
