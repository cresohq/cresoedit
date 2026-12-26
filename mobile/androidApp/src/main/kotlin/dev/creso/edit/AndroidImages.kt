package dev.creso.edit

import android.Manifest
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.net.Uri
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.FileProvider
import androidx.core.graphics.applyCanvas
import androidx.core.graphics.createBitmap
import androidx.core.graphics.scale
import androidx.exifinterface.media.ExifInterface
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.platform.Images
import dev.creso.edit.platform.PickedImages
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer

/** Photos from the system's picker and camera app; neither needs a permission for the library. */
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

    private suspend fun prepare(uris: List<Uri>): PickedImages = withContext(Dispatchers.IO) {
        val images = uris.map { readForUpload(it) }
        PickedImages(images.filterNotNull(), "An image could not be read.".takeIf { null in images })
    }

    private fun readForUpload(uri: Uri): AttachedImage? {
        val bytes = try {
            context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        } catch (_: IOException) {
            null
        } ?: return null
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        val mimeType = size.outMimeType ?: return null
        if (!ImageLimits.needsReencode(mimeType, bytes.size, size.outWidth, size.outHeight)) return AttachedImage(mimeType, bytes)
        val decoded = decodeBitmap(bytes, ImageLimits.MAX_EDGE) ?: return null
        val out = ByteArrayOutputStream()
        // PNG keeps the transparency of screenshots and drawings.
        val png = mimeType == "image/png" && decoded.hasAlpha()
        val bitmap = if (png || !decoded.hasAlpha()) decoded else onWhite(decoded)
        bitmap.compress(if (png) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, ImageLimits.JPEG_QUALITY, out)
        return AttachedImage(if (png) "image/png" else "image/jpeg", out.toByteArray())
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
}
