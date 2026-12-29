package dev.creso.edit.ios

import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.session.IncomingShares
import dev.creso.edit.session.Toasts
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.runBlocking
import platform.CoreGraphics.CGRectMake
import platform.CoreGraphics.CGSizeMake
import platform.Foundation.NSFileManager
import platform.Foundation.NSTemporaryDirectory
import platform.Foundation.NSURL
import platform.Foundation.NSUUID
import platform.UIKit.UIColor
import platform.UIKit.UIGraphicsImageRenderer
import platform.UIKit.UIImagePNGRepresentation
import platform.UIKit.UIRectFill
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/** Content as `ShareFolder.swift` writes it; `ShareTests.swift` checks that side. */
@OptIn(ExperimentalForeignApi::class)
class SharedInboxTest {
    private val files = NSFileManager.defaultManager
    private val root = NSTemporaryDirectory() + NSUUID().UUIDString
    private val toasts = Toasts()
    private val png = assertNotNull(
        UIImagePNGRepresentation(
            UIGraphicsImageRenderer(CGSizeMake(8.0, 8.0)).imageWithActions {
                UIColor.redColor.setFill()
                UIRectFill(CGRectMake(0.0, 0.0, 8.0, 8.0))
            },
        ),
    )

    @AfterTest
    fun cleanUp() {
        files.removeItemAtPath(root, null)
    }

    private fun share(name: String, json: String, images: Int = 0, state: String = "Waiting") {
        val folder = "$root/$state/$name"
        files.createDirectoryAtPath(folder, withIntermediateDirectories = true, attributes = null, error = null)
        files.createFileAtPath("$folder/share.json", json.encodeToByteArray().toNSData(), null)
        repeat(images) { files.createFileAtPath("$folder/$it", png, null) }
    }

    private fun inbox(nowMillis: Long = 0) = SharedInbox(NSURL.fileURLWithPath(root), nowMillis)

    private fun names(state: String): List<String> =
        files.contentsOfDirectoryAtPath("$root/$state", null).orEmpty().map { "$it" }.sorted()

    /** Runs [block] and waits until everything is read. */
    private fun receiving(block: (IncomingShares) -> Unit): IncomingShares = runBlocking {
        val incoming = IncomingShares(CoroutineScope(coroutineContext), toasts)
        block(incoming)
        coroutineContext.job.children.toList().joinAll()
        incoming
    }

    @Test
    fun everythingIsTakenOnceInItsOrder() {
        share("2000-b", """{"text":"Second","images":0}""")
        share("1000-a", """{"text":"First","images":2}""", images = 2)
        val inbox = inbox()
        val incoming = receiving {
            inbox.moveTo(it)
            inbox.moveTo(it)
        }
        val shared = assertNotNull(incoming.current)
        assertEquals("First\n\nSecond" to 2, shared.text to shared.images.size)
        assertNull(shared.problem)
        for (state in listOf("Waiting", "Taken")) assertEquals(emptyList(), names(state), state)
        assertNull(receiving { inbox().moveTo(it) }.current)
    }

    @Test
    fun whatIsMissingOrTooMuchIsSaid() {
        share("1000-a", """{"text":"","images":${Int.MAX_VALUE}}""", images = 7)
        val many = assertNotNull(receiving { inbox().moveTo(it) }.current)
        assertEquals(ImageLimits.MAX_IMAGES to IncomingShares.TOO_MANY, many.images.size to many.problem)
        share("1000-b", """{"text":"Look","images":2}""", images = 1)
        val missing = assertNotNull(receiving { inbox().moveTo(it) }.current)
        assertEquals(1 to ImageLimits.UNREADABLE, missing.images.size to missing.problem)
    }

    @Test
    fun damagedContentIsDeletedAndSaid() {
        share("1000-a", """{"text":""")
        assertNull(receiving { inbox().moveTo(it) }.current)
        assertEquals(listOf(IncomingShares.NOTHING), toasts.items.map { it.text })
        assertEquals(emptyList(), names("Waiting") + names("Taken"))
    }

    @Test
    fun leftoversAreDeletedAndNewContentStays() {
        val now = 10_000_000L
        val hour = 3_600_000L
        share("${now - hour - 1}-old", "{}", state = "Writing")
        share("${now - hour}-new", "{}", state = "Writing")
        share("strange", "{}", state = "Writing")
        share("1000-a", "{}", state = "Taken")
        share("1000-b", """{"text":"Look"}""")
        val inbox = inbox(now)
        assertEquals(listOf("${now - hour}-new"), names("Writing"))
        assertEquals(emptyList(), names("Taken"))
        assertEquals("Look", receiving { inbox.moveTo(it) }.current?.text)
    }

    @Test
    fun cancellingDeletesTheImagesToo() {
        share("1000-a", """{"text":"Look","images":3}""", images = 3)
        receiving {
            inbox().moveTo(it)
            it.cancel()
        }
        assertEquals(emptyList(), names("Waiting") + names("Taken"))
    }
}
