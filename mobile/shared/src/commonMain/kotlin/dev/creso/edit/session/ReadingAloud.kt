package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.ReadAloudEvent
import dev.creso.edit.api.ReadAloudReason
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Chime
import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.ReplyAudio
import dev.creso.edit.platform.ReplySound
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select

/** A reply of an agent. */
data class Reply(val chat: ChatRef, val message: Long)

/**
 * Reads replies aloud, one at a time: after a tap, or as the answer to a dictated message
 * ([SpokenReplies]). The computer makes the sound. Nothing of it exists while nothing is read.
 */
class ReadingAloud(
    private val audio: ReplyAudio,
    private val scope: CoroutineScope,
    private val toasts: Toasts,
    private val settings: KeyValueStore,
) {
    private sealed interface Item {
        /** [byItself]: the answer to a dictated message, without the notes before it. */
        class Read(val api: CompanionApi, val reply: Reply, val byItself: Boolean) : Item

        /** A short sound. */
        data object Signal : Item
    }

    /** Why a reply was not read to its end. */
    private class Problem(val text: String, val isMissing: Boolean = false)

    /** The reply that is read now, or that the computer prepares. */
    var current by mutableStateOf<Reply?>(null)
        private set
    private var job: Job? = null

    /** What follows. Every [job] has its own list. */
    private var next = ArrayDeque<Item>()

    /** Reads [reply] from the computer behind [api], or stops when it is read already. */
    fun toggle(api: CompanionApi, reply: Reply) {
        val isRead = current == reply
        stop()
        if (!isRead) add(Item.Read(api, reply.copy(), byItself = false))
    }

    /** Reads the answer in [reply] after what is read now. */
    fun readAnswer(api: CompanionApi, reply: Reply) = add(Item.Read(api, reply.copy(), byItself = true))

    /** Tells the user with a short sound that a chat needs them. */
    fun signal() = add(Item.Signal)

    /** Says why dictated messages get no spoken answer, unless the user knows. */
    fun tellOnce(text: String) {
        if (settings.get(TOLD) == text) return
        settings.set(TOLD, text)
        toasts.show(text)
    }

    fun stop() {
        current = null
        next = ArrayDeque()
        job?.cancel()
        job = null
    }

    /** Stops, and waits until the sound of the phone is free. */
    suspend fun silence() {
        val stopped = job
        stop()
        stopped?.join()
    }

    private fun add(item: Item) {
        next.addLast(item)
        if (job?.isActive == true) return
        if (item is Item.Read) current = item.reply
        val items = next
        job = scope.launch {
            while (true) play(items.removeFirstOrNull() ?: break)
        }
    }

    private suspend fun play(item: Item) {
        when (item) {
            Item.Signal -> playSignal()
            is Item.Read -> {
                // Tells this reading from a later one of the same reply.
                val wanted = item.reply
                current = wanted
                val problem = read(item)
                if (current !== wanted) return
                current = null
                when {
                    problem == null -> if (item.byItself) settings.set(TOLD, null)
                    item.byItself && problem.isMissing -> tellOnce(problem.text)
                    else -> toasts.error(problem.text)
                }
            }
        }
    }

    private suspend fun playSignal() {
        val interrupted = CompletableDeferred<Unit>()
        val sound = audio.start { interrupted.complete(Unit) }
        try {
            sound.play(Chime.PCM)
            val played = scope.launch { sound.awaitSilence() }
            try {
                select {
                    played.onJoin {}
                    interrupted.onAwait {}
                }
            } finally {
                played.cancel()
            }
        } finally {
            sound.close()
        }
    }

    /** Returns why it could not be read to the end, or `null`. */
    private suspend fun read(item: Item.Read): Problem? {
        val wanted = item.reply
        val connection = try {
            item.api.readAloud(wanted.chat.workspaceId, wanted.chat.chatId, wanted.message, onlyAnswer = item.byItself)
        } catch (_: NoAnswerException) {
            return Problem(CompanionApi.NO_ANSWER)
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
                        val text = event.message ?: FAILED.takeIf { event.reason == ReadAloudReason.Failed } ?: return null
                        return Problem(text, isMissing = sound == null && event.message != null)
                    }
                    null -> return Problem(LOST)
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

        /** What [tellOnce] said last. */
        private const val TOLD = "spoken_replies_told"
    }
}
