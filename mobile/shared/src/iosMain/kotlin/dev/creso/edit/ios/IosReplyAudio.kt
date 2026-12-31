package dev.creso.edit.ios

import dev.creso.edit.platform.CallSound
import dev.creso.edit.platform.ReplyAudio
import dev.creso.edit.platform.ReplySound
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import platform.AVFAudio.AVAudioEngine
import platform.AVFAudio.AVAudioEngineConfigurationChangeNotification
import platform.AVFAudio.AVAudioFormat
import platform.AVFAudio.AVAudioPCMBuffer
import platform.AVFAudio.AVAudioPlayerNode
import platform.AVFAudio.AVAudioPlayerNodeCompletionDataPlayedBack
import platform.AVFAudio.AVAudioSession
import platform.AVFAudio.AVAudioSessionCategoryPlayback
import platform.AVFAudio.AVAudioSessionInterruptionNotification
import platform.AVFAudio.AVAudioSessionInterruptionTypeBegan
import platform.AVFAudio.AVAudioSessionInterruptionTypeKey
import platform.AVFAudio.AVAudioSessionModeSpokenAudio
import platform.AVFAudio.AVAudioSessionRouteChangeNotification
import platform.AVFAudio.AVAudioSessionRouteChangeReasonKey
import platform.AVFAudio.AVAudioSessionRouteChangeReasonOldDeviceUnavailable
import platform.AVFAudio.AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation
import platform.AVFAudio.setActive
import platform.Foundation.NSNotification
import platform.Foundation.NSNotificationCenter
import platform.Foundation.NSNumber
import platform.Foundation.NSOperationQueue
import platform.darwin.NSObjectProtocol
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_main_queue

/** Replies over the loudspeaker or the headphones, without the microphone of a Live call. */
class IosReplyAudio : ReplyAudio {
    override fun start(onInterrupted: () -> Unit): ReplySound = IosReplySound(onInterrupted)
}

@OptIn(ExperimentalForeignApi::class)
private class IosReplySound(private val onInterrupted: () -> Unit) : ReplySound {
    private val session = AVAudioSession.sharedInstance()
    private val engine = AVAudioEngine()
    private val player = AVAudioPlayerNode()
    private val format = AVAudioFormat(standardFormatWithSampleRate = CallSound.SAMPLE_RATE.toDouble(), channels = 1u)

    /** Sound that was not heard yet, first the one that plays. */
    private val waiting = ArrayDeque<AVAudioPCMBuffer>()
    private val left = MutableStateFlow(0)
    private var played = 0L

    override val playedBytes: Long get() = played

    /** Grows when the player starts over; what an earlier round reports is out of date. */
    private var round = 0
    private val observers: List<NSObjectProtocol>

    init {
        session.setCategory(AVAudioSessionCategoryPlayback, AVAudioSessionModeSpokenAudio, 0u, null)
        session.setActive(true, null)
        engine.attachNode(player)
        engine.connect(player, engine.mainMixerNode, format)
        observers = listOf(
            // Another output has another format: the engine stops and has to start with it.
            observe(AVAudioEngineConfigurationChangeNotification, engine) { startOver() },
            observe(AVAudioSessionInterruptionNotification, session) {
                if (it.number(AVAudioSessionInterruptionTypeKey) == AVAudioSessionInterruptionTypeBegan) onInterrupted()
            },
            // The headphones are gone, and the loudspeaker would go on.
            observe(AVAudioSessionRouteChangeNotification, session) {
                if (it.number(AVAudioSessionRouteChangeReasonKey) == AVAudioSessionRouteChangeReasonOldDeviceUnavailable) onInterrupted()
            },
        )
        startOver()
    }

    private fun observe(name: String?, sender: Any?, action: (NSNotification?) -> Unit): NSObjectProtocol =
        NSNotificationCenter.defaultCenter.addObserverForName(name, sender, NSOperationQueue.mainQueue, action)

    private fun NSNotification?.number(key: String?) = (this?.userInfo?.get(key) as? NSNumber)?.unsignedLongValue

    private fun startOver() {
        engine.prepare()
        if (!engine.isRunning() && !engine.startAndReturnError(null)) {
            onInterrupted()
            return
        }
        round += 1
        player.stop()
        waiting.forEach(::schedule)
        player.play()
    }

    override fun play(pcm: ByteArray) {
        val buffer = pcm.toBuffer(format) ?: return
        waiting.addLast(buffer)
        left.value = waiting.size
        if (engine.isRunning()) schedule(buffer)
    }

    private fun schedule(buffer: AVAudioPCMBuffer) {
        val current = round
        player.scheduleBuffer(buffer, AVAudioPlayerNodeCompletionDataPlayedBack) {
            // The system reports it on a thread of its own.
            dispatch_async(dispatch_get_main_queue()) {
                if (current == round) {
                    waiting.removeFirstOrNull()
                    played += buffer.frameLength.toLong() * 2L
                    left.value = waiting.size
                }
            }
        }
    }

    override suspend fun awaitSilence() {
        left.first { it == 0 }
    }

    override fun close() {
        observers.forEach(NSNotificationCenter.defaultCenter::removeObserver)
        round += 1
        waiting.clear()
        player.stop()
        engine.stop()
        session.setActive(false, AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation, null)
    }
}
