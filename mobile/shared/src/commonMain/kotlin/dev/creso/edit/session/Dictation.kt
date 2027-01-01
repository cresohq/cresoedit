package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.logic.recordingParts
import dev.creso.edit.platform.DictationAudio
import dev.creso.edit.platform.DictationSound
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/**
 * Dictates messages: the phone records, the computer writes it down. One recording runs at a time; one
 * without its text yet stays with the message field it belongs to ([Composer.speech]).
 */
class Dictation(
    private val audio: DictationAudio,
    private val scope: CoroutineScope,
    private val toasts: Toasts,
    private val isOnScreen: () -> Boolean,
    private val isInCall: () -> Boolean,
    /** Ends what plays, so that the microphone does not hear it. */
    private val silence: suspend () -> Unit,
) {
    private class Running(val take: Take, val composer: Composer, val sound: DictationSound)

    private var running by mutableStateOf<Running?>(null)
    private var starting: Job? = null

    /** Whether the microphone is on. */
    val isRecording: Boolean get() = running != null

    fun start(session: ComputerSession, chat: OpenChat) {
        if (running != null || chat.composer.speech != null || starting?.isActive == true) return
        if (isInCall()) return toasts.error(IN_CALL)
        starting = scope.launch {
            audio.prepare()?.let { return@launch toasts.error(it) }
            silence()
            // The user may have gone on meanwhile.
            if (isOnScreen() && !isInCall() && session.openChat === chat) record(session, chat.composer)
        }
    }

    private fun record(session: ComputerSession, composer: Composer) {
        val take = Take()
        val sound = audio.start({ heard(take, it) }) { if (running?.take === take) interrupt(INTERRUPTED) }
            ?: return toasts.error(NO_MICROPHONE)
        running = Running(take, composer, sound)
        composer.speech = take
        scope.launch {
            try {
                session.api.prepareDictation()
            } catch (error: ApiException) {
                when {
                    error.status == 401 -> session.report(error)
                    // Whatever else is wrong may be over when the user has finished speaking.
                    error.code in MISSING -> cannotWrite(take, error.message.orEmpty())
                }
            }
        }
    }

    private fun heard(take: Take, pcm: ByteArray) {
        if (running?.take !== take) return
        take.add(pcm)
        if (take.isFull) interrupt(FULL)
    }

    /** The computer has no model, so the user should not go on speaking. */
    private fun cannotWrite(take: Take, reason: String) {
        val current = running?.takeIf { it.take === take && take.stage == Take.Stage.Recording } ?: return
        if (take.length >= WORTH_KEEPING) return interrupt(reason)
        discard(current.composer)
        toasts.error(reason)
    }

    /** Ends the recording and keeps it, because of [reason]. */
    fun interrupt(reason: String) {
        val current = running ?: return
        turnOff()
        // Otherwise it is on its way to the computer already.
        if (current.take.stage != Take.Stage.Recording) return
        if (current.take.length < TOO_SHORT) current.composer.speech = null else current.take.keep(reason)
    }

    /** The user left the chat. */
    fun chatLeft() {
        starting?.cancel()
        val take = running?.take ?: return
        interrupt(LEFT_CHAT)
        if (take.problem == LEFT_CHAT) toasts.show(STAYS)
    }

    fun appLeft() {
        starting?.cancel()
        interrupt(LEFT_APP)
    }

    private fun turnOff() {
        running?.sound?.close()
        running = null
    }

    fun discard(composer: Composer) {
        val take = composer.speech ?: return
        if (running?.take === take) turnOff()
        take.writing?.cancel()
        composer.speech = null
    }

    /** The user does not want to wait for the text any longer; the recording stays. */
    fun stopWriting(composer: Composer) {
        val take = composer.speech?.takeIf { it.stage == Take.Stage.Writing } ?: return
        if (running?.take === take) turnOff()
        take.writing?.cancel()
        take.keep(STOPPED)
    }

    /**
     * Ends the recording of [chat] and puts its text into the message field, or tries that again.
     * [send] then sends the message.
     */
    fun write(session: ComputerSession, chat: OpenChat, send: (() -> Unit)? = null) {
        val composer = chat.composer
        val take = composer.speech?.takeIf { it.stage != Take.Stage.Writing } ?: return
        take.write()
        take.writing = scope.launch {
            if (running?.take === take) {
                // The last word fades out.
                delay(TAIL)
                if (running?.take === take) turnOff()
            }
            val text = try {
                if (take.length < TOO_SHORT) "" else writtenDown(session, take)
            } catch (error: ApiException) {
                take.keep(error.message.orEmpty())
                if (error.status == 401) session.report(error)
                return@launch
            }
            composer.speech = null
            if (text.isBlank()) return@launch toasts.show(NOTHING_SAID)
            composer.insert(text)
            if (send != null) send(session, chat, send)
        }
    }

    private suspend fun writtenDown(session: ComputerSession, take: Take): String {
        val most = session.me?.dictationSeconds ?: OLD_LIMIT_SECONDS
        return recordingParts(take.sound(), most).map { session.api.dictate(it).trim() }.filter { it.isNotEmpty() }.joinToString(" ")
    }

    private fun send(session: ComputerSession, chat: OpenChat, send: () -> Unit) {
        if (isOnScreen() && session.openChat?.ref == chat.ref) return send()
        // Nobody could answer a question now.
        ChatActions(session).send(chat) { toasts.show(NOT_SENT) }
    }

    companion object {
        /** The computer says one of these when it needs something from the user first. */
        private val MISSING = setOf("no_model", "downloading", "not_open")
        private val TAIL = 300.milliseconds
        private val TOO_SHORT = 300.milliseconds
        private val WORTH_KEEPING = 3.seconds

        /** What CresoEdit up to 5.1 takes at once. */
        private const val OLD_LIMIT_SECONDS = 310

        const val IN_CALL = "Hang up the Live call to dictate a message."
        const val NO_MICROPHONE = "The microphone is not available right now."
        const val INTERRUPTED = "Something else needed the microphone. This is what you said until then."
        const val FULL = "A recording can be 10 minutes long. This is what you said until then."
        const val LEFT_CHAT = "The recording ended when you left the chat."
        const val STAYS = "Your recording is kept in its chat."
        const val LEFT_APP = "The recording ended when you left the app."
        const val CALLED = "The recording ended when the Live call started."
        const val STOPPED = "The recording is not written down yet."
        const val NOTHING_SAID = "The computer heard no words in the recording."
        const val NOT_SENT = "The dictated message is in its message field. You sent almost the same a moment ago."
    }
}
