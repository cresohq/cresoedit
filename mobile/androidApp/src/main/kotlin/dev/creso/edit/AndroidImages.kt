package dev.creso.edit

import android.Manifest
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.net.Uri
import android.os.Build
import android.util.Log
import android.view.inputmethod.InputContentInfo
import androidx.annotation.RequiresApi
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.FileProvider
import androidx.core.graphics.applyCanvas
import androidx.core.graphics.createBitmap
import androidx.core.graphics.scale
import androidx.exifinterface.media.ExifInterface
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ClipboardContent
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.platform.Images
import dev.creso.edit.platform.PickedImages
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer

/**
 * Pictures from the system's picker, the camera app, the clipboard, and the keyboard. None of them needs a
 * permission for the library.
 */
class AndroidImages(private val context: Context, private val requests: ActivityRequests) : Images {
    override suspend fun pick(limit: Int): PickedImages = prepare(requests.pickImages(limit))

    override suspend fun takePhoto(): PickedImages {
        // Declared in the manifest for the scanner, so the camera app also needs it granted.
        if (!requests.permission(Manifest.permission.CAMERA)) {
            return PickedImages(emptyList(), "Allow the camera for CresoEdit in the system settings to take photos.")
        }
        val file = withContext(Dispatchers.IO) {
            val folder = File(context.cacheDir, "photos").apply { mkdirs() }
            File.createTempFile("photo", ".jpg", folder)
        }
        try {
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.photos", file)
            return if (requests.takePhoto(uri)) prepare(listOf(uri)) else PickedImages(emptyList())
        } finally {
            withContext(Dispatchers.IO) { file.delete() }
        }
    }

    override fun clipboard(): ClipboardContent {
        // Android 12 and newer tell the user when an app reads the content; the description is free.
        val held = clipboardManager.primaryClipDescription
        val types = List(held?.mimeTypeCount ?: 0) { held?.getMimeType(it).orEmpty() }
        // Next to an image, a list of addresses is only where the image is, and nothing to paste as text.
        val hasText = types.any { it.startsWith("text/") && it != ClipDescription.MIMETYPE_TEXT_URILIST }
        return ClipboardContent(hasText, types.any { it.startsWith("image/") })
    }

    override suspend fun paste(): PickedImages {
        val clip = clipboardManager.primaryClip
        val uris = (0 until (clip?.itemCount ?: 0)).mapNotNull { clip?.getItemAt(it)?.uri }
        val images = withContext(Dispatchers.IO) { uris.filter(::isImage) }
        // One more than fits is enough to tell that there are too many.
        return if (images.isEmpty()) PickedImages(emptyList(), ImageLimits.UNREADABLE) else prepare(images.take(ImageLimits.MAX_IMAGES + 1))
    }

    @Composable
    override fun PasteTarget(onImages: (read: suspend () -> PickedImages) -> Unit, field: @Composable (Modifier) -> Unit) =
        ImagePasteTarget(this, onImages, field)

    /** Reads what the keyboard sent. Its permission ends with [content], so nothing may use it afterwards. */
    suspend fun read(content: InputContentInfo): PickedImages = try {
        prepare(listOf(content.contentUri))
    } finally {
        content.releasePermission()
    }

    private val clipboardManager get() = context.getSystemService(ClipboardManager::class.java)

    /** Whether an item of the clipboard is a picture. Its type can be unknown until it is read. */
    private fun isImage(uri: Uri): Boolean {
        if (uri.scheme != ContentResolver.SCHEME_CONTENT) return false
        return context.contentResolver.getType(uri)?.startsWith("image/") != false
    }

    private suspend fun prepare(uris: List<Uri>): PickedImages = withContext(Dispatchers.IO) {
        val images = uris.map { readForUpload(it) }
        PickedImages(images.filterNotNull(), ImageLimits.UNREADABLE.takeIf { null in images })
    }

    /**
     * Reads a picture from an address another app gave, or returns `null` when it is none. The other
     * app answers with whatever it wants: too much, something broken, or any exception.
     */
    suspend fun readShared(uri: Uri): AttachedImage? = withContext(Dispatchers.IO) {
        try {
            val bytes = context.contentResolver.openInputStream(uri)?.use { readAtMost(it, MAX_SHARED_BYTES) }
            // A picture that fits is not decoded for the upload, so its content is checked here.
            bytes?.takeIf { decodeBitmap(it, CHECK_EDGE) != null }?.let(::forUpload)
        } catch (error: IOException) {
            unreadable(error)
        } catch (error: RuntimeException) {
            unreadable(error)
        } catch (error: OutOfMemoryError) {
            // One large picture did not fit; the app itself has what it needs.
            unreadable(error)
        }
    }

    private fun unreadable(error: Throwable): AttachedImage? {
        Log.w("AndroidImages", "A shared image cannot be read: $error")
        return null
    }

    private fun readAtMost(input: InputStream, limit: Int): ByteArray? {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(64 * 1024)
        while (true) {
            val count = input.read(buffer)
            if (count < 0) return out.toByteArray()
            if (out.size() + count > limit) return null
            out.write(buffer, 0, count)
        }
    }

    private fun readForUpload(uri: Uri): AttachedImage? {
        val bytes = try {
            context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        } catch (_: IOException) {
            null
        } catch (_: RuntimeException) {
            // The app that offers the picture passes on its own errors, such as a permission that ended.
            null
        }
        return bytes?.let(::forUpload)
    }

    private fun forUpload(bytes: ByteArray): AttachedImage? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        val mimeType = size.outMimeType ?: return null
        // Writing the picture anew leaves out where it was taken. The system's picker removes that, other apps may not.
        if (!tellsPlace(bytes) && !ImageLimits.needsReencode(mimeType, bytes.size, size.outWidth, size.outHeight)) {
            return AttachedImage(mimeType, bytes)
        }
        val decoded = decodeBitmap(bytes, ImageLimits.MAX_EDGE) ?: return null
        val out = ByteArrayOutputStream()
        // PNG keeps the transparency of screenshots and drawings.
        val png = mimeType == "image/png" && decoded.hasAlpha()
        val bitmap = if (png || !decoded.hasAlpha()) decoded else onWhite(decoded)
        bitmap.compress(if (png) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, ImageLimits.JPEG_QUALITY, out)
        return AttachedImage(if (png) "image/png" else "image/jpeg", out.toByteArray())
    }

    private fun tellsPlace(bytes: ByteArray): Boolean = try {
        ExifInterface(bytes.inputStream()).hasAttribute(ExifInterface.TAG_GPS_LATITUDE)
    } catch (_: IOException) {
        // Without readable details about the picture there is no place in them either.
        false
    }

    /** JPEG has no transparency and would show it black. */
    private fun onWhite(picture: Bitmap): Bitmap =
        createBitmap(picture.width, picture.height).applyCanvas {
            drawColor(Color.WHITE)
            drawBitmap(picture, 0f, 0f, null)
        }

    override suspend fun decode(bytes: ByteArray, maxEdge: Int): ImageBitmap? =
        withContext(Dispatchers.Default) { decodeBitmap(bytes, maxEdge)?.asImageBitmap() }

    /** Decodes upright and scaled down, without ever holding the full picture in memory. */
    private fun decodeBitmap(bytes: ByteArray, maxEdge: Int): Bitmap? = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) decodeModern(bytes, maxEdge) else decodeOld(bytes, maxEdge)
    } catch (_: IOException) {
        null
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun decodeModern(bytes: ByteArray, maxEdge: Int): Bitmap =
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
            val edge = maxOf(info.size.width, info.size.height)
            if (edge > maxEdge) {
                decoder.setTargetSize(scaled(info.size.width, edge, maxEdge), scaled(info.size.height, edge, maxEdge))
            }
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }

    /** Android 8 has no `ImageDecoder`: sample, scale, and turn by hand. */
    private fun decodeOld(bytes: ByteArray, maxEdge: Int): Bitmap? {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
        val fullEdge = maxOf(options.outWidth, options.outHeight)
        options.inJustDecodeBounds = false
        options.inSampleSize = generateSequence(1) { it * 2 }.takeWhile { fullEdge / it >= maxEdge }.lastOrNull() ?: 1
        val sampled = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
        val edge = maxOf(sampled.width, sampled.height)
        val small = if (edge <= maxEdge) sampled else sampled.scale(scaled(sampled.width, edge, maxEdge), scaled(sampled.height, edge, maxEdge))
        val turn = when (ExifInterface(bytes.inputStream()).getAttributeInt(ExifInterface.TAG_ORIENTATION, 0)) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90f
            ExifInterface.ORIENTATION_ROTATE_180 -> 180f
            ExifInterface.ORIENTATION_ROTATE_270 -> 270f
            else -> return small
        }
        return Bitmap.createBitmap(small, 0, 0, small.width, small.height, Matrix().apply { postRotate(turn) }, true)
    }

    private fun scaled(length: Int, edge: Int, maxEdge: Int): Int = (length.toLong() * maxEdge / edge).toInt().coerceAtLeast(1)

    private companion object {
        /** Larger than the photos of any phone camera. */
        const val MAX_SHARED_BYTES = 64 * 1024 * 1024
        const val CHECK_EDGE = 64
    }
}
