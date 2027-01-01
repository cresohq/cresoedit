package dev.creso.edit.logic

import androidx.compose.ui.unit.dp
import dev.creso.edit.platform.DeviceKind
import kotlin.test.Test
import kotlin.test.assertEquals

class SidebarWidthTest {
    @Test
    fun theIPadListGrowsOnlyWithRoomToSpare() {
        // The narrowest window with two panes, around both limits, and iPads: 13-inch upright, mini and 13-inch turned.
        val widths = mapOf(840 to 380, 960 to 380, 990 to 410, 1020 to 440, 1024 to 440, 1133 to 440, 1376 to 440)
        for ((window, list) in widths) {
            assertEquals(list.dp, sidebarWidth(DeviceKind.IPad, window.dp), "iPad window of $window dp")
        }
    }

    @Test
    fun otherDevicesKeepTheirWidth() {
        for (device in listOf(DeviceKind.Android, DeviceKind.IPhone)) for (window in listOf(840, 1024, 1376)) {
            assertEquals(380.dp, sidebarWidth(device, window.dp), "$device window of $window dp")
        }
    }
}
