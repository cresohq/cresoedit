package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.ReadAloudEvent
import dev.creso.edit.api.ReadAloudReason
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.ReplyAudio
import dev.creso.edit.platform.ReplySound
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** A reply of an agent. */
data class Reply(val chat: ChatRef, val message: Long)

/**
 * Reads replies aloud, one at a time and only after a tap. The computer makes the sound. Nothing
 * of it exists while nothing is read.
 */
class ReadingAloud(private val audio: ReplyAudio, private val scope: CoroutineScope, private val toasts: Toasts) {
    /** The reply that is read now, or that the computer prepares. */
    var current by mutableStateOf<Reply?>(null)
        private set
    private var job: Job? = null

    /** Reads [reply] from the computer behind [api], or stops when it is read already. */
    fun toggle(api: CompanionApi, reply: Reply) {
        val isRead = current == reply
        stop()
        if (isRead) return
        // Tells this reading from a later one of the same reply.
        val wanted = reply.copy()
        current = wanted
        job = scope.launch {
            val problem = read(api, wanted)
            if (current !== wanted) return@launch
            current = null
            problem?.let(toasts::error)
        }
    }

    fun stop() {
        current = null
        job?.cancel()
        job = null
    }

    /** Returns why it could not be read to the end, or `null`. */
    private suspend fun read(api: CompanionApi, wanted: Reply): String? {
        val connection = try {
            api.readAloud(wanted.chat.workspaceId, wanted.chat.chatId, wanted.message)
        } catch (_: NoAnswerException) {
            return CompanionApi.NO_ANSWER
        }
        var sound: ReplySound? = null
        try {
            while (true) {
                when (val event = connection.receive()) {
                    // Music goes on until there is something to hear.
                    is ReadAloudEvent.Sound -> {
                        val open = sound ?: audio.start { if (current === wanted) stop() }.also { sound = it }
                        open.play(event.pcm)
                    }
                    is ReadAloudEvent.Ended -> {
                        if (event.reason == ReadAloudReason.Done) sound?.awaitSilence()
                        return event.message ?: FAILED.takeIf { event.reason == ReadAloudReason.Failed }
                    }
                    null -> return LOST
                }
            }
        } finally {
            sound?.close()
            connection.close()
        }
    }

    companion object {
        const val LOST = "The connection to the computer broke while it was reading."
        private const val FAILED = "The computer could not read this reply aloud."
    }
}
