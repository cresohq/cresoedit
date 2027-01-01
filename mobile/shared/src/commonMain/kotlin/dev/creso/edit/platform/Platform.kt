package dev.creso.edit.platform

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ClipboardContent
import kotlinx.coroutines.flow.Flow

/**
 * Everything the shared code needs from the phone. Android implements it in `androidApp`, iOS
 * in `iosMain` of this module.
 */
class Platform(
    /** Suggested name of this device in the computer's list, for example `Pixel 9`. */
    val deviceName: String,
    val device: DeviceKind,
    /**
     * Version of this app, for example `1.2.0`, when it was downloaded from GitHub and nobody else
     * updates it. `null` for an app from a store and for debug builds: they never look for updates.
     */
    val updatableVersion: String?,
    val settings: KeyValueStore,
    val secrets: SecretStore,
    val localNetwork: LocalNetworkAccess,
    /**
     * Emits when the phone got onto a network or changed to another one, not for the network it
     * already has. The system is only asked while someone collects it.
     */
    val networkChanges: Flow<Unit>,
    val images: Images,
    val scanner: QrScanner,
    val clipboard: Clipboard,
    val sharing: Sharing,
    val callAudio: CallAudio,
    val replyAudio: ReplyAudio,
    val dictationAudio: DictationAudio,
    val display: Display,
    val notifications: Notifications,
    /** Whether the phone shows times as `21:36` instead of `9:36 PM`. */
    val uses24HourClock: () -> Boolean,
    /** Whether the system also allows plain HTTP outside of the local network. iOS does not. */
    val allowsHttpEverywhere: Boolean = true,
    /** Whether the system has a button or gesture that closes the on-screen keyboard. */
    val canCloseKeyboard: Boolean = true,
    /** Only where Compose does not tell about Enter on a real keyboard by itself. */
    val enterKey: EnterKey? = null,
    /** Only in the debug build for Android. */
    val smartConnect: SmartConnect? = null,
)

/** What the texts call the device: "this [word]", and the [model] where the reason is its system. Buttons use [title]. */
enum class DeviceKind(val word: String, val model: String, val title: String) {
    Android("phone", "phone", "Phone"),
    IPhone("phone", "iPhone", "Phone"),
    IPad("iPad", "iPad", "iPad"),
}

/** Settings that are no secret. Nothing in it may end up in a backup. */
interface KeyValueStore {
    fun get(key: String): String?

    /** Stores [value], or removes the key for `null`. */
    fun set(key: String, value: String?)
}

/** Access tokens, encrypted with a key that never leaves the phone. Called off the main thread. */
interface SecretStore {
    fun get(key: String): Secret

    /** Stores [value], or removes it for `null`; `false` when it could not be stored. */
    fun set(key: String, value: String?): Boolean
}

/** What a [SecretStore] knows about a secret. */
sealed interface Secret {
    data class Known(val value: String) : Secret {
        override fun toString(): String = "Known(hidden)"
    }

    /** There is none, or it can never be decrypted again. */
    data object Gone : Secret

    /** The system could not decrypt it now; it may work later. */
    data object Unreadable : Secret
}

/** The permission to reach devices in the local network, where the system has one. */
interface LocalNetworkAccess {
    val isGranted: Boolean

    /** Whether [isGranted] is what the system says. iOS never tells; a failed connection is the only sign. */
    val isCertain: Boolean get() = true

    /** Asks the user if the system still allows to ask; returns whether it is granted. */
    suspend fun request(): Boolean

    /** Opens the app's page in the system settings, for when the system no longer asks. */
    fun openSettings()
}

interface Clipboard {
    /** Whether the system itself shows that something was copied. */
    val confirmsCopy: Boolean

    /** Returns `false` when the system did not take [text], for example because it is too long. */
    fun copy(text: String): Boolean
}

/** Hands something to another app that the user chooses. */
interface Sharing {
    /** Opens the share sheet of the phone with [text]; `false` when it could not open. */
    fun share(text: String): Boolean
}

interface Display {
    /** Keeps the screen from turning off by itself while this is shown and the app is on the screen. */
    @Composable
    fun StayOn()
}

/** Enter on a real keyboard. The on-screen keyboard and Enter with Shift start a new line without it. */
interface EnterKey {
    /** Calls [onEnter] instead of starting a new line while this is shown and [enabled]. */
    @Composable
    fun Handle(enabled: Boolean, onEnter: () -> Unit)
}

/** Pictures to attach, already scaled down to what may be sent (`ImageLimits`). */
interface Images {
    /** Lets the user pick up to [limit] pictures; empty when nothing was picked. */
    suspend fun pick(limit: Int): PickedImages

    /** Takes a photo; empty when the user cancelled. */
    suspend fun takePhoto(): PickedImages

    /** What is in the clipboard. This does not read it, so the system shows no notice. */
    fun clipboard(): ClipboardContent

    /** Reads the pictures in the clipboard. The system may tell the user or ask first. */
    suspend fun paste(): PickedImages

    /**
     * Shows a text field that also takes pictures: those the on-screen keyboard offers, where it can,
     * and those in the clipboard through **Paste** in its menu. [field] has to use the modifier it
     * gets. [onImages] gets a function that reads the pictures.
     */
    @Composable
    fun PasteTarget(onImages: (read: suspend () -> PickedImages) -> Unit, field: @Composable (Modifier) -> Unit)

    /** Decodes a picture with at most [maxEdge] pixels on its longer side, or returns `null`. */
    suspend fun decode(bytes: ByteArray, maxEdge: Int): ImageBitmap?
}

/** The chosen pictures and, when one could not be used, why. */
class PickedImages(val images: List<AttachedImage>, val problem: String? = null)

/** Shows the camera and reads QR codes. */
interface QrScanner {
    /**
     * Fills [modifier] with the camera picture and calls [onCode] for every code it reads. Asks
     * for the camera permission itself and calls [onUnavailable] without it. `null` tells that the
     * camera is back.
     */
    @Composable
    fun View(modifier: Modifier, onCode: (String) -> Unit, onUnavailable: (String?) -> Unit)
}
