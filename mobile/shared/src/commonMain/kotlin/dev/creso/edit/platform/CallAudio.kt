package dev.creso.edit.platform

import dev.creso.edit.call.CallStatus
import kotlin.time.Instant

/** Speech recognition and sound for Live calls, from the phone itself. */
interface CallAudio {
    /** Language of the phone, for example `de-DE`. */
    val language: String

    /** Asks for what a call needs. Returns why there cannot be one, or `null`. */
    suspend fun prepare(): String?

    /**
     * Takes over the sound of the phone and keeps the app running, also with the screen off, until
     * the result is closed. Call it while the app is on screen.
     */
    fun start(onEvent: (CallAudioEvent) -> Unit): CallSound
}

/** Something outside of the app changed a call. */
enum class CallAudioEvent {
    /** Another call or an alarm needs the microphone. */
    Paused,
    Resumed,

    /** The user ended the call from outside of the app. */
    HangUp,
}

/** Ears and voice of one call. Used from the main thread. */
interface CallSound {
    /**
     * Listens for one utterance, which ends with a pause. [onReady] is called with `true` once nothing the user says
     * is lost any more, which can take a moment, and with `false` when a change of the microphone interrupts
     * that. [onText] gets what was understood so far.
     * [onSound] gets everything the app records meanwhile, also silence: 16 kHz mono, 16-bit
     * little-endian. Cancelling it turns off the microphone.
     */
    suspend fun listen(language: String, onReady: (Boolean) -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard

    /** Plays [pcm] after what is playing already: 24 kHz mono, 16-bit little-endian. */
    fun play(pcm: ByteArray)

    /** Waits until nothing is left to play. */
    suspend fun awaitSilence()

    /** The user wants to go on after [CallAudioEvent.Paused], in case the system does not report its end. */
    fun resume()

    /** Forgets what was not played yet. */
    fun stopPlaying()

    /**
     * The state of the call changed. The phone shows it outside of the app until [close], where it can, with the
     * time since [since], which it counts itself. Others may see that: it must not show what the call is about.
     */
    fun show(status: CallStatus, since: Instant?)

    fun close()

    companion object {
        const val SAMPLE_RATE = 24_000
    }
}

/** How [CallSound.listen] ended. */
sealed interface Heard {
    /** With [isRecorded], the sound the app recorded has all of [text]. */
    data class Words(val text: String, val isRecorded: Boolean = false) : Heard

    /** Nobody spoke, or nothing could be understood. */
    data object Nothing : Heard

    /** The phone cannot recognize speech now. */
    data class Failed(val reason: String) : Heard
}
