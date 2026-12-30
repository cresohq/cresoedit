package dev.creso.edit.platform

/** The microphone for dictated messages. Nothing of it is on before the user taps the button. */
interface DictationAudio {
    /** Asks for the microphone. Returns why it cannot be used, or `null`. */
    suspend fun prepare(): String?

    /**
     * Records until the result is closed, or returns `null` when there is no microphone now. Call it
     * while the app is on screen. [onSound] gets everything that is recorded, piece by piece: 16 kHz
     * mono, 16-bit little-endian. [onInterrupted] is called when something else, such as a phone call,
     * takes the microphone; nothing follows then. Both are called on the main thread, and not before
     * this returns.
     */
    fun start(onSound: (ByteArray) -> Unit, onInterrupted: () -> Unit): DictationSound?
}

/** A running recording. Used from the main thread. */
interface DictationSound {
    /** Turns off the microphone at once. Nothing is reported after it. */
    fun close()
}
