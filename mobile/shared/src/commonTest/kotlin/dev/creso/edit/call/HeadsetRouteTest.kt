package dev.creso.edit.call

import dev.creso.edit.call.SoundDevice.Kind
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class HeadsetRouteTest {
    private class FakeSwitch : HeadsetSwitch {
        /** What the system was asked for: IDs of headsets, and `null` for turning them off. */
        val asked = mutableListOf<Int?>()
        var answer = CompletableDeferred<Boolean>()

        override suspend fun turnOn(headset: SoundDevice): Boolean {
            asked += headset.id
            return answer.await()
        }

        override fun turnOff() {
            asked += null
        }

        override fun close() = Unit
    }

    private val switch = FakeSwitch()
    private val headset = SoundDevice(7, Kind.BluetoothClassic)
    private val inUse = CallRoute(CallInput.Headset(headset))

    private fun TestScope.route() = HeadsetRoute(backgroundScope, switch)

    private fun TestScope.routeInUse() = route().also {
        switch.answer.complete(true)
        it.connected(headset)
        runCurrent()
        assertEquals(inUse, it.route.value)
    }

    @Test
    fun theRightHeadsetIsChosen() {
        fun devices(vararg kinds: Kind) = kinds.mapIndexed { at, kind -> SoundDevice(at, kind) }
        val cases = listOf(
            Triple("only the phone", devices(Kind.Other) to devices(Kind.Other), null),
            Triple("classic", devices(Kind.Other, Kind.BluetoothClassic) to devices(Kind.Other, Kind.BluetoothClassic), 1),
            Triple("LE Audio", devices(Kind.Other, Kind.BluetoothLe) to devices(Kind.BluetoothLe), 1),
            Triple("no microphone", devices(Kind.Other, Kind.BluetoothLe) to devices(Kind.Other), null),
            Triple("only the other has a microphone", devices(Kind.BluetoothLe, Kind.BluetoothClassic) to devices(Kind.BluetoothClassic), 1),
            Triple("also a cable", devices(Kind.BluetoothClassic, Kind.Wired) to devices(Kind.BluetoothClassic), null),
        )
        for ((name, devices, id) in cases) assertEquals(id, chooseHeadset(devices.first, devices.second)?.id, name)
    }

    @Test
    fun listeningWaitsUntilTheHeadsetIsOn() = runTest {
        val route = route()
        route.connected(headset)
        val input = async { route.input() }
        runCurrent()
        assertFalse(input.isCompleted)
        assertEquals(CallRoute(CallInput.Phone, isSwitching = true), route.route.value)
        switch.answer.complete(true)
        assertEquals(CallInput.Headset(headset), input.await())
        // Every look at the devices of the phone reports it again.
        route.connected(headset)
        route.want(true)
        assertEquals(listOf<Int?>(7), switch.asked)
    }

    @Test
    fun aHeadsetThatDoesNotWorkIsLeftToTheRecognition() = runTest {
        for (answer in listOf(null, false)) {
            val route = route()
            switch.answer = CompletableDeferred()
            switch.asked.clear()
            if (answer != null) switch.answer.complete(answer)
            route.connected(headset)
            advanceTimeBy(HeadsetRoute.LONGEST_SWITCH)
            runCurrent()
            assertEquals(CallRoute(CallInput.Recognition), route.route.value, "answer $answer")
            route.want(true)
            assertEquals(listOf(7, null), switch.asked, "answer $answer")
        }
    }

    @Test
    fun aHeadsetThatWasConnectedAgainGetsAnotherChance() = runTest {
        val route = routeInUse()
        route.failed()
        assertEquals(CallRoute(CallInput.Recognition), route.route.value)
        route.connected(null)
        assertEquals(CallRoute(CallInput.Phone), route.route.value)
        route.connected(headset.copy(id = 8))
        runCurrent()
        assertEquals(CallRoute(CallInput.Headset(headset.copy(id = 8))), route.route.value)
        assertEquals(listOf(7, null, 8), switch.asked)
    }

    @Test
    fun aPhoneCallGetsTheHeadset() = runTest {
        val route = routeInUse()
        route.pause()
        assertEquals(listOf(7, null), switch.asked)
        route.connected(null)
        route.connected(headset)
        assertEquals(listOf(7, null), switch.asked)
        route.resume()
        runCurrent()
        assertEquals(inUse, route.route.value)
        assertEquals(listOf(7, null, 7), switch.asked)
    }

    @Test
    fun aHeadsetTheSystemTookAwayIsTurnedOnAgainButNotForever() = runTest {
        val route = routeInUse()
        repeat(HeadsetRoute.MOST_LOSSES - 1) {
            route.lost()
            assertTrue(route.route.value.isSwitching)
            runCurrent()
            assertEquals(inUse, route.route.value)
        }
        route.lost()
        assertEquals(CallRoute(CallInput.Recognition), route.route.value)
        assertEquals(null, switch.asked.last())
    }

    @Test
    fun theHeadsetIsOnlyOnWhileTheAppRecords() = runTest {
        val route = routeInUse()
        route.want(false)
        assertEquals(CallRoute(CallInput.Recognition), route.route.value)
        route.want(true)
        runCurrent()
        assertEquals(inUse, route.route.value)
        route.close()
        assertEquals(listOf(7, null, 7, null), switch.asked)
    }

    @Test
    fun nothingIsChangedWithoutAHeadset() = runTest {
        val route = route()
        route.connected(null)
        route.pause()
        route.resume()
        route.want(false)
        assertEquals(CallRoute(CallInput.Phone), route.route.value)
        route.close()
        assertEquals(emptyList(), switch.asked)
    }

    @Test
    fun aCallThatEndsMeanwhileLeavesNoHeadsetOn() = runTest {
        val route = route()
        route.connected(headset)
        runCurrent()
        route.close()
        switch.answer.complete(true)
        runCurrent()
        assertEquals(listOf(7, null), switch.asked)
        assertFalse(route.route.value.input is CallInput.Headset)
    }
}
