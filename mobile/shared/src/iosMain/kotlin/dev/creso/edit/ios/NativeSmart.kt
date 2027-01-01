package dev.creso.edit.ios

import dev.creso.edit.api.ByteStream
import dev.creso.edit.platform.NotPaired
import dev.creso.edit.smart.CRESO_SMART_AT_END
import dev.creso.edit.smart.CRESO_SMART_NOT_PAIRED
import dev.creso.edit.smart.creso_smart_close_unused
import dev.creso.edit.smart.creso_smart_connect
import dev.creso.edit.smart.creso_smart_end
import dev.creso.edit.smart.creso_smart_free
import dev.creso.edit.smart.creso_smart_network_changed
import dev.creso.edit.smart.creso_smart_next_event
import dev.creso.edit.smart.creso_smart_open
import dev.creso.edit.smart.creso_smart_pair
import dev.creso.edit.smart.creso_smart_path_to
import dev.creso.edit.smart.creso_smart_read
import dev.creso.edit.smart.creso_smart_relay_of
import dev.creso.edit.smart.creso_smart_release
import dev.creso.edit.smart.creso_smart_sign_out
import dev.creso.edit.smart.creso_smart_stream
import dev.creso.edit.smart.creso_smart_use_only_relay
import dev.creso.edit.smart.creso_smart_write
import kotlinx.cinterop.ByteVar
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.IntVar
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.convert
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toKString
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.io.IOException

/** The computer removed this phone. */
internal class NotPairedException : IOException("The computer does not know this phone"), NotPaired

/**
 * The library in `mobile/smart-connect`; `include/creso_smart.h` says what each call does. Computers are numbers there.
 * What waits for the network blocks its thread; [release] wakes it. All of it throws an [IOException] when something
 * does not work.
 */
@OptIn(ExperimentalForeignApi::class)
internal object NativeSmart {
    fun pair(invitation: String, label: String, clientId: String): String =
        text { creso_smart_pair(invitation, label, clientId, it) } ?: throw IOException("No answer")

    fun relayOf(invitation: String): String? = text { creso_smart_relay_of(invitation, it) }

    fun signOut(access: String): Boolean = checked { creso_smart_sign_out(access, it) }

    fun open(access: String): Long = checked { creso_smart_open(access, it) }

    fun nextEvent(computer: Long): String? = text { creso_smart_next_event(computer, it) }

    fun pathTo(address: String): String? = text { creso_smart_path_to(address, it) }

    fun useOnlyRelay(computer: Long, onlyRelay: Boolean) = checked { creso_smart_use_only_relay(computer, onlyRelay, it) }

    fun networkChanged(computer: Long) = checked { creso_smart_network_changed(computer, it) }

    fun closeUnused(computer: Long) = checked { creso_smart_close_unused(computer, it) }

    fun release(computer: Long) = checked { creso_smart_release(computer, it) }

    /** Connects. */
    suspend fun stream(computer: Long): ByteStream {
        val stream = NativeStream(checked { creso_smart_stream(computer, it) })
        try {
            stream.connect()
        } catch (error: Throwable) {
            stream.end()
            throw error
        }
        return stream
    }
}

@OptIn(ExperimentalForeignApi::class)
private class NativeStream(private val stream: Long) : ByteStream {
    suspend fun connect() = waiting { checked { creso_smart_connect(stream, it) } }

    override suspend fun read(into: ByteArray): Int {
        // A call that was given up may still write, so it gets a buffer of its own.
        val buffer = ByteArray(into.size)
        val count = waiting {
            buffer.usePinned { to ->
                checked { creso_smart_read(stream, to.addressOf(0).ubytes(), buffer.size.convert(), 0u, it) }
            }
        }
        if (count == CRESO_SMART_AT_END) return ByteStream.AT_END
        buffer.copyInto(into, endIndex = count)
        return count
    }

    override suspend fun write(from: ByteArray, length: Int) {
        if (length == 0) return
        val bytes = from.copyOf(length)
        waiting {
            bytes.usePinned { at -> checked { creso_smart_write(stream, at.addressOf(0).ubytes(), length.convert(), it) } }
        }
    }

    override fun end() = creso_smart_end(stream)

    /** Runs what blocks its thread. Whoever gives up does not wait for it: that ends the stream, which wakes the thread. */
    private suspend fun <T> waiting(block: () -> T): T = suspendCancellableCoroutine { waits ->
        waits.invokeOnCancellation { end() }
        threads.launch { waits.resumeWith(runCatching(block)) }
    }

    private companion object {
        val threads = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    }
}

@OptIn(ExperimentalForeignApi::class)
private fun CPointer<ByteVar>.ubytes() = kotlinx.cinterop.interpretCPointer<kotlinx.cinterop.UByteVar>(rawValue)

@OptIn(ExperimentalForeignApi::class)
private inline fun <T> checked(call: (CPointer<IntVar>) -> T): T = memScoped {
    val problem = alloc<IntVar>()
    val answer = call(problem.ptr)
    when (problem.value) {
        0 -> answer
        CRESO_SMART_NOT_PAIRED -> throw NotPairedException()
        else -> throw IOException("Smart Connect failed")
    }
}

@OptIn(ExperimentalForeignApi::class)
private inline fun text(call: (CPointer<IntVar>) -> CPointer<ByteVar>?): String? {
    val text = checked(call) ?: return null
    try {
        return text.toKString()
    } finally {
        creso_smart_free(text)
    }
}
