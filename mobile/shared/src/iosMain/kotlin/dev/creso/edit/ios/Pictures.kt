package dev.creso.edit.ios

import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asComposeImageBitmap
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.usePinned
import org.jetbrains.skia.Bitmap
import org.jetbrains.skia.ColorAlphaType
import org.jetbrains.skia.ColorSpace
import org.jetbrains.skia.ColorType
import org.jetbrains.skia.ImageInfo
import platform.CoreFoundation.CFDataRef
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFRetain
import platform.CoreFoundation.CFStringRef
import platform.CoreGraphics.CGBitmapContextCreate
import platform.CoreGraphics.CGBitmapContextCreateImage
import platform.CoreGraphics.CGColorSpaceCreateWithName
import platform.CoreGraphics.CGColorSpaceRelease
import platform.CoreGraphics.CGContextDrawImage
import platform.CoreGraphics.CGContextFillRect
import platform.CoreGraphics.CGContextRelease
import platform.CoreGraphics.CGContextSetRGBFillColor
import platform.CoreGraphics.CGImageAlphaInfo
import platform.CoreGraphics.CGImageGetAlphaInfo
import platform.CoreGraphics.CGImageGetHeight
import platform.CoreGraphics.CGImageGetWidth
import platform.CoreGraphics.CGImageRef
import platform.CoreGraphics.CGImageRelease
import platform.CoreGraphics.CGRectMake
import platform.CoreGraphics.kCGBitmapByteOrder32Little
import platform.CoreGraphics.kCGColorSpaceSRGB
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSData
import platform.ImageIO.CGImageSourceCopyPropertiesAtIndex
import platform.ImageIO.CGImageSourceCreateThumbnailAtIndex
import platform.ImageIO.CGImageSourceCreateWithData
import platform.ImageIO.CGImageSourceGetType
import platform.ImageIO.CGImageSourceRef
import platform.ImageIO.kCGImagePropertyGPSDictionary
import platform.ImageIO.kCGImagePropertyPixelHeight
import platform.ImageIO.kCGImagePropertyPixelWidth
import platform.ImageIO.kCGImageSourceCreateThumbnailFromImageAlways
import platform.ImageIO.kCGImageSourceCreateThumbnailWithTransform
import platform.ImageIO.kCGImageSourceThumbnailMaxPixelSize
import platform.UIKit.UIImage
import platform.UIKit.UIImageJPEGRepresentation
import platform.UIKit.UIImagePNGRepresentation

/** Reads and scales pictures with ImageIO, which never holds the full picture in memory. */
@OptIn(ExperimentalForeignApi::class)
internal object Pictures {
    /** [data] as it may be sent (`ImageLimits`): HEIC and large photos become a smaller JPEG. */
    fun forUpload(data: NSData): AttachedImage? = withSource(data) { source ->
        val mimeType = when (text(CGImageSourceGetType(source))) {
            null -> return@withSource null
            "public.png" -> "image/png"
            "public.jpeg" -> "image/jpeg"
            else -> "image/*"
        }
        val size = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0u, null)) as? Map<*, *>
        val width = (size?.get(text(kCGImagePropertyPixelWidth)) as? Number)?.toInt() ?: return@withSource null
        val height = (size[text(kCGImagePropertyPixelHeight)] as? Number)?.toInt() ?: return@withSource null
        // Writing the picture anew leaves out where it was taken.
        val tellsPlace = size[text(kCGImagePropertyGPSDictionary)] != null
        if (!tellsPlace && !ImageLimits.needsReencode(mimeType, data.length.toInt(), width, height)) {
            return@withSource AttachedImage(mimeType, data.toByteArray())
        }
        withScaled(source, ImageLimits.MAX_EDGE) { encode(it, keepsAlpha = mimeType == "image/png") }
    }

    /** Decodes upright with at most [maxEdge] pixels on the longer side. */
    fun bitmap(data: NSData, maxEdge: Int): ImageBitmap? = withSource(data) { source ->
        withScaled(source, maxEdge) { image ->
            val width = CGImageGetWidth(image).toInt()
            val height = CGImageGetHeight(image).toInt()
            val pixels = ByteArray(width * height * BYTES_PER_PIXEL)
            draw(image, pixels, onWhite = false) { }
            val info = ImageInfo(width, height, ColorType.BGRA_8888, ColorAlphaType.PREMUL, ColorSpace.sRGB)
            val bitmap = Bitmap()
            if (!bitmap.installPixels(info, pixels, width * BYTES_PER_PIXEL)) return@withScaled null
            bitmap.setImmutable()
            bitmap.asComposeImageBitmap()
        }
    }

    private fun encode(image: CGImageRef, keepsAlpha: Boolean): AttachedImage? {
        val transparent = CGImageGetAlphaInfo(image) !in OPAQUE
        // PNG keeps the transparency of screenshots and drawings.
        if (transparent && keepsAlpha) {
            return UIImagePNGRepresentation(UIImage(cGImage = image))?.let { AttachedImage("image/png", it.toByteArray()) }
        }
        val jpeg = if (transparent) onWhite(image) else jpeg(image)
        return jpeg?.let { AttachedImage("image/jpeg", it.toByteArray()) }
    }

    private fun jpeg(image: CGImageRef): NSData? =
        UIImageJPEGRepresentation(UIImage(cGImage = image), ImageLimits.JPEG_QUALITY / 100.0)

    /** JPEG has no transparency and would show it black. */
    private fun onWhite(image: CGImageRef): NSData? {
        val pixels = ByteArray((CGImageGetWidth(image) * CGImageGetHeight(image)).toInt() * BYTES_PER_PIXEL)
        return draw(image, pixels, onWhite = true) { it?.let(::jpeg) }
    }

    /** Draws [image] into [pixels] (BGRA) and calls [block] with the result. */
    private fun <T> draw(image: CGImageRef, pixels: ByteArray, onWhite: Boolean, block: (CGImageRef?) -> T): T = pixels.usePinned {
        val width = CGImageGetWidth(image)
        val height = CGImageGetHeight(image)
        val area = CGRectMake(0.0, 0.0, width.toDouble(), height.toDouble())
        val layout = CGImageAlphaInfo.kCGImageAlphaPremultipliedFirst.value or kCGBitmapByteOrder32Little
        val colors = CGColorSpaceCreateWithName(kCGColorSpaceSRGB)
        val context = CGBitmapContextCreate(it.addressOf(0), width, height, 8u, width * BYTES_PER_PIXEL.toULong(), colors, layout)
        if (onWhite) {
            CGContextSetRGBFillColor(context, 1.0, 1.0, 1.0, 1.0)
            CGContextFillRect(context, area)
        }
        CGContextDrawImage(context, area, image)
        val drawn = if (onWhite) CGBitmapContextCreateImage(context) else null
        try {
            block(drawn)
        } finally {
            CGImageRelease(drawn)
            CGContextRelease(context)
            CGColorSpaceRelease(colors)
        }
    }

    private fun <T> withSource(data: NSData, block: (CGImageSourceRef) -> T?): T? {
        @Suppress("UNCHECKED_CAST")
        val bytes = CFBridgingRetain(data) as CFDataRef?
        val source = CGImageSourceCreateWithData(bytes, null)
        try {
            return source?.let(block)
        } finally {
            source?.let(::CFRelease)
            CFRelease(bytes)
        }
    }

    /** Calls [block] with the picture turned upright and scaled down; it is never scaled up. */
    private fun <T> withScaled(source: CGImageSourceRef, maxEdge: Int, block: (CGImageRef) -> T?): T? {
        val options = mapOf<CFStringRef?, Any?>(
            kCGImageSourceCreateThumbnailFromImageAlways to true,
            kCGImageSourceCreateThumbnailWithTransform to true,
            kCGImageSourceThumbnailMaxPixelSize to maxEdge,
        )
        val image = withDictionary(options) { CGImageSourceCreateThumbnailAtIndex(source, 0u, it) } ?: return null
        try {
            return block(image)
        } finally {
            CGImageRelease(image)
        }
    }

    private fun text(constant: CFStringRef?): String? = constant?.let { CFBridgingRelease(CFRetain(it)) as? String }

    private const val BYTES_PER_PIXEL = 4
    private val OPAQUE = setOf(
        CGImageAlphaInfo.kCGImageAlphaNone, CGImageAlphaInfo.kCGImageAlphaNoneSkipFirst, CGImageAlphaInfo.kCGImageAlphaNoneSkipLast,
    )
}
