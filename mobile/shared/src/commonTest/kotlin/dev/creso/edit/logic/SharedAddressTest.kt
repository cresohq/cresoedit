package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals

class SharedAddressTest {
    @Test
    fun onlyFilesOfOtherAppsAreRead() {
        val own = setOf("dev.creso.edit.photos", "dev.creso.edit.androidx-startup")
        val cases = listOf(
            Triple("content", "media", true),
            Triple("content", "10@media", true),
            Triple("content", "dev.creso.edit.photos", false),
            // Android opens these like the one above.
            Triple("content", "0@dev.creso.edit.photos", false),
            Triple("content", "1@2@dev.creso.edit.photos", false),
            Triple("content", "", false),
            Triple("content", null, false),
            Triple("file", "", false),
            Triple("file", "media", false),
            Triple("android.resource", "dev.creso.edit", false),
            Triple(null, null, false),
        )
        for ((scheme, authority, expected) in cases) {
            assertEquals(expected, SharedAddress.isForeign(scheme, authority, own), "$scheme://$authority")
        }
    }
}
