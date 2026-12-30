package dev.creso.edit.call

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/** A microphone or speaker of the phone. The system gives each one a new [id] when it is connected. */
data class SoundDevice(val id: Int, val kind: Kind) {
    enum class Kind { BluetoothClassic, BluetoothLe, Wired, Other }
}

/**
 * The Bluetooth headset a call talks through, one of [outputs], or `null` when the system finds the right
 * microphone and speaker itself. A headset with a cable was plugged in to be used, so it comes first.
 */
fun chooseHeadset(outputs: List<SoundDevice>, inputs: List<SoundDevice>): SoundDevice? {
    if (outputs.any { it.kind == SoundDevice.Kind.Wired }) return null
    return listOf(SoundDevice.Kind.BluetoothLe, SoundDevice.Kind.BluetoothClassic).firstNotNullOfOrNull { kind ->
        outputs.firstOrNull { it.kind == kind }?.takeIf { inputs.any { input -> input.kind == kind } }
    }
}

/** What hears the user. */
sealed interface CallInput {
    /** The app records with the microphone the system chooses: there is no Bluetooth headset. */
    data object Phone : CallInput

    /** The app records with this headset, and the voice has to use the same connection. */
    data class Headset(val device: SoundDevice) : CallInput

    /** The app cannot use the microphone of the headset, but the speech recognition may find a way. */
    data object Recognition : CallInput
}

/** With [isSwitching], a headset is being turned on; [input] is what works until then. */
data class CallRoute(val input: CallInput, val isSwitching: Boolean = false)

/** Turns the microphone of a headset on and off. */
interface HeadsetSwitch {
    /** Returns `true` as soon as [headset] is in use, which can take seconds, or `false` when it is refused. */
    suspend fun turnOn(headset: SoundDevice): Boolean

    /** Gives the sound back to the system. */
    fun turnOff()

    /** Nobody wants to hear about headsets any more. */
    fun close()
}

/**
 * Keeps the microphone of a Bluetooth headset on during a call: turning it on for every sentence would
 * lose the first words. Used from the main thread.
 */
class HeadsetRoute(private val scope: CoroutineScope, private val switch: HeadsetSwitch) {
    private val current = MutableStateFlow(CallRoute(CallInput.Phone))
    val route: StateFlow<CallRoute> = current.asStateFlow()

    private var headset: SoundDevice? = null

    /** What [switch] was asked for last. */
    private var requested: SoundDevice? = null
    private var switching: Job? = null
    private var isBroken = false
    private var timesLost = 0
    private var isWanted = true
    private var isPaused = false

    /** A headset came or went; see [chooseHeadset]. */
    fun connected(headset: SoundDevice?) {
        if (headset == this.headset) return
        this.headset = headset
        startAfresh()
        update()
    }

    /** Whether the app records at all. Without that, the headset sounds better with its microphone off. */
    fun want(isWanted: Boolean) {
        this.isWanted = isWanted
        update()
    }

    /** A phone call needs the headset. */
    fun pause() {
        isPaused = true
        update()
    }

    fun resume() {
        if (!isPaused) return
        isPaused = false
        startAfresh()
        update()
    }

    /** The system took the headset away although it is still connected. */
    fun lost() {
        if (current.value.input !is CallInput.Headset) return
        timesLost += 1
        if (timesLost >= MOST_LOSSES) return failed()
        requested = null
        update()
    }

    /** The headset is on, but its microphone cannot be used. It is not tried again until something changes. */
    fun failed() {
        isBroken = true
        update()
    }

    /** What to listen with, once it is ready. */
    suspend fun input(): CallInput = route.first { !it.isSwitching }.input

    fun close() {
        turnOff()
        switch.close()
    }

    private fun startAfresh() {
        isBroken = false
        timesLost = 0
    }

    private fun update() {
        val headset = headset
        when {
            headset == null -> settle(CallInput.Phone)
            !isWanted || isPaused || isBroken -> settle(CallInput.Recognition)
            headset != requested -> turnOn(headset)
        }
    }

    private fun settle(input: CallInput) {
        turnOff()
        current.value = CallRoute(input)
    }

    private fun turnOn(headset: SoundDevice) {
        switching?.cancel()
        requested = headset
        // What was in use may go on until the headset is ready, but not a headset that is gone.
        val until = current.value.input.takeIf { it !is CallInput.Headset } ?: CallInput.Phone
        current.value = CallRoute(until, isSwitching = true)
        switching = scope.launch {
            if (withTimeoutOrNull(LONGEST_SWITCH) { switch.turnOn(headset) } == true) {
                current.value = CallRoute(CallInput.Headset(headset))
            } else {
                failed()
            }
        }
    }

    private fun turnOff() {
        switching?.cancel()
        switching = null
        if (requested == null) return
        requested = null
        switch.turnOff()
    }

    companion object {
        /** Most headsets need one or two seconds. The voice waits meanwhile. */
        val LONGEST_SWITCH = 5.seconds
        const val MOST_LOSSES = 3
    }
}
