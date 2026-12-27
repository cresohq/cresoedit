package dev.creso.edit.ios

import platform.Foundation.NSFileManager
import platform.Foundation.NSTemporaryDirectory
import platform.Foundation.NSURL
import platform.Foundation.NSUUID
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.cinterop.ExperimentalForeignApi

@OptIn(ExperimentalForeignApi::class)
class FileStoreTest {
    private val file = NSURL.fileURLWithPath(NSTemporaryDirectory() + NSUUID().UUIDString + ".json")

    @AfterTest
    fun cleanUp() {
        NSFileManager.defaultManager.removeItemAtURL(file, null)
    }

    @Test
    fun settingsAreThereAfterARestart() {
        val first = FileStore(file)
        assertTrue(first.isNew)
        first.set("name", "Büro \"1\" 🖥")
        first.set("gone", "x")
        first.set("gone", null)
        val second = FileStore(file)
        assertFalse(second.isNew)
        assertEquals("Büro \"1\" 🖥", second.get("name"))
        assertNull(second.get("gone"))
    }

    @Test
    fun aStartWithoutSettingsIsTheFirstOneOnlyOnce() {
        FileStore(file).write()
        assertFalse(FileStore(file).isNew)
    }

    @Test
    fun aDamagedFileIsNotAFirstStart() {
        "{\"a\":".encodeToByteArray().toNSData().let { NSFileManager.defaultManager.createFileAtPath(file.path!!, it, null) }
        val store = FileStore(file)
        assertFalse(store.isNew)
        assertNull(store.get("a"))
    }
}
