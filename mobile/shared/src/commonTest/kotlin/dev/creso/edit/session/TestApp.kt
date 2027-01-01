package dev.creso.edit.session

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import dev.creso.edit.call.FakeCallAudio
import dev.creso.edit.demo.DemoTransport
import dev.creso.edit.logic.BERLIN
import dev.creso.edit.logic.ClipboardContent
import dev.creso.edit.logic.TestClock
import dev.creso.edit.logic.Times
import dev.creso.edit.platform.Clipboard
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.Display
import dev.creso.edit.platform.Images
import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.LocalNetworkAccess
import dev.creso.edit.platform.PickedImages
import dev.creso.edit.platform.Platform
import dev.creso.edit.platform.QrScanner
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import dev.creso.edit.platform.Sharing
import dev.creso.edit.platform.SmartConnect
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.time.Instant

internal class MemoryStore : KeyValueStore {
    val values = mutableMapOf<String, String>()
    override fun get(key: String): String? = values[key]
    override fun set(key: String, value: String?) {
        if (value == null) values.remove(key) else values[key] = value
    }
}

internal class MemorySecrets : SecretStore {
    val values = mutableMapOf<String, String>()
    var works = true
    var readable = true

    /** Happens right after something was stored. */
    var onSet: () -> Unit = {}
    override fun get(key: String): Secret =
        if (!readable) Secret.Unreadable else values[key]?.let(Secret::Known) ?: Secret.Gone
    override fun set(key: String, value: String?): Boolean {
        if (!works) return false
        if (value == null) values.remove(key) else values[key] = value
        onSet()
        return true
    }
}

internal class TestNetworkAccess(override var isGranted: Boolean = true) : LocalNetworkAccess {
    override var isCertain = true
    var userAllows = true
    var asked = 0
    override suspend fun request(): Boolean {
        asked += 1
        isGranted = userAllows
        return isGranted
    }

    override fun openSettings() = Unit
}

private object NoImages : Images {
    override suspend fun pick(limit: Int) = PickedImages(emptyList())
    override suspend fun takePhoto() = PickedImages(emptyList())
    override fun clipboard() = ClipboardContent(hasText = false, hasImage = false)
    override suspend fun paste() = PickedImages(emptyList())

    @Composable
    override fun PasteTarget(onImages: (read: suspend () -> PickedImages) -> Unit, field: @Composable (Modifier) -> Unit) = Unit
    override suspend fun decode(bytes: ByteArray, maxEdge: Int): ImageBitmap? = null
}

private object NoScanner : QrScanner {
    @Composable
    override fun View(modifier: Modifier, onCode: (String) -> Unit, onUnavailable: (String?) -> Unit) = Unit
}

internal class TestClipboard : Clipboard {
    override var confirmsCopy = false
    var works = true
    var text: String? = null
    override fun copy(text: String): Boolean {
        if (works) this.text = text
        return works
    }
}

internal class TestSharing : Sharing {
    var works = true
    var text: String? = null
    override fun share(text: String): Boolean {
        if (works) this.text = text
        return works
    }
}

private object NoDisplay : Display {
    @Composable
    override fun StayOn() = Unit
}

/** The app on a phone that is made up, next to computers that are made up. */
@OptIn(ExperimentalCoroutinesApi::class)
internal class TestApp(
    private val test: TestScope,
    private val allowsHttpEverywhere: Boolean = true,
    /** Installing another version is setting this and [restart]. */
    var updatableVersion: String? = null,
    private val device: DeviceKind = DeviceKind.Android,
    private val smart: SmartConnect? = null,
) {
    val settings = MemoryStore()
    val secrets = MemorySecrets()
    val network = TestNetworkAccess()
    val networkChanges = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    val callAudio = FakeCallAudio()
    val replyAudio = FakeReplyAudio()
    val dictationAudio = FakeDictationAudio()
    val clipboard = TestClipboard()
    val sharing = TestSharing()
    val notifications = FakeNotifications()
    val clock = TestClock(Instant.parse("2026-12-20T12:00:00Z"))
    val computers = mutableMapOf<String, FakeComputer>()
    private val times = Times(clock, { BERLIN })
    private val dispatcher = UnconfinedTestDispatcher(test.testScheduler)
    var app = start()
        private set

    val session: ComputerSession get() = assertNotNull(app.session)

    private fun start(): AppController {
        val platform = Platform(
            "Test Phone", device, updatableVersion, settings, secrets, network, networkChanges, NoImages, NoScanner,
            clipboard,
            sharing,
            callAudio,
            replyAudio,
            dictationAudio,
            NoDisplay,
            notifications,
            { true },
            allowsHttpEverywhere,
            smartConnect = smart,
        )
        val controller = AppController(platform, test.backgroundScope, dispatcher, times) { address, token ->
            if (address == Computer.DEMO_ADDRESS) {
                DemoTransport(test.backgroundScope, times)
            } else {
                computers[address]?.transport(token) ?: FakeComputer("nobody").apply { reachable = false }.transport(token)
            }
        }
        return controller
    }

    /** Ends the app and opens it again, with only what it had stored. */
    fun restart() {
        app.visibilityChanged(false)
        app = start()
        show()
    }

    fun show() {
        app.visibilityChanged(true)
        test.runCurrent()
    }

    fun computer(host: String, name: String = host): FakeComputer =
        FakeComputer(name).also { computers["http://$host:4789"] = it }

    /** Pairs the computer at [host] and returns it. */
    suspend fun paired(host: String): FakeComputer {
        val computer = computers["http://$host:4789"] ?: computer(host)
        assertNull(app.pair(host, computer.code, "")?.text)
        test.runCurrent()
        return computer
    }

    /** The access tokens it stored. */
    fun tokens() = secrets.values.filterKeys { it.startsWith("token.") }.values.toList()

    /** What it calls itself. */
    val clientId: String? get() = secrets.values["client"]

    fun toasts() = app.toasts.items.map { it.text }
}

/** The user writes [text] in place of what is there. */
internal fun Composer.type(text: String) = edit(text, Instant.fromEpochSeconds(1))
