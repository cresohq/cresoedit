package dev.creso.edit.logic

import dev.creso.edit.api.InlineImage
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ImagesTest {
    private fun image(bytes: Int) = AttachedImage("image/jpeg", ByteArray(bytes))

    @Test
    fun onlyLargeHugeOrUnusualPicturesAreSavedAgain() {
        assertFalse(ImageLimits.needsReencode("image/jpeg", 500_000, 1200, 900))
        assertFalse(ImageLimits.needsReencode("image/png", 500_000, 1200, 900))
        assertTrue(ImageLimits.needsReencode("image/heic", 500_000, 1200, 900))
        assertTrue(ImageLimits.needsReencode("image/jpeg", 5_000_000, 1200, 900))
        assertTrue(ImageLimits.needsReencode("image/jpeg", 500_000, 4032, 900))
    }

    @Test
    fun countAndSizesAreLimitedLikeOnTheComputer() {
        assertNull(ImageLimits.problem(emptyList(), listOf(image(1000))))
        val six = List(ImageLimits.MAX_IMAGES) { image(10) }
        assertContains(ImageLimits.problem(six, listOf(image(10))).orEmpty(), "at most 6")
        assertContains(ImageLimits.problem(emptyList(), listOf(image(ImageLimits.MAX_BYTES + 1))).orEmpty(), "12 MiB")
        val big = image(10 * 1024 * 1024)
        assertNull(ImageLimits.problem(listOf(big), listOf(big)))
        assertContains(ImageLimits.problem(listOf(big, big), listOf(big)).orEmpty(), "too large together")
    }

    @Test
    fun imagesAreSentNowButNeverPlanned() {
        assertNull(sendBlockedReason(planning = false, planValid = false, images = 1, supported = true))
        assertNull(sendBlockedReason(planning = false, planValid = false, images = 0, supported = false))
        assertEquals(ImageLimits.UNSUPPORTED, sendBlockedReason(planning = false, planValid = false, images = 2, supported = false))
        assertContains(sendBlockedReason(planning = true, planValid = true, images = 1, supported = true).orEmpty(), "planned for later")
        assertContains(sendBlockedReason(planning = true, planValid = false, images = 0, supported = true).orEmpty(), "Pick a time")
    }

    @Test
    fun pasteMeansTheImageOnlyWithoutText() {
        val pastes = { text: Boolean, image: Boolean -> ClipboardContent(text, image).pastesImage }
        assertTrue(pastes(false, true), "only an image")
        assertFalse(pastes(true, true), "text goes first")
        assertFalse(pastes(true, false), "only text")
        assertFalse(pastes(false, false), "nothing")
    }

    @Test
    fun onlyImageChipsAreShown() {
        assertTrue(InlineImage("image/png", "iVBO").isShowable())
        assertFalse(InlineImage("text/plain", "aGk=").isShowable())
        assertFalse(InlineImage("image/png", "").isShowable())
        assertFalse(null.isShowable())
    }

    @Test
    fun imagesOfAFailedSendComeBackFirst() {
        val sent = listOf(image(1), image(2))
        val added = image(3)
        assertEquals(sent + added, ImageLimits.restored(sent, listOf(added)))
        assertEquals(sent + added, ImageLimits.restored(sent, listOf(sent[0], added)))
        val many = ImageLimits.restored(sent, List(6) { image(4) })
        assertEquals(ImageLimits.MAX_IMAGES, many.size)
        assertEquals(sent, many.take(2))
    }
}
