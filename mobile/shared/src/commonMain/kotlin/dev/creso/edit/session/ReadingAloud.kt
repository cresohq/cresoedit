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
import dev.creso.edit.logic.PlaybackProgress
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

/** A reply that is being read aloud or paused so it can resume where it stopped. */
data class ReadingState(
    val reply: Reply,
    /** Whether only the final answer after the last tool is read. */
    val onlyAnswer: Boolean,
    /** Whether the reply has intermediate notes before its final answer. */
    val hasEarlierNotes: Boolean,
    /** True while connecting, speaking, or playing the tail; false while paused. */
    val playing: Boolean,
    /** 0-based sentence index to resume from. */
    val sentence: Int = 0,
    /** Whether resuming starts over, because the computer is too old to say where its sound is in the reply. */
    val startsOver: Boolean = false,
)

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
        /** [byItself]: the answer to a dictated message, started automatically. */
        class Read(
            val api: CompanionApi,
            val reply: Reply,
            val onlyAnswer: Boolean,
            val hasEarlierNotes: Boolean,
            val from: Int,
            val byItself: Boolean,
            /** Goes on after a pause: a problem must not lose the place. */
            val resumes: Boolean = false,
        ) : Item

        /** A short sound. */
        data object Signal : Item
    }

    /** Why a reply was not read to its end. */
    private class Problem(val text: String, val isMissing: Boolean = false, val keepPosition: Boolean = false)

    /** The active or paused reading, or `null` when idle. */
    var state by mutableStateOf<ReadingState?>(null)
        private set

    /** The reply that is actively read now, or that the computer prepares. */
    val current: Reply? get() = state?.takeIf { it.playing }?.reply

    private var job: Job? = null
    private var activeSound: ReplySound? = null

    /** What was heard of the last sound when it was closed, because it does not know that any more. */
    private var heardBytes = 0L
    private var progress = PlaybackProgress()

    /** What follows. Every [job] has its own list. */
    private var next = ArrayDeque<Item>()

    /** Pauses [reply] when it is playing, resumes when paused, or starts reading its final answer. */
    fun toggle(api: CompanionApi, reply: Reply, hasEarlierNotes: Boolean = false) {
        val existing = state?.takeIf { it.reply == reply }
        when {
            existing != null && existing.playing -> pause()
            existing != null -> resume(api)
            else -> read(api, reply, onlyAnswer = true, hasEarlierNotes = hasEarlierNotes)
        }
    }

    /** Starts reading [reply] from its beginning. */
    fun read(
        api: CompanionApi,
        reply: Reply,
        onlyAnswer: Boolean = true,
        hasEarlierNotes: Boolean = false,
    ) {
        stop()
        add(Item.Read(api, reply.copy(), onlyAnswer, hasEarlierNotes, from = 0, byItself = false))
    }

    /** Reads the answer in [reply] after what is read now. */
    fun readAnswer(api: CompanionApi, reply: Reply, hasEarlierNotes: Boolean = false) =
        add(Item.Read(api, reply.copy(), onlyAnswer = true, hasEarlierNotes = hasEarlierNotes, from = 0, byItself = true))

    /** Tells the user with a short sound that a chat needs them. */
    fun signal() = add(Item.Signal)

    /** Says why dictated messages get no spoken answer, unless the user knows. */
    fun tellOnce(text: String) {
        if (settings.get(TOLD) == text) return
        settings.set(TOLD, text)
        toasts.show(text)
    }

    /** Stops sound and the computer, but keeps the sentence position so the user can continue. */
    fun pause() {
        val active = state?.takeIf { it.playing }
        val paused = active?.let(::pausedNow)
        next = ArrayDeque()
        job?.cancel()
        job = null
        activeSound = null
        if (paused != null) state = paused
    }

    /** Resumes a paused reading from its saved sentence. */
    fun resume(api: CompanionApi) {
        val paused = state?.takeIf { !it.playing } ?: return
        if (paused.startsOver) toasts.show(STARTS_OVER)
        stop()
        add(
            Item.Read(
                api, paused.reply.copy(), paused.onlyAnswer, paused.hasEarlierNotes, paused.sentence, byItself = false, resumes = true,
            ),
        )
    }

    /** Switches between reading only the final answer and the whole reply, restarting from sentence 0. */
    fun setOnlyAnswer(api: CompanionApi, onlyAnswer: Boolean) {
        val existing = state ?: return
        read(api, existing.reply, onlyAnswer, existing.hasEarlierNotes)
    }

    fun stop() {
        state = null
        next = ArrayDeque()
        job?.cancel()
        job = null
        activeSound = null
    }

    /** Stops, and waits until the sound of the phone is free. */
    suspend fun silence() {
        val stopped = job
        stop()
        stopped?.join()
    }

    private fun pausedNow(reading: ReadingState): ReadingState {
        val heard = activeSound?.playedBytes ?: heardBytes
        return reading.copy(
            playing = false,
            sentence = progress.sentenceAt(heard) ?: reading.sentence,
            startsOver = heard > 0 && !progress.isKnown,
        )
    }

    private fun add(item: Item) {
        next.addLast(item)
        if (job?.isActive == true) return
        if (item is Item.Read) {
            state = ReadingState(item.reply, item.onlyAnswer, item.hasEarlierNotes, playing = true, sentence = item.from)
        }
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
                progress = PlaybackProgress()
                heardBytes = 0
                state = ReadingState(wanted, item.onlyAnswer, item.hasEarlierNotes, playing = true, sentence = item.from)
                val problem = readItem(item)
                if (current !== wanted) return
                when {
                    problem == null -> {
                        state = null
                        if (item.byItself) settings.set(TOLD, null)
                    }
                    problem.keepPosition || item.resumes -> {
                        state = state?.let(::pausedNow)
                        if (problem.text.isNotEmpty()) toasts.error(problem.text)
                    }
                    else -> {
                        state = null
                        if (item.byItself && problem.isMissing) tellOnce(problem.text) else toasts.error(problem.text)
                    }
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
    private suspend fun readItem(item: Item.Read): Problem? {
        val wanted = item.reply
        val connection = try {
            item.api.readAloud(
                wanted.chat.workspaceId,
                wanted.chat.chatId,
                wanted.message,
                onlyAnswer = item.onlyAnswer,
                from = item.from,
            )
        } catch (_: NoAnswerException) {
            return Problem(CompanionApi.NO_ANSWER)
        }
        var sound: ReplySound? = null
        try {
            while (true) {
                when (val event = connection.receive()) {
                    is ReadAloudEvent.At -> progress.mark(event.at, event.weights, event.tempo)
                    // Music goes on until there is something to hear.
                    is ReadAloudEvent.Sound -> {
                        val open = sound ?: audio.start { if (current === wanted) pause() }.also {
                            sound = it
                            activeSound = it
                        }
                        progress.sound(event.pcm.size)
                        open.play(event.pcm)
                    }
                    is ReadAloudEvent.Ended -> {
                        if (event.reason == ReadAloudReason.Done) {
                            progress.finishStream()
                            sound?.awaitSilence()
                            return null
                        }
                        if (event.reason == ReadAloudReason.Stopped) {
                            return Problem("", keepPosition = true)
                        }
                        val text = event.message ?: FAILED
                        return Problem(text, isMissing = sound == null && event.message != null)
                    }
                    null -> return Problem(LOST, keepPosition = sound != null)
                }
            }
        } finally {
            if (sound != null && activeSound === sound) {
                heardBytes = sound.playedBytes
                activeSound = null
            }
            sound?.close()
            connection.close()
        }
    }

    companion object {
        const val LOST = "The connection to the computer broke while it was reading."
        const val STARTS_OVER = "Reading starts over. To go on where you paused, update CresoEdit on the computer."
        private const val FAILED = "The computer could not read this reply aloud."

        /** What [tellOnce] said last. */
        private const val TOLD = "spoken_replies_told"
    }
}
