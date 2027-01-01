package dev.creso.edit.session

import dev.creso.edit.api.KtorTransport
import dev.creso.edit.api.SmartTransport
import dev.creso.edit.api.createHttpClient
import dev.creso.edit.demo.DemoTransport
import dev.creso.edit.logic.Times
import dev.creso.edit.platform.Platform
import dev.creso.edit.platform.SmartConnect
import io.ktor.client.HttpClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** Builds the app for a phone. Call it once, on the main thread, and keep the result. */
fun createApp(platform: Platform): AppController = createApp(platform, createHttpClient())

/** For a platform that sets up its own HTTP engine. */
internal fun createApp(platform: Platform, http: HttpClient): AppController {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val times = Times(hour24 = platform.uses24HourClock)
    return AppController(platform, scope, Dispatchers.Default, times) { address, token ->
        val smart = platform.smartConnect
        when {
            address == Computer.DEMO_ADDRESS -> DemoTransport(scope, times, "This ${platform.device.word}")
            smart != null && token != null && address.startsWith(SmartConnect.SCHEME) -> SmartTransport(smart, address, token)
            else -> KtorTransport(http, address, token)
        }
    }
}
