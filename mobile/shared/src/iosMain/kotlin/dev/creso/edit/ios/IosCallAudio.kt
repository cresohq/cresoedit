package dev.creso.edit.ios

import dev.creso.edit.call.CallStatus
import dev.creso.edit.platform.CallAudio
import dev.creso.edit.platform.CallAudioEvent
import dev.creso.edit.platform.CallSound
import dev.creso.edit.platform.Heard
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.datetime.toNSDate
import platform.AVFAudio.AVAudioEngine
import platform.AVFAudio.AVAudioEngineConfigurationChangeNotification
import platform.AVFAudio.AVAudioFormat
import platform.AVFAudio.AVAudioPCMBuffer
import platform.AVFAudio.AVAudioPlayerNode
import platform.AVFAudio.AVAudioPlayerNodeCompletionDataPlayedBack
import platform.AVFAudio.AVAudioSession
import platform.AVFAudio.AVAudioSessionCategoryOptionAllowBluetooth
import platform.AVFAudio.AVAudioSessionCategoryOptionDefaultToSpeaker
import platform.AVFAudio.AVAudioSessionCategoryPlayAndRecord
import platform.AVFAudio.AVAudioSessionInterruptionNotification
import platform.AVFAudio.AVAudioSessionInterruptionTypeBegan
import platform.AVFAudio.AVAudioSessionInterruptionTypeKey
import platform.AVFAudio.AVAudioSessionModeDefault
import platform.AVFAudio.AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation
import platform.AVFAudio.setActive
import platform.Foundation.NSLocale
import platform.Foundation.NSNotification
import platform.Foundation.NSNotificationCenter
import platform.Foundation.NSNumber
import platform.Foundation.NSOperationQueue
import platform.Foundation.preferredLanguages
import platform.Speech.SFSpeechRecognizer
import platform.Speech.SFSpeechRecognizerAuthorizationStatus
import platform.UIKit.UIApplicationDidBecomeActiveNotification
import platform.darwin.NSObjectProtocol
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_main_queue
import kotlin.coroutines.resume
import kotlin.time.Instant

/** Live calls with the speech recognition of iOS, on the phone itself where it can do that. */
class IosCallAudio(private val display: CallDisplay?) : CallAudio {
    override val language: String get() = NSLocale.preferredLanguages.firstOrNull() as? String ?: "en-US"

    override suspend fun prepare(): String? = when {
        !mayRecord() -> "Allow the microphone for CresoEdit in the system settings."
        !mayRecognize() -> "Allow speech recognition for CresoEdit in the system settings."
        else -> null
    }

    private suspend fun mayRecord(): Boolean = suspendCancellableCoroutine { waiting ->
        AVAudioSession.sharedInstance().requestRecordPermission { waiting.resume(it) }
    }

    private suspend fun mayRecognize(): Boolean = suspendCancellableCoroutine { waiting ->
        SFSpeechRecognizer.requestAuthorization {
            waiting.resume(it == SFSpeechRecognizerAuthorizationStatus.SFSpeechRecognizerAuthorizationStatusAuthorized)
        }
    }

    override fun start(onEvent: (CallAudioEvent) -> Unit): CallSound = IosCallSound(display, onEvent)
}

/** One audio engine for the microphone and the voice. It keeps the app running with the screen off. */
@OptIn(ExperimentalForeignApi::class)
private class IosCallSound(private val display: CallDisplay?, private val onEvent: (CallAudioEvent) -> Unit) : CallSound {
    private val session = AVAudioSession.sharedInstance()
    private val engine = AVAudioEngine()
    private val player = AVAudioPlayerNode()
    private val format = AVAudioFormat(standardFormatWithSampleRate = CallSound.SAMPLE_RATE.toDouble(), channels = 1u)
    private val ear = Ear(engine)

    /** Sound that was not heard yet, first the one that plays. */
    private val waiting = ArrayDeque<AVAudioPCMBuffer>()
    private val left = MutableStateFlow(0)

    /** Grows when the player starts over; what an earlier round reports is out of date. */
    private var round = 0
    private var isInterrupted = false
    private val observers: List<NSObjectProtocol>

    init {
        val options = AVAudioSessionCategoryOptionDefaultToSpeaker or AVAudioSessionCategoryOptionAllowBluetooth
        session.setCategory(AVAudioSessionCategoryPlayAndRecord, AVAudioSessionModeDefault, options, null)
        engine.attachNode(player)
        engine.connect(player, engine.mainMixerNode, format)
        observers = listOf(
            // A headset came or went: the engine stops and has to start with the new one.
            observe(AVAudioEngineConfigurationChangeNotification, engine) { startOver() },
            observe(AVAudioSessionInterruptionNotification, session, ::interrupted),
            // iOS does not report the end of every interruption.
            observe(UIApplicationDidBecomeActiveNotification, null) { resume() },
        )
        startOver()
        display?.start { onEvent(CallAudioEvent.HangUp) }
    }

    private fun observe(name: String?, sender: Any?, action: (NSNotification?) -> Unit): NSObjectProtocol =
        NSNotificationCenter.defaultCenter.addObserverForName(name, sender, NSOperationQueue.mainQueue, action)

    private fun interrupted(notification: NSNotification?) {
        val type = notification?.userInfo?.get(AVAudioSessionInterruptionTypeKey) as? NSNumber
        if (type?.unsignedLongValue == AVAudioSessionInterruptionTypeBegan) {
            ear.close()
            isInterrupted = true
            onEvent(CallAudioEvent.Paused)
        } else {
            resume()
        }
    }

    /** Stays on hold when something else, such as a phone call, still has the sound. */
    override fun resume() {
        if (!isInterrupted || !session.setActive(true, null)) return
        isInterrupted = false
        startOver()
        onEvent(CallAudioEvent.Resumed)
    }

    private fun startOver() {
        ear.close()
        if (isInterrupted) return
        session.setActive(true, null)
        // Asking for the input makes it part of the engine, so it does not stop again for it later.
        engine.inputNode
        engine.prepare()
        if (!engine.isRunning() && !engine.startAndReturnError(null)) return
        round += 1
        player.stop()
        waiting.forEach(::schedule)
        player.play()
    }

    override suspend fun listen(language: String, onReady: (Boolean) -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard =
        ear.listen(language, onReady, onText, onSound)

    override fun play(pcm: ByteArray) {
        val buffer = pcm.toBuffer(format) ?: return
        waiting.addLast(buffer)
        left.value = waiting.size
        if (engine.isRunning()) schedule(buffer) else startOver()
    }

    private fun schedule(buffer: AVAudioPCMBuffer) {
        val current = round
        player.scheduleBuffer(buffer, AVAudioPlayerNodeCompletionDataPlayedBack) {
            // The system reports it on a thread of its own.
            dispatch_async(dispatch_get_main_queue()) {
                if (current == round) {
                    waiting.removeFirstOrNull()
                    left.value = waiting.size
                }
            }
        }
    }

    override suspend fun awaitSilence() {
        left.first { it == 0 }
    }

    override fun stopPlaying() {
        silence()
        if (engine.isRunning()) player.play()
    }

    private fun silence() {
        round += 1
        waiting.clear()
        left.value = 0
        player.stop()
    }

    override fun show(status: CallStatus, since: Instant?) {
        display?.show(status, since?.toNSDate())
    }

    override fun close() {
        observers.forEach(NSNotificationCenter.defaultCenter::removeObserver)
        ear.close()
        // Starting the player again here would end the app when the system already took the sound away.
        silence()
        engine.stop()
        session.setActive(false, AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation, null)
        display?.end()
    }
}
