package dev.creso.edit

import dev.creso.edit.platform.NotPaired
import java.io.IOException

/** The computer removed this phone. The native code throws it. */
internal class NotPairedException(message: String?) : IOException(message), NotPaired

/**
 * The library in `mobile/smart-connect`. Computers and streams are numbers there. What waits for the network blocks
 * its thread; [end] and [release] wake it. All of it throws an [IOException] when something does not work.
 */
internal object NativeSmart {
    /** Once per process, with the application. */
    external fun start(context: Any)

    /** Waits. Answers with JSON: `access`, `computer`, `host_id`, and `connects`, or `problem`. [clientId] may be empty. */
    external fun pair(invitation: String, label: String, clientId: String): String

    external fun relayOf(invitation: String): String?

    /** Waits. */
    external fun signOut(access: String): Boolean

    external fun open(access: String): Long

    /** Waits for the next change, as JSON: `path` and `relay`, or `access`. `null` after [release]. */
    external fun nextEvent(computer: Long): String?

    /** `lan`, `tailscale`, `direct`, or `internet` for an IP address, `null` for anything else. */
    external fun pathTo(address: String): String?

    external fun useOnlyRelay(computer: Long, onlyRelay: Boolean)

    external fun networkChanged(computer: Long)

    external fun release(computer: Long)

    /** A stream that is not connected yet, so that [end] can interrupt [connect]. */
    external fun stream(computer: Long): Long

    /** Waits. */
    external fun connect(stream: Long)

    /** Waits for at most [withinMs], or for ever with 0. Returns how many bytes came, [AT_END], or [TIMED_OUT]. */
    external fun read(stream: Long, into: ByteArray, offset: Int, length: Int, withinMs: Int): Int

    /** Waits until everything is on its way. */
    external fun write(stream: Long, from: ByteArray, offset: Int, length: Int)

    external fun end(stream: Long)

    const val AT_END = -1
    const val TIMED_OUT = -2
}
