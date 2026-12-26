package dev.creso.edit.session

import dev.creso.edit.api.KtorTransport
import dev.creso.edit.api.createHttpClient
import dev.creso.edit.demo.DemoTransport
import dev.creso.edit.logic.Times
import dev.creso.edit.platform.Platform
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** Builds the app for a phone. Call it once, on the main thread, and keep the result. */
fun createApp(platform: Platform): AppController {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val http = createHttpClient()
    val times = Times(hour24 = platform.uses24HourClock)
    return AppController(platform, scope, Dispatchers.Default, times) { address, token ->
        if (address == Computer.DEMO_ADDRESS) DemoTransport(scope, times) else KtorTransport(http, address, token)
    }
}
