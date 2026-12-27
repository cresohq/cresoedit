package dev.creso.edit.ios

import androidx.compose.ui.graphics.toPixelMap
import dev.creso.edit.logic.ImageLimits
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.reinterpret
import platform.CoreFoundation.CFRelease
import platform.CoreGraphics.CGRectMake
import platform.CoreGraphics.CGSizeMake
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSData
import platform.Foundation.NSMutableData
import platform.ImageIO.CGImageDestinationAddImageFromSource
import platform.ImageIO.CGImageDestinationCreateWithData
import platform.ImageIO.CGImageDestinationFinalize
import platform.ImageIO.CGImageSourceCopyPropertiesAtIndex
import platform.ImageIO.CGImageSourceCreateWithData
import platform.UIKit.UIColor
import platform.UIKit.UIGraphicsImageRenderer
import platform.UIKit.UIGraphicsImageRendererFormat
import platform.UIKit.UIImage
import platform.UIKit.UIImageHEICRepresentation
import platform.UIKit.UIImageJPEGRepresentation
import platform.UIKit.UIImageOrientation
import platform.UIKit.UIImagePNGRepresentation
import platform.UIKit.UIRectFill
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalForeignApi::class)
class PicturesTest {
    /** Red on the left half; the right half is blue, or transparent. */
    private fun picture(width: Int, height: Int, opaque: Boolean = true): UIImage {
        val format = UIGraphicsImageRendererFormat().apply {
            scale = 1.0
            this.opaque = opaque
        }
        return UIGraphicsImageRenderer(CGSizeMake(width.toDouble(), height.toDouble()), format).imageWithActions {
            UIColor.redColor.setFill()
            UIRectFill(CGRectMake(0.0, 0.0, width / 2.0, height.toDouble()))
            if (opaque) {
                UIColor.blueColor.setFill()
                UIRectFill(CGRectMake(width / 2.0, 0.0, width / 2.0, height.toDouble()))
            }
        }
    }

    private fun png(image: UIImage): NSData = assertNotNull(UIImagePNGRepresentation(image))

    @Test
    fun smallPicturesAreSentUnchanged() {
        for ((type, data) in listOf(
            "image/png" to png(picture(60, 40)),
            "image/jpeg" to assertNotNull(UIImageJPEGRepresentation(picture(60, 40), 0.9)),
        )) {
            val sent = assertNotNull(Pictures.forUpload(data))
            assertEquals(type, sent.mimeType)
            assertContentEquals(data.toByteArray(), sent.bytes)
        }
    }

    /** [data] as a camera writes it, with the place where it was taken. */
    private fun withPlace(data: NSData): NSData {
        val written = NSMutableData()
        val target = CFBridgingRetain(written)
        val bytes = CFBridgingRetain(data)
        val type = CFBridgingRetain("public.jpeg")
        val place = mapOf<Any?, Any?>("{GPS}" to mapOf<Any?, Any?>("Latitude" to 52.5, "LatitudeRef" to "N"))
        val properties = CFBridgingRetain(place)
        try {
            val source = CGImageSourceCreateWithData(bytes?.reinterpret(), null)
            val destination = CGImageDestinationCreateWithData(target?.reinterpret(), type?.reinterpret(), 1u, null)
            CGImageDestinationAddImageFromSource(destination, source, 0u, properties?.reinterpret())
            assertTrue(CGImageDestinationFinalize(destination))
            CFRelease(destination)
            CFRelease(source)
        } finally {
            listOf(target, bytes, type, properties).forEach(::CFRelease)
        }
        return written
    }

    private fun tellsPlace(data: NSData): Boolean {
        val bytes = CFBridgingRetain(data)
        val source = CGImageSourceCreateWithData(bytes?.reinterpret(), null)
        val properties = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0u, null)) as Map<*, *>
        CFRelease(source)
        CFRelease(bytes)
        return "{GPS}" in properties
    }

    @Test
    fun thePlaceOfAPhotoIsNeverSent() {
        val photo = withPlace(assertNotNull(UIImageJPEGRepresentation(picture(60, 40), 0.9)))
        assertTrue(tellsPlace(photo), "the test photo needs a place")
        val sent = assertNotNull(Pictures.forUpload(photo))
        assertEquals("image/jpeg", sent.mimeType)
        assertFalse(tellsPlace(sent.bytes.toNSData()))
    }

    @Test
    fun otherFormatsBecomeJpeg() {
        val sent = assertNotNull(Pictures.forUpload(assertNotNull(UIImageHEICRepresentation(picture(60, 40)))))
        assertEquals("image/jpeg", sent.mimeType)
        val shown = assertNotNull(Pictures.bitmap(sent.bytes.toNSData(), 100))
        assertEquals(60 to 40, shown.width to shown.height)
    }

    @Test
    fun largePicturesAreScaledDownAndKeepTransparency() {
        val sent = assertNotNull(Pictures.forUpload(png(picture(3000, 1500, opaque = false))))
        assertEquals("image/png", sent.mimeType)
        val pixels = assertNotNull(Pictures.bitmap(sent.bytes.toNSData(), ImageLimits.MAX_EDGE)).toPixelMap()
        assertEquals(ImageLimits.MAX_EDGE to ImageLimits.MAX_EDGE / 2, pixels.width to pixels.height)
        assertEquals(1f, pixels[10, 10].alpha)
        assertEquals(0f, pixels[pixels.width - 10, 10].alpha)
    }

    @Test
    fun picturesAreShownUprightInTheirColors() {
        // A camera stores the picture lying down, with a note how to turn it.
        val lying = picture(80, 40)
        val turned = UIImage(cGImage = lying.CGImage, scale = 1.0, orientation = UIImageOrientation.UIImageOrientationRight)
        val pixels = assertNotNull(Pictures.bitmap(assertNotNull(UIImageJPEGRepresentation(turned, 1.0)), 100)).toPixelMap()
        assertEquals(40 to 80, pixels.width to pixels.height)
        val top = pixels[20, 10]
        val bottom = pixels[20, 70]
        assertTrue(top.red > 0.9f && top.blue < 0.1f, "$top")
        assertTrue(bottom.blue > 0.9f && bottom.red < 0.1f, "$bottom")
    }

    @Test
    fun whatIsNoPictureIsRefused() {
        val text = "not a picture".encodeToByteArray().toNSData()
        assertNull(Pictures.forUpload(text))
        assertNull(Pictures.bitmap(text, 100))
        assertNull(Pictures.forUpload(NSData()))
    }
}
