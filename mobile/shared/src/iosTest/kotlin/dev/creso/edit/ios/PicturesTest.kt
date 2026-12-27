package dev.creso.edit.ios

import androidx.compose.ui.graphics.toPixelMap
import dev.creso.edit.logic.ImageLimits
import kotlinx.cinterop.ExperimentalForeignApi
import platform.CoreGraphics.CGRectMake
import platform.CoreGraphics.CGSizeMake
import platform.Foundation.NSData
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
