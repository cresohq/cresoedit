package dev.creso.edit

import android.media.AudioAttributes
import dev.creso.edit.call.CallInput
import dev.creso.edit.call.CallRoute
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first

/**
 * The voice of a call. It plays as media, and through the connection of a phone call while the microphone
 * of a Bluetooth headset is on, because the headset plays nothing else then. Used from the main thread.
 */
internal class CallVoice(private val media: AudioAttributes, private val scope: CoroutineScope) {
    private val talk = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private var attributes = media
    private var player = PcmPlayer(media, scope)

    /** Whether the voice waits in [held] while a headset is being turned on. */
    private val isWaiting = MutableStateFlow(false)
    private val held = mutableListOf<ByteArray>()

    fun follow(route: CallRoute) {
        if (route.isSwitching) return hold()
        val next = if (route.input is CallInput.Headset) talk else media
        if (next !== attributes) {
            hold()
            player.close()
            player = PcmPlayer(next, scope)
            attributes = next
        }
        if (!isWaiting.value) return
        isWaiting.value = false
        held.forEach(player::play)
        held.clear()
    }

    private fun hold() {
        if (isWaiting.value) return
        isWaiting.value = true
        held += player.takeRest()
    }

    fun play(pcm: ByteArray) {
        if (isWaiting.value) held += pcm else player.play(pcm)
    }

    /** See [PcmPlayer.awaitSilence]. */
    suspend fun awaitSilence() {
        while (true) {
            isWaiting.first { !it }
            val current = player
            current.awaitSilence()
            if (current === player && !isWaiting.value) return
        }
    }

    fun stop() {
        held.clear()
        player.stop()
    }

    fun close() = player.close()
}
