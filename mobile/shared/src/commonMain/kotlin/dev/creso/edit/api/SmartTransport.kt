package dev.creso.edit.api

import dev.creso.edit.platform.NotPaired
import dev.creso.edit.platform.SmartAccess
import dev.creso.edit.platform.SmartConnect

/** Talks to the CresoEdit at [address] through Smart Connect. It is the same API as everywhere. */
class SmartTransport(
    private val smart: SmartConnect,
    private val address: String,
    private val access: String,
) : Transport {
    private val token = SmartAccess.read(access)?.token

    override suspend fun request(request: ApiRequest): ApiResponse = try {
        way().request(request)
    } catch (error: NoAnswerException) {
        // The computer does not even open a connection for a phone it removed.
        if (!error.saysNotPaired()) throw error
        ApiResponse(UNAUTHORIZED, "")
    }

    override suspend fun openLive(): LiveConnection = way().openLive()

    override suspend fun openCall(): CallConnection = way().openCall()

    override suspend fun openReadAloud(path: String): ReadAloudConnection = way().openReadAloud(path)

    private fun way() = KtorTransport(smart.client(address, access), HOST, token)

    private companion object {
        /** HTTP wants a name. Nothing looks it up. */
        const val HOST = "http://smart-connect.invalid"
        const val UNAUTHORIZED = 401
    }
}

private fun Throwable.saysNotPaired(): Boolean =
    generateSequence(this) { it.cause }.take(MOST_CAUSES).any { it is NotPaired }

private const val MOST_CAUSES = 10
