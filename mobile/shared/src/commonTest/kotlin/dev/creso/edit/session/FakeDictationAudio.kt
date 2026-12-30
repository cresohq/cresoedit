package dev.creso.edit.session

import dev.creso.edit.platform.DictationAudio
import dev.creso.edit.platform.DictationSound

/** The microphone of a made-up phone. */
internal class FakeDictationAudio : DictationAudio {
    var problem: String? = null
    var isAvailable = true
    val sounds = mutableListOf<Recorded>()

    override suspend fun prepare(): String? = problem

    override fun start(onSound: (ByteArray) -> Unit, onInterrupted: () -> Unit): DictationSound? =
        if (isAvailable) Recorded(onSound, onInterrupted).also(sounds::add) else null

    class Recorded(private val onSound: (ByteArray) -> Unit, val interrupt: () -> Unit) : DictationSound {
        var isClosed = false
            private set

        /** The user speaks for [tenths] of a second. */
        fun hear(tenths: Int) = repeat(tenths) { if (!isClosed) onSound(TENTH) }

        override fun close() {
            isClosed = true
        }
    }

    companion object {
        /** Samples of 0x1010. */
        val TENTH = ByteArray(3_200) { 0x10 }
    }
}
