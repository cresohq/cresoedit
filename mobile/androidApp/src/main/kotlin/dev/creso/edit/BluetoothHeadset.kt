package dev.creso.edit

import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.annotation.RequiresApi
import dev.creso.edit.call.HeadsetRoute
import dev.creso.edit.call.HeadsetSwitch
import dev.creso.edit.call.SoundDevice
import dev.creso.edit.call.chooseHeadset
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Tells a [HeadsetRoute] about the Bluetooth headsets of the phone and turns on their microphones. This
 * needs no permission and leaves the audio mode alone, so phone calls can still be told apart by it.
 *
 * The system only keeps the microphone on while the app plays or records something, see [PcmPlayer].
 */
@RequiresApi(Build.VERSION_CODES.TIRAMISU)
internal class BluetoothHeadset(private val manager: AudioManager, private val scope: CoroutineScope) : HeadsetSwitch {
    val route = HeadsetRoute(scope, this)

    /** The system may take a while to answer. One after the other, and what ends a call always runs. */
    private val one = Dispatchers.IO.limitedParallelism(1)

    private val devices = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>?) = lookAgain()
        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>?) = lookAgain()
    }
    private val changes = AudioManager.OnCommunicationDeviceChangedListener { scope.launch { checkUse() } }

    /** Type of the headset that should be in use. */
    private var wanted: Int? = null

    init {
        lookAgain()
        manager.registerAudioDeviceCallback(devices, Handler(Looper.getMainLooper()))
        manager.addOnCommunicationDeviceChangedListener({ it.run() }, changes)
    }

    private fun lookAgain() = route.connected(
        chooseHeadset(all(AudioManager.GET_DEVICES_OUTPUTS), all(AudioManager.GET_DEVICES_INPUTS)),
    )

    private fun all(flag: Int) = manager.getDevices(flag).map { SoundDevice(it.id, kind(it)) }

    private suspend fun checkUse() {
        val type = wanted ?: return
        if (!isInUse(type) && type == wanted) route.lost()
    }

    private suspend fun isInUse(type: Int) = withContext(one) { manager.communicationDevice?.type == type }

    override suspend fun turnOn(headset: SoundDevice): Boolean {
        val type = withContext(one) {
            val output = manager.availableCommunicationDevices.firstOrNull { it.id == headset.id }
            try {
                output?.type?.takeIf { manager.setCommunicationDevice(output) }
            } catch (_: IllegalArgumentException) {
                // It was disconnected just now.
                null
            }
        } ?: return false
        while (!isInUse(type)) delay(CHECK_MS)
        wanted = type
        return true
    }

    override fun turnOff() {
        wanted = null
        // The call may be over by now.
        CoroutineScope(SupervisorJob() + one).launch { manager.clearCommunicationDevice() }
    }

    override fun close() {
        manager.unregisterAudioDeviceCallback(devices)
        manager.removeOnCommunicationDeviceChangedListener(changes)
    }

    companion object {
        private const val CHECK_MS = 50L

        private fun kind(device: AudioDeviceInfo) = when (device.type) {
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO -> SoundDevice.Kind.BluetoothClassic
            AudioDeviceInfo.TYPE_BLE_HEADSET -> SoundDevice.Kind.BluetoothLe
            AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET ->
                SoundDevice.Kind.Wired
            else -> SoundDevice.Kind.Other
        }

        /** The microphone that belongs to [headset]. */
        fun microphone(manager: AudioManager, headset: SoundDevice): AudioDeviceInfo? =
            manager.getDevices(AudioManager.GET_DEVICES_INPUTS).firstOrNull { kind(it) == headset.kind }
    }
}
