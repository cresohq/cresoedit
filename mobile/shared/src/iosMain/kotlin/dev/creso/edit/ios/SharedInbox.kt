package dev.creso.edit.ios

import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.session.IncomingShares
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import platform.Foundation.NSBundle
import platform.Foundation.NSData
import platform.Foundation.NSDataReadingMappedIfSafe
import platform.Foundation.NSDate
import platform.Foundation.NSFileManager
import platform.Foundation.NSURL
import platform.Foundation.dataWithContentsOfURL
import platform.Foundation.timeIntervalSince1970

/**
 * What the share extension left for the app, in a folder that both can read (`ShareFolder.swift`
 * writes it): `Waiting/<time>-<ID>/` with `share.json` and the images `0`, `1`, …
 * Used on the main thread only.
 */
@OptIn(ExperimentalForeignApi::class)
class SharedInbox(private val root: NSURL, nowMillis: Long = (NSDate().timeIntervalSince1970 * 1000).toLong()) {
    @Serializable
    private class Content(val text: String = "", val images: Int = 0)

    private val files = NSFileManager.defaultManager

    init {
        // The app ended while it read these. Trying again could end it again.
        remove(folder(TAKEN))
        // The extension ended before it was done. A newer one may still be at work.
        for (name in names(WRITING)) {
            val begun = name.substringBefore('-').toLongOrNull() ?: 0
            if (nowMillis - begun > ABANDONED_AFTER_MILLIS) remove(folder(WRITING, name))
        }
    }

    /** Moves everything that waits to [incoming], the oldest first, and deletes it here. */
    fun moveTo(incoming: IncomingShares) {
        for (name in names(WAITING).sorted()) {
            val taken = folder(TAKEN, name)
            files.createDirectoryAtURL(folder(TAKEN), withIntermediateDirectories = true, attributes = null, error = null)
            // Moved first, so that nothing is taken twice.
            if (!files.moveItemAtURL(folder(WAITING, name), taken, null)) continue
            val content = content(taken)
            // One more than a message can have is enough to say that there were too many.
            val pictures = List(content.images.coerceIn(0, ImageLimits.MAX_IMAGES + 1)) { index ->
                suspend { picture(child(taken, "$index")) }
            }
            incoming.receive(content.text, pictures) { remove(taken) }
        }
    }

    private fun content(share: NSURL): Content = try {
        NSData.dataWithContentsOfURL(child(share, "share.json"))?.let { Json.decodeFromString<Content>(it.toByteArray().decodeToString()) }
    } catch (_: IllegalArgumentException) {
        // Damaged JSON; not every case is a SerializationException.
        null
    } ?: Content()

    private suspend fun picture(file: NSURL): AttachedImage? = withContext(Dispatchers.IO) {
        NSData.dataWithContentsOfURL(file, NSDataReadingMappedIfSafe, null)?.let(Pictures::forUpload)
    }

    private fun names(state: String): List<String> =
        folder(state).path?.let { files.contentsOfDirectoryAtPath(it, null) }.orEmpty().filterIsInstance<String>()

    private fun remove(folder: NSURL) {
        files.removeItemAtURL(folder, null)
    }

    private fun folder(state: String, name: String? = null): NSURL =
        child(root, state).let { if (name == null) it else child(it, name) }

    private fun child(folder: NSURL, name: String): NSURL = folder.URLByAppendingPathComponent(name) ?: folder

    companion object {
        private const val WRITING = "Writing"
        private const val WAITING = "Waiting"
        private const val TAKEN = "Taken"
        private const val ABANDONED_AFTER_MILLIS = 60 * 60 * 1000L

        /** `null` when the signature of the app names no app group. Then the extension cannot leave anything either. */
        fun open(): SharedInbox? {
            val group = NSBundle.mainBundle.objectForInfoDictionaryKey("CresoAppGroup") as? String ?: return null
            val shared = NSFileManager.defaultManager.containerURLForSecurityApplicationGroupIdentifier(group) ?: return null
            // The extension keeps this folder out of backups.
            return shared.URLByAppendingPathComponent("NotInBackups")?.let(::SharedInbox)
        }
    }
}
