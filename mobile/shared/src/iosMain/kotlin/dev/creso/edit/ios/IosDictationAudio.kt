package dev.creso.edit.ios

import dev.creso.edit.call.Downsampler
import dev.creso.edit.platform.DictationAudio
import dev.creso.edit.platform.DictationSound
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.get
import kotlinx.coroutines.suspendCancellableCoroutine
import platform.AVFAudio.AVAudioEngine
import platform.AVFAudio.AVAudioEngineConfigurationChangeNotification
import platform.AVFAudio.AVAudioSession
import platform.AVFAudio.AVAudioSessionCategoryOptionAllowBluetooth
import platform.AVFAudio.AVAudioSessionCategoryRecord
import platform.AVFAudio.AVAudioSessionInterruptionNotification
import platform.AVFAudio.AVAudioSessionInterruptionTypeBegan
import platform.AVFAudio.AVAudioSessionInterruptionTypeKey
import platform.AVFAudio.AVAudioSessionModeDefault
import platform.AVFAudio.AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation
import platform.AVFAudio.setActive
import platform.Foundation.NSNotification
import platform.Foundation.NSNotificationCenter
import platform.Foundation.NSNumber
import platform.Foundation.NSOperationQueue
import platform.darwin.NSObjectProtocol
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_main_queue
import kotlin.coroutines.resume

/** Records dictated messages. The system's speech recognition has no part in it. */
class IosDictationAudio : DictationAudio {
    override suspend fun prepare(): String? {
        val mayRecord = suspendCancellableCoroutine { waiting ->
            AVAudioSession.sharedInstance().requestRecordPermission { waiting.resume(it) }
        }
        return if (mayRecord) null else "Allow the microphone for CresoEdit in the system settings."
    }

    override fun start(onSound: (ByteArray) -> Unit, onInterrupted: () -> Unit): DictationSound? {
        val sound = IosDictationSound(onSound, onInterrupted)
        if (sound.record()) return sound
        sound.close()
        return null
    }
}

@OptIn(ExperimentalForeignApi::class)
private class IosDictationSound(private val onSound: (ByteArray) -> Unit, private val onInterrupted: () -> Unit) : DictationSound {
    private val session = AVAudioSession.sharedInstance()
    private val engine = AVAudioEngine()
    private var isClosed = false
    private var hasTap = false
    private val observers: List<NSObjectProtocol> = listOf(
        // A headset came or went: the engine stops and has to start with the new microphone.
        observe(AVAudioEngineConfigurationChangeNotification, engine) {
            if (!isClosed && !engine.isRunning() && !record()) onInterrupted()
        },
        observe(AVAudioSessionInterruptionNotification, session) {
            val type = it?.userInfo?.get(AVAudioSessionInterruptionTypeKey) as? NSNumber
            if (!isClosed && type?.unsignedLongValue == AVAudioSessionInterruptionTypeBegan) onInterrupted()
        },
    )

    private fun observe(name: String?, sender: Any?, action: (NSNotification?) -> Unit): NSObjectProtocol =
        NSNotificationCenter.defaultCenter.addObserverForName(name, sender, NSOperationQueue.mainQueue, action)

    /** Returns whether the microphone is on. */
    fun record(): Boolean {
        session.setCategory(AVAudioSessionCategoryRecord, AVAudioSessionModeDefault, AVAudioSessionCategoryOptionAllowBluetooth, null)
        if (!session.setActive(true, null)) return false
        removeTap()
        val input = engine.inputNode
        val format = input.outputFormatForBus(0u)
        // Without a microphone the system would end the app.
        if (format.sampleRate == 0.0 || format.channelCount == 0u) return false
        val downsampler = Downsampler(format.sampleRate)
        // The system calls it on a thread of its own.
        input.installTapOnBus(0u, (format.sampleRate / PIECES_PER_SECOND).toUInt(), format) { buffer, _ ->
            buffer?.floatChannelData?.get(0)?.let { samples ->
                val pcm = downsampler.convert(buffer.frameLength.toInt()) { samples[it] }
                dispatch_async(dispatch_get_main_queue()) { if (!isClosed) onSound(pcm) }
            }
        }
        hasTap = true
        engine.prepare()
        return engine.startAndReturnError(null)
    }

    private fun removeTap() {
        if (hasTap) engine.inputNode.removeTapOnBus(0u)
        hasTap = false
    }

    override fun close() {
        isClosed = true
        observers.forEach(NSNotificationCenter.defaultCenter::removeObserver)
        removeTap()
        engine.stop()
        session.setActive(false, AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation, null)
    }

    private companion object {
        const val PIECES_PER_SECOND = 10
    }
}
