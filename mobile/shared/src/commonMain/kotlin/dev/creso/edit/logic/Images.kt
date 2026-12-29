package dev.creso.edit.logic

import dev.creso.edit.api.InlineImage

/** An image attached to a message that is not sent yet. */
class AttachedImage(val mimeType: String, val bytes: ByteArray)

/** What the clipboard holds, as far as the system tells without reading it. */
data class ClipboardContent(val hasText: Boolean, val hasImage: Boolean) {
    /** Whether **Paste** in the message field means the image: text goes first, as in every text field. */
    val pastesImage: Boolean get() = hasImage && !hasText
}

/** Limits of attached images, the same as on the computer (`src/protocol/prompt.rs`). */
object ImageLimits {
    const val MAX_IMAGES = 6
    const val MAX_BYTES = 12 * 1024 * 1024
    const val MAX_TOTAL_BYTES = 24 * 1024 * 1024

    /** Longest edge sent to the agent; larger photos are scaled down. */
    const val MAX_EDGE = 2048

    /** PNG and JPEG files up to this size are sent unchanged. */
    const val PASS_THROUGH_BYTES = 3 * 1024 * 1024
    const val JPEG_QUALITY = 85

    const val UNSUPPORTED = "This agent does not accept images."
    const val UNREADABLE = "An image could not be read."

    /** Whether a picked file must be decoded and saved again before the upload. */
    fun needsReencode(mimeType: String, bytes: Int, width: Int, height: Int): Boolean =
        mimeType !in setOf("image/png", "image/jpeg") || bytes > PASS_THROUGH_BYTES ||
            maxOf(width, height) > MAX_EDGE

    /** Why [incoming] cannot be added to [pending], or `null` when they fit. */
    fun problem(pending: List<AttachedImage>, incoming: List<AttachedImage>): String? {
        val all = pending + incoming
        return when {
            all.size > MAX_IMAGES -> "Attach at most $MAX_IMAGES images to one message."
            incoming.any { it.bytes.size > MAX_BYTES } ->
                "This image is still larger than 12 MiB after scaling it down."
            all.sumOf { it.bytes.size.toLong() } > MAX_TOTAL_BYTES ->
                "These images are too large together. Send fewer at once."
            else -> null
        }
    }

    /** Images that failed to send come back first; ones added meanwhile follow, up to the limit. */
    fun restored(failed: List<AttachedImage>, current: List<AttachedImage>): List<AttachedImage> =
        (failed + current.filter { it !in failed }).take(MAX_IMAGES)
}

/** Why a message must not go out yet, or `null`. Images are sent now only, never planned. */
fun sendBlockedReason(planning: Boolean, planValid: Boolean, images: Int, supported: Boolean): String? = when {
    planning && !planValid -> "Pick a time to plan the message."
    planning && images > 0 -> "Images can't be planned for later. Send them now or remove them."
    images > 0 && !supported -> ImageLimits.UNSUPPORTED
    else -> null
}

/** Whether a chip of a message is an image that can be shown. */
fun InlineImage?.isShowable(): Boolean = this != null && data.isNotEmpty() && mimeType.startsWith("image/")
